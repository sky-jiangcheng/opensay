//! 对话式全屏 TUI：品牌栏 / 对话流 / 输入框 / 状态栏，流式 token 实时渲染。
//!
//! 交互参考 modern agent CLI：输入框固定在底部，敲 `/` 弹出命令面板，
//! 打分结果以卡片呈现，忙碌时状态栏有转圈指示，输入支持完整的光标编辑。
//!
//! 业务计算全部在 `CoachService`；本模块只负责输入采集与渲染，不含规则。

use opensay_app::CoachService;
use opensay_core::{
    Config, PracticeState, ScoreReport, Session, SessionFilter, SessionMode, SessionSort,
    Thresholds, Verdict,
};
use opensay_model::ChatMessage;
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
    Terminal,
};
use std::future::Future;
use std::io::{self, Stdout};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{mpsc, watch};

use crate::commands;

type Term = Terminal<CrosstermBackend<Stdout>>;

/// 品牌色（与 README 徽章 / 桌面端一致）。
const ACCENT: Color = Color::Rgb(99, 102, 241);
const BORDER: Color = Color::Rgb(62, 68, 86);
const MUTED: Color = Color::Rgb(128, 134, 152);
const TEXT: Color = Color::Rgb(226, 232, 240);
const OK: Color = Color::Rgb(74, 222, 128);
const WARN: Color = Color::Rgb(251, 191, 36);
const BAD: Color = Color::Rgb(248, 113, 113);

/// 角色标签占用的固定列宽，续行按同一宽度对齐。
const GUTTER: usize = 7;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// 这些命令的第一个参数是会话 id：输入框里输入它们时给出会话补全。
const SESSION_ARG_COMMANDS: &[&str] = &[
    "/restore", "/pin", "/unpin", "/rename", "/delete", "/export", "/trail",
];

/// 把异步工作包成可取消任务：取消版本号一变就 drop 掉整个 future，
/// 网络请求也随之取消，不会把被中断的回复继续 stream 进对话区。
fn spawn_cancellable<F>(cancel: watch::Sender<u64>, task: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let mut changed = cancel.subscribe();
    tokio::spawn(async move {
        tokio::select! {
            _ = changed.changed() => {}
            _ = task => {}
        }
    });
}

/// 输入框上方的候选项。命令名和会话 id 都是动态的，不能用 `&'static str`。
struct Suggestion {
    /// 选中后填入输入框的完整文本。
    value: String,
    /// 左列：命令名或会话 id。
    name: String,
    /// 右列：说明。
    desc: String,
}

/// 说明文字只做子串匹配：中文说明用跳字匹配噪声太大。
fn substring_score(needle: &str, haystack: &str) -> Option<usize> {
    let needle = needle.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Some(50);
    }
    haystack
        .to_ascii_lowercase()
        .find(&needle)
        .map(|pos| 50 + pos)
}

/// 轻量子序列匹配：分数越小越靠前，`None` 表示不匹配。
/// 完整前缀 > 子串 > 跳字匹配，和 opencode 的命令面板手感一致。
fn fuzzy_score(needle: &str, haystack: &str) -> Option<usize> {
    let needle = needle.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Some(0);
    }
    let haystack = haystack.to_ascii_lowercase();
    if let Some(pos) = haystack.find(&needle) {
        return Some(if pos == 0 { 0 } else { 10 + pos });
    }
    let hay: Vec<char> = haystack.chars().collect();
    let mut score = 100usize;
    let mut pos = 0usize;
    for want in needle.chars() {
        match hay[pos..].iter().position(|ch| *ch == want) {
            Some(off) => {
                score += off + 1;
                pos += off + 1;
            }
            None => return None,
        }
    }
    Some(score)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Coach,
    /// 中文提示助手小译：陪练里额外出现的那个说中文的角色。
    Hint,
    System,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Role::User => "你",
            Role::Coach => "老师",
            Role::Hint => "小译",
            Role::System => "系统",
        }
    }

    fn color(self) -> Color {
        match self {
            Role::User => Color::Rgb(94, 234, 212),
            Role::Coach => ACCENT,
            Role::Hint => WARN,
            Role::System => MUTED,
        }
    }
}

/// 打分卡片的数据。
struct ScoreCard {
    total: u8,
    verdict: String,
    passed: bool,
    dimensions: Vec<ScoreRow>,
    comments: Vec<String>,
    upgrade: Option<String>,
    alternatives: Vec<String>,
    pass_line: u8,
}

struct ScoreRow {
    name: String,
    score: u8,
    weight: f32,
    comment: Option<String>,
}

impl ScoreCard {
    fn from_report(report: &ScoreReport, released: bool, thresholds: &Thresholds) -> Self {
        let verdict = if released {
            "未达标放行".to_string()
        } else {
            crate::turn::verdict_text(report.verdict(thresholds)).to_string()
        };
        let passed = !released && report.verdict(thresholds) != Verdict::NeedsCorrection;
        ScoreCard {
            total: report.total,
            verdict,
            passed,
            dimensions: report
                .dimensions
                .iter()
                .map(|d| ScoreRow {
                    name: d.name.clone(),
                    score: d.score,
                    weight: d.weight,
                    comment: d.comment.clone(),
                })
                .collect(),
            comments: report.comments.clone(),
            upgrade: report.upgrade.clone(),
            alternatives: report.alternatives.clone(),
            pass_line: thresholds.confirm_score,
        }
    }
}

enum Body {
    Text(String),
    Score(ScoreCard),
}

struct Message {
    role: Role,
    body: Body,
}

impl Message {
    fn text(role: Role, text: impl Into<String>) -> Self {
        Message {
            role,
            body: Body::Text(text.into()),
        }
    }

    fn score(card: ScoreCard) -> Self {
        Message {
            role: Role::System,
            body: Body::Score(card),
        }
    }
}

/// 状态字段更新（state/attempts/hint/busy）。
///
/// 单独成结构体并装箱：`Status` 变体比 `Done` 大得多，
/// 直接内联会让整个枚举都按最大变体分配。
#[derive(Debug, Clone)]
struct StatusUpdate {
    attempts: Option<String>,
    hint: Option<String>,
    busy: Option<bool>,
    round: Option<u32>,
}

enum UiEvent {
    /// 一段系统/老师文本（追加为新消息）。
    Message(Role, String),
    /// 流式 token：追加到当前老师消息。
    Token(String),
    /// 流式内容作废：模型说成中文，要重来一次。
    Reset,
    /// 状态字段更新。
    Status(Box<StatusUpdate>),
    /// 打分结果，渲染成卡片。
    Score(Box<ScoreCard>),
    /// 会话命令执行完成。
    ///
    /// 结果里带着快照与记录，体积不小；装箱后枚举不必按它的大小分配。
    Command(Box<commands::Outcome>),
    /// 多轮对话上下文更新。
    History(Vec<ChatMessage>),
    /// 当前轮问题更新。
    Prompt(String),
    /// 会话选择器数据。
    Picker(Vec<Session>),
    /// 会话 id 参数补全用的会话列表（异步加载，结果进面板）。
    ArgSessions(Vec<Session>),
    Done,
}

/// 一整轮的业务链，在异步 task 中运行，只通过 channel 与 UI 通信。
///
/// 业务链本身在 [`crate::turn`] 里共享，这里只负责把事件翻译成 UI 消息。
async fn run_turn(
    service: &CoachService,
    config: &Config,
    topic: &str,
    session_topic: &str,
    answer: String,
    mut history: Vec<ChatMessage>,
    tx: mpsc::UnboundedSender<UiEvent>,
) {
    let thresholds = config.correction.thresholds;
    let _outcome = crate::turn::run_turn(
        service,
        config,
        topic,
        session_topic,
        &answer,
        &mut history,
        |event| {
            let _ = tx.send(match event {
                crate::turn::TurnEvent::Status {
                    hint,
                    busy,
                    state: _,
                    attempts,
                } => UiEvent::Status(Box::new(StatusUpdate {
                    hint,
                    busy,
                    attempts,
                    round: None,
                })),
                crate::turn::TurnEvent::Token(delta) => UiEvent::Token(delta),
                crate::turn::TurnEvent::Reset => UiEvent::Reset,
                crate::turn::TurnEvent::Score { report, released } => UiEvent::Score(Box::new(
                    ScoreCard::from_report(&report, released, &thresholds),
                )),
                crate::turn::TurnEvent::Hint(text) => UiEvent::Message(Role::Hint, text),
                crate::turn::TurnEvent::Prompt(text) => UiEvent::Prompt(text),
                crate::turn::TurnEvent::Notice(text) => UiEvent::Message(Role::System, text),
            });
        },
    )
    .await;

    if let Ok(s) = service.snapshot().await {
        let (_, attempts) = crate::turn::state_line(&s);
        let _ = tx.send(UiEvent::Status(Box::new(StatusUpdate {
            attempts: Some(attempts),
            hint: None,
            busy: None,
            round: Some(s.round),
        })));
    }
    let _ = tx.send(UiEvent::Status(Box::new(StatusUpdate {
        hint: Some("输入回答".to_string()),
        busy: Some(false),
        attempts: None,
        round: None,
    })));
    let _ = tx.send(UiEvent::History(history));
    let _ = tx.send(UiEvent::Done);
}

/// 助力对话：不推进状态机，一次调用拿到更优表达与续聊回复，仅维护上下文并落库。
async fn run_chat(
    service: &CoachService,
    config: &Config,
    text: String,
    mut history: Vec<ChatMessage>,
    tx: mpsc::UnboundedSender<UiEvent>,
) {
    let send = |e: UiEvent| {
        let _ = tx.send(e);
    };
    send(UiEvent::Status(Box::new(StatusUpdate {
        hint: Some("老师回复中…".to_string()),
        busy: Some(true),
        attempts: None,
        round: None,
    })));

    if let Err(e) = service
        .record_message("user".to_string(), text.clone())
        .await
    {
        send(UiEvent::Message(Role::System, format!("保存消息失败：{e}")));
    }

    // 助力模式：更优表达与续聊回复合并成一次调用，两件事同时回来。
    match service
        .boost_chat(&config, history.clone(), &text, SessionMode::Boost)
        .await
    {
        Ok(pair) => {
            if let Err(e) = service
                .record_message("upgrade".to_string(), pair.upgrade.clone())
                .await
            {
                send(UiEvent::Message(
                    Role::System,
                    format!("保存更优表达失败：{e}"),
                ));
            }
            if !pair.upgrade.trim().is_empty() {
                send(UiEvent::Message(
                    Role::System,
                    format!("更优表达：{}", pair.upgrade.trim()),
                ));
            }
            if !pair.reply.trim().is_empty() {
                if let Err(e) = service
                    .record_message("assistant".to_string(), pair.reply.clone())
                    .await
                {
                    send(UiEvent::Message(
                        Role::System,
                        format!("保存老师回复失败：{e}"),
                    ));
                }
                send(UiEvent::Message(Role::Coach, pair.reply.clone()));
                history.push(ChatMessage::user(text));
                history.push(ChatMessage::assistant(pair.reply));
            } else {
                send(UiEvent::Message(Role::System, "对方没有回复".to_string()));
            }
        }
        Err(e) => {
            send(UiEvent::Message(Role::System, format!("对话失败：{e}")));
        }
    }

    send(UiEvent::Status(Box::new(StatusUpdate {
        hint: Some("助力".to_string()),
        busy: Some(false),
        attempts: None,
        round: None,
    })));
    send(UiEvent::History(history));
    send(UiEvent::Done);
}

struct Picker {
    sessions: Vec<Session>,
    selected: usize,
}

struct Status {
    provider: String,
    model: String,
    attempts: String,
    round: u32,
    hint: String,
}

// ---------------------------------------------------------------------------
// 显示宽度与折行
// ---------------------------------------------------------------------------

/// 粗略的终端列宽：CJK / 全角 / emoji 占两列。
fn char_width(ch: char) -> usize {
    let cp = ch as u32;
    if cp == 0 {
        return 0;
    }
    let wide = matches!(cp,
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA000..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE10..=0xFE19
        | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x1F900..=0x1F9FF
        | 0x20000..=0x3FFFD
    );
    if wide {
        2
    } else {
        1
    }
}

fn str_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

fn chars_width(chars: &[char]) -> usize {
    chars.iter().map(|ch| char_width(*ch)).sum()
}

/// 按显示宽度折行；尽量在空格处断开，显式的 `\n` 保留为空行。
fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut out = Vec::new();
    for raw in text.split('\n') {
        let chars: Vec<char> = raw.chars().collect();
        if chars.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut start = 0;
        while start < chars.len() {
            let mut used = 0;
            let mut end = start;
            let mut last_space = None;
            while end < chars.len() {
                let cw = char_width(chars[end]);
                if used + cw > width {
                    break;
                }
                if chars[end] == ' ' {
                    last_space = Some(end);
                }
                used += cw;
                end += 1;
            }
            if end == start {
                end += 1; // 单字符就超宽，至少吞一个，避免死循环。
            }
            let cut = if end >= chars.len() {
                end
            } else {
                last_space.filter(|space| *space > start).unwrap_or(end)
            };
            let row: String = chars[start..cut].iter().collect();
            out.push(row.trim_end().to_string());
            start = cut;
            while start < chars.len() && chars[start] == ' ' {
                start += 1;
            }
        }
    }
    out
}

/// 以显示宽度右补空格，让中文标签也能对齐。
fn pad_display(text: &str, width: usize) -> String {
    let mut out = text.to_string();
    let current = str_width(text);
    if current < width {
        out.push_str(&" ".repeat(width - current));
    }
    out
}

fn trim_to_width(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let cw = char_width(ch);
        if used + cw > width {
            break;
        }
        used += cw;
        out.push(ch);
    }
    out
}

/// 一行里放左、右两段内容，中间用空格填满。
fn justify_spans(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: u16) -> Line<'static> {
    let text_width = |spans: &[Span<'static>]| {
        spans
            .iter()
            .map(|span| str_width(&span.content))
            .sum::<usize>()
    };
    let pad = (width as usize)
        .saturating_sub(text_width(&left) + text_width(&right) + 2)
        .max(1);
    let mut spans = left;
    spans.push(Span::raw(" ".repeat(pad)));
    spans.extend(right);
    Line::from(spans)
}

fn justify(left: Vec<Span<'static>>, right: &str, width: u16) -> Line<'static> {
    justify_spans(
        left,
        vec![Span::styled(right.to_string(), Style::default().fg(MUTED))],
        width,
    )
}

/// opencode 风格的键帽提示：`Enter` 高亮，说明文字淡化。
fn key_cap(key: &str, desc: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled(
            key.to_string(),
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {desc}"), Style::default().fg(MUTED)),
    ]
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

pub struct Tui {
    config: Arc<Config>,
    service: Arc<CoachService>,
    topic: String,
    session_topic: String,
    session_id: Option<String>,
    messages: Vec<Message>,
    input: String,
    /// 光标位置（按字符计）。
    cursor: usize,
    input_history: Vec<String>,
    history_pos: Option<usize>,
    status: Status,
    scroll: usize,
    /// 追加内容时是否跟到最新一行；用户主动上滚后暂停，提交时恢复。
    follow: bool,
    busy: bool,
    busy_since: Option<Instant>,
    tick: usize,
    chat_history: Vec<ChatMessage>,
    free_chat: bool,
    picker: Option<Picker>,
    palette_selected: usize,
    /// 版本号递增加快照取消当前异步任务（busy 时 Ctrl+C）。
    cancel: watch::Sender<u64>,
    /// `?` 帮助浮层。
    show_help: bool,
    help_scroll: usize,
    /// 会话 id 补全候选，按命令懒加载一次。
    arg_sessions: Vec<Session>,
    arg_loaded_for: Option<String>,
}

impl Tui {
    pub fn new(
        config: Arc<Config>,
        service: Arc<CoachService>,
        topic: String,
        session_id: Option<String>,
        startup_warnings: Vec<String>,
    ) -> Self {
        let provider = config
            .model
            .provider
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "custom".to_string());
        let model = config.model.model_id.clone();
        let has_session = session_id.is_some();
        let (cancel, _cancel_rx) = watch::channel(0u64);
        let messages: Vec<Message> = startup_warnings
            .into_iter()
            .map(|warning| Message::text(Role::System, format!("警告：{warning}")))
            .collect();
        Tui {
            config,
            service,
            session_topic: topic.clone(),
            topic,
            session_id,
            messages,
            input: String::new(),
            cursor: 0,
            input_history: Vec::new(),
            history_pos: None,
            status: Status {
                provider,
                model,
                attempts: "0/0".to_string(),
                round: 0,
                hint: if has_session {
                    "输入回答".to_string()
                } else {
                    "请先新建或恢复会话".to_string()
                },
            },
            scroll: 0,
            follow: true,
            busy: false,
            busy_since: None,
            tick: 0,
            chat_history: Vec::new(),
            free_chat: false,
            picker: None,
            palette_selected: 0,
            cancel,
            show_help: false,
            help_scroll: 0,
            arg_sessions: Vec::new(),
            arg_loaded_for: None,
        }
    }

    fn push(&mut self, role: Role, text: impl Into<String>) {
        self.messages.push(Message::text(role, text));
    }

    fn push_score(&mut self, report: &ScoreReport, released: bool) {
        let card = ScoreCard::from_report(report, released, &self.config.correction.thresholds);
        self.messages.push(Message::score(card));
    }

    fn set_busy(&mut self, busy: bool, hint: impl Into<String>) {
        self.busy = busy;
        self.status.hint = hint.into();
        if busy {
            self.busy_since.get_or_insert_with(Instant::now);
        } else {
            self.busy_since = None;
        }
    }

    /// 中断当前异步任务：版本号变化会 drop 掉任务 future（含在途请求），
    /// 并清掉通道里尚未消费的流式残留，避免半句回复冒出来。
    fn cancel_active(&mut self, rx: &mut mpsc::UnboundedReceiver<UiEvent>) {
        if !self.busy {
            return;
        }
        let next = self.cancel.borrow().wrapping_add(1);
        let _ = self.cancel.send(next);
        while rx.try_recv().is_ok() {}
        self.set_busy(false, "已中断，输入回答");
        self.push(Role::System, "已中断当前操作，可重新输入。");
    }

    fn has_conversation(&self) -> bool {
        self.messages.iter().any(|message| {
            matches!(message.role, Role::User | Role::Coach | Role::Hint)
                || matches!(message.body, Body::Score(_))
        })
    }

    fn apply(&mut self, event: UiEvent) {
        match event {
            UiEvent::Message(role, text) => self.push(role, text),
            UiEvent::Reset => {
                // 作废：把刚流入老师消息的那半句清掉，等重试的内容。
                if self.messages.last().map(|m| m.role) == Some(Role::Coach) {
                    if let Some(last) = self.messages.last_mut() {
                        if let Body::Text(text) = &mut last.body {
                            text.clear();
                        }
                    }
                }
            }
            UiEvent::Token(delta) => {
                if self.messages.last().map(|m| m.role) != Some(Role::Coach) {
                    self.messages.push(Message::text(Role::Coach, ""));
                }
                if let Some(last) = self.messages.last_mut() {
                    if let Body::Text(text) = &mut last.body {
                        text.push_str(&delta);
                    }
                }
            }
            UiEvent::Status(update) => {
                let StatusUpdate {
                    attempts,
                    hint,
                    busy,
                    round,
                } = *update;
                if let Some(v) = attempts {
                    self.status.attempts = v;
                }
                if let Some(v) = hint {
                    self.status.hint = v;
                }
                if let Some(v) = round {
                    self.status.round = v;
                }
                if let Some(v) = busy {
                    self.busy = v;
                    if v {
                        self.busy_since.get_or_insert_with(Instant::now);
                    } else {
                        self.busy_since = None;
                    }
                }
            }
            UiEvent::Score(card) => self.messages.push(Message::score(*card)),
            UiEvent::Command(outcome) => self.apply_command(*outcome),
            UiEvent::History(history) => self.chat_history = history,
            UiEvent::Prompt(prompt) => self.topic = prompt,
            UiEvent::Picker(sessions) => {
                self.busy = false;
                self.busy_since = None;
                if sessions.is_empty() {
                    self.push(Role::System, "没有符合条件的会话");
                    self.picker = None;
                    self.status.hint = "输入回答".to_string();
                } else {
                    self.picker = Some(Picker {
                        sessions,
                        selected: 0,
                    });
                }
            }
            UiEvent::ArgSessions(sessions) => self.arg_sessions = sessions,
            UiEvent::Done => {}
        }
    }

    fn apply_command(&mut self, outcome: commands::Outcome) {
        self.busy = false;
        self.busy_since = None;
        self.status.hint = "输入回答".to_string();
        let mut reset_status = false;

        if outcome.toggle_chat {
            if self.session_id.is_none() {
                self.push(Role::System, "请先使用 /topic <话题> 新建会话");
            } else {
                self.free_chat = !self.free_chat;
                self.status.hint = if self.free_chat {
                    "助力".to_string()
                } else {
                    "输入回答".to_string()
                };
                self.push(
                    Role::System,
                    if self.free_chat {
                        "已进入助力模式（/chat 退出）"
                    } else {
                        "已退出助力模式，回到陪练模式"
                    },
                );
            }
        }

        if let Some(session) = &outcome.started {
            self.session_id = Some(session.id.clone());
            self.session_topic = session.topic.clone();
            self.topic = session.topic.clone();
            self.messages.clear();
            self.chat_history.clear();
            self.free_chat = false;
            reset_status = true;
        }
        if let Some(restored) = &outcome.restored {
            self.session_id = Some(restored.session.id.clone());
            self.session_topic = restored.session.topic.clone();
            self.topic = outcome
                .snapshot
                .as_ref()
                .map(|s| s.prompt.clone())
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| restored.session.topic.clone());
            self.messages.clear();
            self.chat_history = restored
                .history
                .messages
                .iter()
                .filter(|m| m.role == "user" || m.role == "assistant")
                .map(|m| ChatMessage {
                    role: m.role.clone(),
                    content: m.content.clone(),
                })
                .collect();
            self.free_chat = false;
        }
        if let Some(id) = &outcome.deleted {
            if self.session_id.as_deref() == Some(id.as_str()) {
                self.session_id = None;
                self.session_topic.clear();
                self.topic.clear();
                self.messages.clear();
                self.chat_history.clear();
                self.free_chat = false;
                reset_status = true;
            }
        }
        if let Some(session) = &outcome.renamed {
            if self.session_id.as_deref() == Some(session.id.as_str()) {
                self.session_topic = session.topic.clone();
            }
        }

        for line in outcome.lines {
            self.push(Role::System, line);
        }
        if let Some(restored) = &outcome.restored {
            for line in commands::transcript(&restored.session, &restored.history) {
                let role = match line.speaker {
                    commands::Speaker::User => Role::User,
                    commands::Speaker::Coach => Role::Coach,
                    commands::Speaker::Hint => Role::Hint,
                    commands::Speaker::System => Role::System,
                };
                self.push(role, line.text);
            }
        }

        if let Some(snapshot) = &outcome.snapshot {
            self.status.attempts = format!("{}/{}", snapshot.attempts, snapshot.max_attempts);
            self.status.round = snapshot.round;
            self.status.hint = match snapshot.state {
                PracticeState::NeedsCorrection => "修改后重新提交",
                PracticeState::AwaitingScore => "等待打分",
                _ => "输入回答",
            }
            .to_string();
        } else if reset_status {
            self.status.attempts = "0/0".to_string();
            self.status.round = 0;
        }
        if self.session_id.is_none() {
            self.status.hint = "请先新建或恢复会话".to_string();
        }
    }

    // -- 输入编辑 ---------------------------------------------------------

    fn set_input(&mut self, value: impl Into<String>) {
        self.input = value.into();
        self.cursor = self.input.chars().count();
        self.palette_selected = 0;
        self.history_pos = None;
    }

    fn input_chars(&self) -> Vec<char> {
        self.input.chars().collect()
    }

    fn store_input(&mut self, chars: Vec<char>) {
        self.input = chars.into_iter().collect();
        self.palette_selected = 0;
        self.history_pos = None;
    }

    fn insert_char(&mut self, ch: char) {
        let mut chars = self.input_chars();
        let at = self.cursor.min(chars.len());
        chars.insert(at, ch);
        self.cursor = at + 1;
        self.store_input(chars);
    }

    fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let mut chars = self.input_chars();
        chars.remove(self.cursor - 1);
        self.cursor -= 1;
        self.store_input(chars);
    }

    fn delete(&mut self) {
        let mut chars = self.input_chars();
        if self.cursor < chars.len() {
            chars.remove(self.cursor);
            self.store_input(chars);
        }
    }

    fn delete_word(&mut self) {
        let mut chars = self.input_chars();
        let mut at = self.cursor.min(chars.len());
        while at > 0 && chars[at - 1] == ' ' {
            chars.remove(at - 1);
            at -= 1;
        }
        while at > 0 && chars[at - 1] != ' ' {
            chars.remove(at - 1);
            at -= 1;
        }
        self.cursor = at;
        self.store_input(chars);
    }

    fn clear_input(&mut self) {
        self.input.clear();
        self.cursor = 0;
        self.palette_selected = 0;
        self.history_pos = None;
    }

    fn history_move(&mut self, back: bool) {
        if self.input_history.is_empty() {
            return;
        }
        let next = match (self.history_pos, back) {
            (None, true) => Some(self.input_history.len() - 1),
            (Some(0), true) => Some(0),
            (Some(index), true) => Some(index.saturating_sub(1)),
            (Some(index), false) => {
                if index + 1 < self.input_history.len() {
                    Some(index + 1)
                } else {
                    None
                }
            }
            (None, false) => None,
        };
        match next {
            Some(index) => {
                self.history_pos = Some(index);
                self.input = self.input_history[index].clone();
                self.cursor = self.input.chars().count();
                self.palette_selected = 0;
            }
            None => {
                self.history_pos = None;
                self.clear_input();
            }
        }
    }

    // -- 命令面板 ---------------------------------------------------------

    /// 当前输入是否需要会话 id 参数（决定是否懒加载补全候选）。
    fn arg_command(&self) -> Option<&'static str> {
        let cmd = self
            .input
            .trim_start()
            .split_whitespace()
            .next()?
            .to_ascii_lowercase();
        SESSION_ARG_COMMANDS
            .iter()
            .find(|name| **name == cmd.as_str())
            .copied()
    }

    /// 输入进入 `/restore <id>` 这类命令时拉一次会话列表，供面板补全。
    fn sync_arg_sessions(&mut self, tx: &mpsc::UnboundedSender<UiEvent>) {
        let Some(cmd) = self.arg_command() else {
            return;
        };
        if self.arg_loaded_for.as_deref() == Some(cmd) {
            return;
        }
        self.arg_loaded_for = Some(cmd.to_string());
        let service = Arc::clone(&self.service);
        let tx = tx.clone();
        spawn_cancellable(self.cancel.clone(), async move {
            if let Ok(sessions) = service
                .list_sessions(50, SessionSort::Recent, SessionFilter::All)
                .await
            {
                let _ = tx.send(UiEvent::ArgSessions(sessions));
            }
        });
    }

    /// 命令 + 会话 id 两类候选项，按模糊匹配分数排序。
    fn palette(&self) -> Vec<Suggestion> {
        let raw = self.input.trim_start();
        if !raw.starts_with('/') {
            return Vec::new();
        }
        let trailing_space = self.input.ends_with(' ');
        let (_, arg) = match raw.split_once(char::is_whitespace) {
            Some((cmd, arg)) => (cmd, arg.trim()),
            None => (raw.trim_end(), ""),
        };

        // 命令后面已经有空格或参数：补会话 id（用 id + 话题一起匹配）。
        if let Some(session_cmd) = self
            .arg_command()
            .filter(|_| trailing_space || !arg.is_empty())
        {
            let query = if arg.is_empty() { "" } else { arg };
            let mut items: Vec<(usize, Suggestion)> = self
                .arg_sessions
                .iter()
                .filter_map(|session| {
                    let target = format!("{} {}", session.id, session.topic);
                    fuzzy_score(query, &target).map(|score| {
                        (
                            score,
                            Suggestion {
                                value: format!("{session_cmd} {}", session.id),
                                name: session.id.clone(),
                                desc: session.topic.clone(),
                            },
                        )
                    })
                })
                .collect();
            items.sort_by_key(|(score, _)| *score);
            return items.into_iter().take(8).map(|(_, item)| item).collect();
        }

        // 命令名与说明一起搜：支持 `/sess` 这种前缀，也支持按中文说明找命令。
        let query = if trailing_space { "" } else { raw.trim() };
        let mut items: Vec<(usize, Suggestion)> = commands::COMMAND_PALETTE
            .iter()
            .filter_map(|(name, desc)| {
                let by_name = fuzzy_score(query, name)?;
                let by_desc = substring_score(query, desc).unwrap_or(usize::MAX / 2);
                Some((
                    by_name.min(by_desc),
                    Suggestion {
                        value: format!("{name} "),
                        name: (*name).to_string(),
                        desc: (*desc).to_string(),
                    },
                ))
            })
            .collect();
        items.sort_by_key(|(score, _)| *score);
        items.into_iter().take(8).map(|(_, item)| item).collect()
    }

    fn complete_palette(&mut self, palette: &[Suggestion]) {
        let index = self.palette_selected.min(palette.len().saturating_sub(1));
        if let Some(item) = palette.get(index) {
            self.set_input(item.value.clone());
        }
    }

    fn input_title(&self) -> &'static str {
        if self.free_chat {
            "助力"
        } else if self.session_id.is_none() {
            "开始练习"
        } else {
            "作答"
        }
    }

    /// 底部快捷键提示：按当前上下文切换，键帽高亮、说明淡化。
    fn footer_spans(&self) -> Vec<Span<'static>> {
        let hints: Vec<(&str, &str)> = if self.show_help {
            vec![("↑↓", "滚动"), ("?", "关闭"), ("Esc", "关闭")]
        } else if self.picker.is_some() {
            vec![("↑↓", "选择"), ("Enter", "打开"), ("Esc", "关闭")]
        } else if !self.palette().is_empty() {
            vec![
                ("↑↓", "选择"),
                ("Tab", "补全"),
                ("Enter", "运行"),
                ("Esc", "退出"),
            ]
        } else if self.busy {
            vec![("Ctrl+C", "中断"), ("Esc", "退出")]
        } else {
            vec![
                ("Enter", "提交"),
                ("↑↓", "滚动"),
                ("/", "命令"),
                ("F1 / ?", "帮助"),
                ("Ctrl+C", "退出"),
            ]
        };
        let mut spans = Vec::new();
        for (index, (key, desc)) in hints.iter().enumerate() {
            if index > 0 {
                spans.push(Span::styled(" · ", Style::default().fg(BORDER)));
            }
            spans.extend(key_cap(key, desc));
        }
        spans
    }

    // -- 渲染 -------------------------------------------------------------

    fn welcome_lines(&self) -> Vec<Line<'static>> {
        let mut lines = vec![
            Line::from(""),
            Line::from(vec![
                Span::styled(
                    "  ◆ OpenSay",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled("  本地优先的表达陪练", Style::default().fg(MUTED)),
            ]),
            Line::from(""),
        ];
        let items = [
            ("开始练习", "/topic <话题>", "新建一轮练习"),
            ("继续历史", "/pick", "选择一个历史会话"),
            ("全部命令", "/help", "查看所有会话命令"),
        ];
        for (label, cmd, desc) in items {
            lines.push(Line::from(vec![
                Span::styled("  ", Style::default()),
                Span::styled(
                    pad_display(label, 10),
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{:<16}", cmd), Style::default().fg(ACCENT)),
                Span::styled(desc.to_string(), Style::default().fg(MUTED)),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  每轮作答后给出四维评分；低于阈值就修改重交，次数用尽自动放行。",
            Style::default().fg(MUTED),
        )));
        lines.push(Line::from(""));
        lines
    }

    /// `?` 浮层：键位表 + 命令表，和 opencode 的 `?` 帮助一致。
    fn help_lines(&self) -> Vec<Line<'static>> {
        let mut lines = vec![Line::from(Span::styled(
            "  键位",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        ))];
        let keys = [
            ("Enter", "提交回答 / 运行选中的命令"),
            ("↑ / ↓", "滚动对话；面板中移动选择"),
            ("PgUp / PgDn", "整页滚动"),
            ("Tab", "补全命令 / 会话 id"),
            ("Ctrl+C", "忙时中断当前请求，空闲时退出"),
            ("Ctrl+P / Ctrl+N", "上一条 / 下一条输入"),
            ("Ctrl+A / Ctrl+E", "行首 / 行尾"),
            ("Ctrl+U / Ctrl+W", "清空输入 / 删除前一个词"),
            ("Esc", "退出（浮层中为关闭）"),
            ("F1 / ?", "打开帮助（? 仅在空输入时）；浮层中关闭"),
        ];
        for (key, desc) in keys {
            lines.push(Line::from(vec![
                Span::styled(format!("    {key:<16}"), Style::default().fg(ACCENT)),
                Span::styled(desc.to_string(), Style::default().fg(TEXT)),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  命令（输入框敲 / 查看补全）",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )));
        for (name, desc) in commands::COMMAND_PALETTE {
            lines.push(Line::from(vec![
                Span::styled(format!("    {name:<14}"), Style::default().fg(ACCENT)),
                Span::styled((*desc).to_string(), Style::default().fg(MUTED)),
            ]));
        }
        lines
    }

    fn text_lines(&self, role: Role, text: &str, width: usize) -> Vec<Line<'static>> {
        let avail = width.saturating_sub(GUTTER).max(12);
        let rows = wrap_text(text, avail);
        let label = role.label();
        let label_pad = GUTTER.saturating_sub(str_width(label));
        rows.into_iter()
            .enumerate()
            .map(|(index, row)| {
                let lead = if index == 0 {
                    format!("{label}{}", " ".repeat(label_pad))
                } else {
                    " ".repeat(GUTTER)
                };
                Line::from(vec![
                    Span::styled(
                        lead,
                        Style::default()
                            .fg(role.color())
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(row, Style::default().fg(TEXT)),
                ])
            })
            .collect()
    }

    fn score_lines(&self, card: &ScoreCard, width: usize) -> Vec<Line<'static>> {
        let name_width = card
            .dimensions
            .iter()
            .map(|row| str_width(&row.name))
            .max()
            .unwrap_or(4)
            .clamp(4, 12);
        let card_width = width.saturating_sub(GUTTER).min(72).max(30);
        let verdict_color = if card.passed { OK } else { BAD };
        let mut lines = Vec::new();

        lines.push(Line::from(vec![
            Span::styled(
                format!("{}▌ ", " ".repeat(GUTTER)),
                Style::default().fg(verdict_color),
            ),
            Span::styled(
                format!("{} 分", card.total),
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(" / 100 · ", Style::default().fg(MUTED)),
            Span::styled(
                card.verdict.clone(),
                Style::default()
                    .fg(verdict_color)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));

        for row in &card.dimensions {
            let color = if row.score >= card.pass_line {
                OK
            } else if row.score + 15 >= card.pass_line {
                WARN
            } else {
                BAD
            };
            let filled = ((row.score as f32 / 100.0) * 10.0).round() as usize;
            let bar = format!(
                "{}{}",
                "█".repeat(filled.min(10)),
                "░".repeat(10usize.saturating_sub(filled.min(10)))
            );
            lines.push(Line::from(vec![
                Span::styled(" ".repeat(GUTTER + 2), Style::default()),
                Span::styled(
                    pad_display(&row.name, name_width + 2),
                    Style::default().fg(MUTED),
                ),
                Span::styled(bar, Style::default().fg(color)),
                Span::styled(
                    format!(" {:>3}", row.score),
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {:.0}%", row.weight * 100.0),
                    Style::default().fg(MUTED),
                ),
            ]));
            if let Some(comment) = &row.comment {
                for line in wrap_text(comment, card_width.saturating_sub(8)) {
                    lines.push(Line::from(vec![
                        Span::styled(" ".repeat(GUTTER + 4), Style::default()),
                        Span::styled(line, Style::default().fg(MUTED)),
                    ]));
                }
            }
        }

        for comment in &card.comments {
            for (index, line) in wrap_text(comment, card_width.saturating_sub(8))
                .into_iter()
                .enumerate()
            {
                let lead = if index == 0 {
                    format!("{}· ", " ".repeat(GUTTER + 2))
                } else {
                    " ".repeat(GUTTER + 4)
                };
                lines.push(Line::from(vec![
                    Span::styled(lead, Style::default().fg(MUTED)),
                    Span::styled(line, Style::default().fg(TEXT)),
                ]));
            }
        }

        if let Some(upgrade) = &card.upgrade {
            for (index, line) in wrap_text(upgrade, card_width.saturating_sub(8))
                .into_iter()
                .enumerate()
            {
                let lead = if index == 0 {
                    format!("{}↑ 更地道：", " ".repeat(GUTTER + 2))
                } else {
                    " ".repeat(GUTTER + 10)
                };
                lines.push(Line::from(vec![
                    Span::styled(lead, Style::default().fg(ACCENT)),
                    Span::styled(line, Style::default().fg(TEXT)),
                ]));
            }
        }
        for alternative in &card.alternatives {
            for (index, line) in wrap_text(alternative, card_width.saturating_sub(8))
                .into_iter()
                .enumerate()
            {
                let lead = if index == 0 {
                    format!("{}+ ", " ".repeat(GUTTER + 2))
                } else {
                    " ".repeat(GUTTER + 4)
                };
                lines.push(Line::from(vec![
                    Span::styled(lead, Style::default().fg(MUTED)),
                    Span::styled(line, Style::default().fg(MUTED)),
                ]));
            }
        }

        lines.push(Line::from(""));
        lines
    }

    fn conversation_lines(&self, width: usize) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        if !self.has_conversation() {
            lines.extend(self.welcome_lines());
        }
        for message in &self.messages {
            match &message.body {
                Body::Text(text) => {
                    lines.extend(self.text_lines(message.role, text, width));
                }
                Body::Score(card) => {
                    lines.extend(self.score_lines(card, width));
                }
            }
        }
        lines
    }

    fn draw(&self, terminal: &mut Term) -> io::Result<()> {
        let size = terminal.size()?;
        let area = Rect::new(0, 0, size.width, size.height);
        let palette = self.palette();
        let palette_height = if palette.is_empty() || area.height < 14 {
            0
        } else {
            palette.len() as u16 + 1
        };

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Min(4),
                Constraint::Length(palette_height),
                Constraint::Length(3),
                Constraint::Length(1),
            ])
            .split(area);

        // 品牌栏：左边产品名，右边模型信息。
        let header = Paragraph::new(justify(
            vec![
                Span::styled(
                    " ◆ OpenSay",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", self.status.hint),
                    Style::default().fg(MUTED),
                ),
            ],
            &format!("{} · {}", self.status.provider, self.status.model),
            area.width,
        ))
        .block(
            Block::default()
                .borders(Borders::BOTTOM)
                .border_style(Style::default().fg(BORDER)),
        );

        // 对话流。
        let lines = self.conversation_lines(chunks[1].width as usize);
        let view_height = chunks[1].height as usize;
        let max_scroll = lines.len().saturating_sub(view_height);
        let scroll = if self.follow {
            max_scroll
        } else {
            self.scroll.min(max_scroll)
        };
        let body = Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll as u16, 0));

        // 命令面板（输入 `/` 时出现在输入框上方）。
        let palette_widget = if palette_height > 0 {
            let rows: Vec<Line> = palette
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let selected = index == self.palette_selected.min(palette.len() - 1);
                    let style = if selected {
                        Style::default().bg(Color::Rgb(38, 41, 58)).fg(TEXT)
                    } else {
                        Style::default().fg(MUTED)
                    };
                    Line::from(vec![
                        Span::styled(
                            if selected { " ▸ " } else { "   " },
                            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!("{:<12}", item.name),
                            style.fg(if selected { ACCENT } else { TEXT }),
                        ),
                        Span::styled(item.desc.clone(), style),
                    ])
                })
                .collect();
            Some(
                Paragraph::new(rows).block(
                    Block::default()
                        .borders(Borders::TOP)
                        .border_style(Style::default().fg(BORDER))
                        .title(Span::styled(" 命令 ", Style::default().fg(MUTED))),
                ),
            )
        } else {
            None
        };

        // 输入框：单行、可横向滚动，光标位置交给终端。
        let inner_width = chunks[3].width.saturating_sub(4) as usize;
        let chars = self.input_chars();
        let cursor_chars = self.cursor.min(chars.len());
        let mut start = 0;
        while start < cursor_chars && chars_width(&chars[start..cursor_chars]) > inner_width {
            start += 1;
        }
        let visible: String = chars[start..].iter().collect();
        let cursor_col = 3 + chars_width(&chars[start..cursor_chars]) as u16;

        let input_line = if self.input.is_empty() {
            Line::from(vec![
                Span::styled(
                    "❯ ",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "输入回答，Enter 提交；输入 / 查看命令",
                    Style::default().fg(Color::Rgb(86, 92, 110)),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled(
                    "❯ ",
                    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    trim_to_width(&visible, inner_width),
                    Style::default().fg(TEXT),
                ),
            ])
        };
        let input_widget = Paragraph::new(input_line).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if self.busy { BORDER } else { ACCENT }))
                .title(Span::styled(
                    format!(" {} ", self.input_title()),
                    Style::default()
                        .fg(if self.busy { MUTED } else { ACCENT })
                        .add_modifier(Modifier::BOLD),
                )),
        );

        // 状态栏：左边进度，右边快捷键。
        let spinner = SPINNER[self.tick % SPINNER.len()];
        let left = if self.busy {
            let elapsed = self
                .busy_since
                .map(|since| since.elapsed().as_secs())
                .unwrap_or(0);
            format!(" {spinner} {} · {elapsed}s", self.status.hint)
        } else if self.session_id.is_some() {
            format!(
                " · 第 {} 轮 · 尝试 {} · {}",
                self.status.round.max(1),
                self.status.attempts,
                self.status.hint
            )
        } else {
            format!(" · {}", self.status.hint)
        };
        let status = Paragraph::new(justify_spans(
            vec![Span::styled(left, Style::default().fg(MUTED))],
            self.footer_spans(),
            area.width,
        ))
        .style(Style::default())
        .block(
            Block::default()
                .borders(Borders::TOP)
                .border_style(Style::default().fg(BORDER)),
        );

        let cursor_x = chunks[3].x + cursor_col;
        let cursor_y = chunks[3].y + 1;

        terminal.draw(|f| {
            f.render_widget(header, chunks[0]);
            f.render_widget(body, chunks[1]);
            if let Some(widget) = palette_widget {
                f.render_widget(widget, chunks[2]);
            }
            f.render_widget(input_widget, chunks[3]);
            f.render_widget(status, chunks[4]);

            if let Some(picker) = &self.picker {
                let height = (picker.sessions.len() as u16 + 2)
                    .min((area.height as f32 * 0.6) as u16)
                    .max(4);
                let width = area.width.saturating_sub(8).min(78);
                let picker_area = Rect::new(
                    area.x + (area.width - width) / 2,
                    area.y + (area.height - height) / 2,
                    width,
                    height,
                );
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let lines: Vec<Line> = picker
                    .sessions
                    .iter()
                    .enumerate()
                    .map(|(index, session)| {
                        let selected = index == picker.selected;
                        let score = session
                            .last_score
                            .map(|s| format!("{s} 分 · "))
                            .unwrap_or_default();
                        Line::from(vec![
                            Span::styled(
                                if selected { " ▸ " } else { "   " },
                                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                format!(
                                    "{}{}",
                                    if session.pinned { "📌 " } else { "" },
                                    session.topic
                                ),
                                Style::default()
                                    .fg(if selected { TEXT } else { Color::Gray })
                                    .add_modifier(if selected {
                                        Modifier::BOLD
                                    } else {
                                        Modifier::empty()
                                    }),
                            ),
                            Span::styled(
                                format!(
                                    "  {score}{}",
                                    commands::relative_time(session.started_at, now)
                                ),
                                Style::default().fg(MUTED),
                            ),
                        ])
                    })
                    .collect();
                let widget = Paragraph::new(lines).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(ACCENT))
                        .title(Span::styled(
                            " 选择会话 ",
                            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                        )),
                );
                f.render_widget(Clear, picker_area);
                f.render_widget(widget, picker_area);
            }

            if self.show_help {
                let help_area = centered_rect(72, 80, area);
                let lines = self.help_lines();
                let max_scroll = lines
                    .len()
                    .saturating_sub(help_area.height.saturating_sub(2) as usize);
                let widget = Paragraph::new(lines)
                    .scroll((self.help_scroll.min(max_scroll) as u16, 0))
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(ACCENT))
                            .title(Span::styled(
                                " 帮助 ",
                                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                            )),
                    );
                f.render_widget(Clear, help_area);
                f.render_widget(widget, help_area);
            }

            if self.picker.is_none() && !self.show_help {
                f.set_cursor_position((cursor_x, cursor_y));
            }
        })?;

        Ok(())
    }

    pub async fn run(mut self) -> io::Result<()> {
        use crossterm::{
            execute,
            terminal::{
                disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
            },
        };

        enable_raw_mode()?;
        let mut stdout = io::stdout();
        // 不捕获鼠标：保留终端原生的选中/复制能力。
        execute!(stdout, EnterAlternateScreen)?;
        let mut terminal = Term::new(CrosstermBackend::new(stdout))?;
        terminal.clear()?;

        let (tx, mut rx) = mpsc::unbounded_channel::<UiEvent>();
        let result = self.event_loop(&mut terminal, &tx, &mut rx).await;

        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
        terminal.show_cursor()?;
        result
    }

    async fn event_loop(
        &mut self,
        terminal: &mut Term,
        tx: &mpsc::UnboundedSender<UiEvent>,
        rx: &mut mpsc::UnboundedReceiver<UiEvent>,
    ) -> io::Result<()> {
        use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};

        if let Ok(s) = self.service.snapshot().await {
            self.status.attempts = format!("{}/{}", s.attempts, s.max_attempts);
            self.status.round = s.round;
            if !s.prompt.trim().is_empty() {
                self.topic = s.prompt;
            }
            self.status.hint = match s.state {
                PracticeState::NeedsCorrection => "修改后重新提交",
                PracticeState::AwaitingScore => "等待打分",
                PracticeState::TurnComplete => "本轮完成",
                PracticeState::Idle => "输入回答",
            }
            .to_string();
        }
        self.draw(terminal)?;

        loop {
            tokio::select! {
                polled = tokio::task::spawn_blocking(|| event::poll(std::time::Duration::from_millis(80))) => {
                    if matches!(polled, Ok(Ok(true))) {
                        if let Ok(Event::Key(key)) = event::read() {
                            if key.kind != KeyEventKind::Press {
                                continue;
                            }

                            // 帮助浮层独占键盘：只响应滚动与关闭。
                            if self.show_help {
                                match key.code {
                                    KeyCode::F(1) | KeyCode::Char('?') | KeyCode::Esc => {
                                        self.show_help = false;
                                        self.help_scroll = 0;
                                    }
                                    KeyCode::Up | KeyCode::Char('k') => {
                                        self.help_scroll = self.help_scroll.saturating_sub(1);
                                    }
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        self.help_scroll += 1;
                                    }
                                    KeyCode::PageUp => {
                                        self.help_scroll = self.help_scroll.saturating_sub(10);
                                    }
                                    KeyCode::PageDown => {
                                        self.help_scroll += 10;
                                    }
                                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                        self.show_help = false;
                                        self.cancel_active(rx);
                                    }
                                    _ => {}
                                }
                                self.draw(terminal)?;
                                continue;
                            }

                            if self.picker.is_some() {
                                match key.code {
                                    KeyCode::Esc => {
                                        self.picker = None;
                                    }
                                    KeyCode::Up => {
                                        if let Some(picker) = &mut self.picker {
                                            picker.selected = picker.selected.saturating_sub(1);
                                        }
                                    }
                                    KeyCode::Down => {
                                        if let Some(picker) = &mut self.picker {
                                            picker.selected = (picker.selected + 1)
                                                .min(picker.sessions.len().saturating_sub(1));
                                        }
                                    }
                                    KeyCode::Enter => {
                                        let id = self.picker.as_ref().and_then(|picker| {
                                            picker.sessions.get(picker.selected).map(|s| s.id.clone())
                                        });
                                        self.picker = None;
                                        if let Some(id) = id {
                                            self.set_busy(true, "恢复会话中…");
                                            let tx = tx.clone();
                                            let service = Arc::clone(&self.service);
                                            let config = Arc::clone(&self.config);
                                            spawn_cancellable(self.cancel.clone(), async move {
                                                let outcome = commands::execute(
                                                    commands::Command::Restore(id),
                                                    &service,
                                                    &config,
                                                    &commands::CurrentSession::default(),
                                                )
                                                .await;
                                                let _ = tx.send(UiEvent::Command(Box::new(outcome)));
                                            });
                                        }
                                    }
                                    _ => {}
                                }
                                self.draw(terminal)?;
                                continue;
                            }

                            // 编辑键在命令面板打开时同样可用。
                            match key.code {
                                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                    if self.busy {
                                        self.cancel_active(rx);
                                    } else {
                                        break;
                                    }
                                }
                                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                    self.clear_input();
                                }
                                KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                    self.delete_word();
                                }
                                KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                    self.cursor = 0;
                                }
                                KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                    self.cursor = self.input.chars().count();
                                }
                                KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                    self.history_move(true);
                                }
                                KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                    self.history_move(false);
                                }
                                KeyCode::Esc => break,
                                // `?` 在空输入时开帮助；有内容时照常输入（英文回答里很常见）。
                                KeyCode::Char('?') if self.input.is_empty() => {
                                    self.show_help = true;
                                    self.help_scroll = 0;
                                }
                                KeyCode::F(1) => {
                                    self.show_help = true;
                                    self.help_scroll = 0;
                                }
                                KeyCode::Tab => {
                                    let palette = self.palette();
                                    if !palette.is_empty() {
                                        self.complete_palette(&palette);
                                    }
                                }
                                KeyCode::Up => {
                                    if !self.palette().is_empty() {
                                        self.palette_selected =
                                            self.palette_selected.saturating_sub(1);
                                    } else {
                                        if self.follow {
                                            self.scroll = self.max_scroll(terminal);
                                            self.follow = false;
                                        }
                                        self.scroll = self.scroll.saturating_sub(1);
                                    }
                                }
                                KeyCode::Down => {
                                    let palette = self.palette();
                                    if !palette.is_empty() {
                                        self.palette_selected =
                                            (self.palette_selected + 1).min(palette.len() - 1);
                                    } else {
                                        let max = self.max_scroll(terminal);
                                        if self.follow {
                                            self.scroll = max;
                                        } else {
                                            self.scroll = (self.scroll + 1).min(max);
                                            if self.scroll == max {
                                                self.follow = true;
                                            }
                                        }
                                    }
                                }
                                KeyCode::PageUp => {
                                    if self.follow {
                                        self.scroll = self.max_scroll(terminal);
                                        self.follow = false;
                                    }
                                    self.scroll = self.scroll.saturating_sub(10);
                                }
                                KeyCode::PageDown => {
                                    let max = self.max_scroll(terminal);
                                    if self.follow {
                                        self.scroll = max;
                                    } else {
                                        self.scroll = (self.scroll + 10).min(max);
                                        if self.scroll == max {
                                            self.follow = true;
                                        }
                                    }
                                }
                                KeyCode::Left => {
                                    self.cursor = self.cursor.saturating_sub(1);
                                }
                                KeyCode::Right => {
                                    self.cursor =
                                        (self.cursor + 1).min(self.input.chars().count());
                                }
                                KeyCode::Home => self.cursor = 0,
                                KeyCode::End => self.cursor = self.input.chars().count(),
                                KeyCode::Backspace => self.backspace(),
                                KeyCode::Delete => self.delete(),
                                KeyCode::Char(ch) => self.insert_char(ch),
                                KeyCode::Enter => {
                                    if self.busy || self.input.trim().is_empty() {
                                        continue;
                                    }
                                    // 面板打开且还没选中候选项本身时，Enter 先补全。
                                    let palette = self.palette();
                                    if let Some(selected) = palette
                                        .get(self.palette_selected.min(palette.len().saturating_sub(1)))
                                    {
                                        if self.input.trim_end() != selected.value.trim_end() {
                                            self.complete_palette(&palette);
                                            self.draw(terminal)?;
                                            continue;
                                        }
                                    }
                                    let answer = std::mem::take(&mut self.input);
                                    self.cursor = 0;
                                    self.palette_selected = 0;
                                    self.history_pos = None;
                                    self.follow = true;
                                    if !answer.trim().is_empty() {
                                        self.input_history.push(answer.clone());
                                    }
                                    if answer.trim() == "/quit" {
                                        break;
                                    }

                                    if answer.starts_with('/') {
                                        self.push(Role::User, answer.clone());
                                        match commands::parse(&answer) {
                                            Ok(Some(commands::Command::Quit)) => break,
                                            Ok(Some(
                                                commands::Command::Configure
                                                | commands::Command::Config,
                                            )) => {
                                                self.push(
                                                    Role::System,
                                                    "TUI 中不支持配置向导；请退出后使用 opensay --no-tui。"
                                                        .to_string(),
                                                );
                                            }
                                            Ok(Some(commands::Command::Chat)) => {
                                                if self.session_id.is_none() {
                                                    self.push(
                                                        Role::System,
                                                        "请先使用 /topic <话题> 新建会话"
                                                            .to_string(),
                                                    );
                                                } else {
                                                    self.free_chat = !self.free_chat;
                                                    self.status.hint = if self.free_chat {
                                                        "助力".to_string()
                                                    } else {
                                                        "输入回答".to_string()
                                                    };
                                                    self.push(
                                                        Role::System,
                                                        if self.free_chat {
                                                            "已进入助力模式（/chat 退出）"
                                                        } else {
                                                            "已退出助力模式，回到陪练模式"
                                                        },
                                                    );
                                                }
                                            }
                                            Ok(Some(commands::Command::Pick { query, limit })) => {
                                                self.set_busy(true, "加载会话…");
                                                let tx = tx.clone();
                                                let service = Arc::clone(&self.service);
                                                spawn_cancellable(self.cancel.clone(), async move {
                                                    let result = match query {
                                                        Some(keyword) => {
                                                            service
                                                                .search_sessions(
                                                                    keyword,
                                                                    limit,
                                                                    SessionSort::Recent,
                                                                    SessionFilter::All,
                                                                )
                                                                .await
                                                        }
                                                        None => {
                                                            service
                                                                .list_sessions(
                                                                    limit,
                                                                    SessionSort::Recent,
                                                                    SessionFilter::All,
                                                                )
                                                                .await
                                                        }
                                                    };
                                                    match result {
                                                        Ok(sessions) => {
                                                            let _ =
                                                                tx.send(UiEvent::Picker(sessions));
                                                        }
                                                        Err(e) => {
                                                            let _ = tx.send(UiEvent::Message(
                                                                Role::System,
                                                                format!("加载会话失败：{e}"),
                                                            ));
                                                            let _ = tx.send(UiEvent::Status(Box::new(StatusUpdate {
                                                                hint: Some(
                                                                    "输入回答".to_string(),
                                                                ),
                                                                busy: Some(false),
                                                                attempts: None,
                                                                round: None,
                                                            })));
                                                        }
                                                    }
                                                });
                                            }
                                            Ok(Some(command)) => {
                                                self.set_busy(true, "执行命令中…");
                                                let tx = tx.clone();
                                                let service = Arc::clone(&self.service);
                                                let config = Arc::clone(&self.config);
                                                let current = commands::CurrentSession {
                                                    id: self.session_id.clone(),
                                                };
                                                spawn_cancellable(self.cancel.clone(), async move {
                                                    let outcome = commands::execute(
                                                        command, &service, &config, &current,
                                                    )
                                                    .await;
                                                    let _ = tx.send(UiEvent::Command(Box::new(outcome)));
                                                });
                                            }
                                            Ok(None) => {}
                                            Err(e) => self.push(Role::System, e),
                                        }
                                        self.draw(terminal)?;
                                        continue;
                                    }

                                    self.push(Role::User, answer.clone());
                                    if self.session_id.is_none() {
                                        self.push(
                                            Role::System,
                                            "请先使用 /topic <话题> 新建会话".to_string(),
                                        );
                                        self.draw(terminal)?;
                                        continue;
                                    }
                                    let tx = tx.clone();
                                    let service = Arc::clone(&self.service);
                                    let config = Arc::clone(&self.config);
                                    if self.free_chat {
                                        let history = self.chat_history.clone();
                                        spawn_cancellable(self.cancel.clone(), async move {
                                            run_chat(&service, &config, answer, history, tx).await;
                                        });
                                    } else {
                                        let topic = self.topic.clone();
                                        let session_topic = self.session_topic.clone();
                                        let history = self.chat_history.clone();
                                        spawn_cancellable(self.cancel.clone(), async move {
                                            run_turn(
                                                &service,
                                                &config,
                                                &topic,
                                                &session_topic,
                                                answer,
                                                history,
                                                tx,
                                            )
                                            .await;
                                        });
                                    }
                                }
                                _ => {}
                            }
                            self.sync_arg_sessions(tx);
                            self.draw(terminal)?;
                        }
                    } else if self.busy {
                        // 空闲轮询顺带驱动转圈动画。
                        self.tick = self.tick.wrapping_add(1);
                        self.draw(terminal)?;
                    }
                }
                Some(ui_event) = rx.recv() => {
                    self.apply(ui_event);
                    self.draw(terminal)?;
                }
            }
        }
        Ok(())
    }

    /// 对话区可滚动的最大行数（按预折行结果计算，和渲染保持一致）。
    fn max_scroll(&self, terminal: &Term) -> usize {
        let width = match terminal.size() {
            Ok(size) => size.width.saturating_sub(2) as usize,
            Err(_) => return 0,
        };
        let height = match terminal.size() {
            Ok(size) => size.height,
            Err(_) => return 0,
        };
        let view_height = height.saturating_sub(7) as usize;
        let lines = self.conversation_lines(width).len();
        lines.saturating_sub(view_height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_prefix_beats_substring_beats_subsequence() {
        let prefix = fuzzy_score("/top", "/topic").unwrap();
        let substring = fuzzy_score("pic", "/topic").unwrap();
        let subsequence = fuzzy_score("/tpc", "/topic").unwrap();
        assert!(
            prefix < substring && substring < subsequence,
            "{prefix} < {substring} < {subsequence}"
        );
        assert_eq!(fuzzy_score("/zzz", "/topic"), None);
    }

    #[test]
    fn fuzzy_matches_chinese_descriptions_and_empty_query() {
        assert!(substring_score("会话", "列出 / 搜索历史会话").is_some());
        assert_eq!(substring_score("不存在", "列出 / 搜索历史会话"), None);
        assert_eq!(fuzzy_score("", "/quit"), Some(0));
    }
}
