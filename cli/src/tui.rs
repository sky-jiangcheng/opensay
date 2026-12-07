//! opencode 风格全屏 TUI：对话区 / 输入区 / 状态栏，流式 token 实时渲染。
//!
//! 业务计算全部在 `CoachService`；本模块只负责输入采集与渲染，不含规则。

use opensay_app::CoachService;
use opensay_core::{Config, PracticeState, Session, SessionFilter, SessionSort};
use opensay_model::ChatMessage;
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
    Terminal,
};
use std::io::{self, Stdout};
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::commands;

type Term = Terminal<CrosstermBackend<Stdout>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Coach,
    /// 中文提示助手小译：陪练里额外出现的那个说中文的角色。
    Hint,
    System,
}

struct Message {
    role: Role,
    text: String,
}

impl Message {
    fn new(role: Role, text: impl Into<String>) -> Self {
        Message {
            role,
            text: text.into(),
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
}

enum UiEvent {
    /// 一段得分/系统文本（追加为新消息）。
    Message(Role, String),
    /// 流式 token：追加到当前老师消息。
    Token(String),
    /// 流式内容作废：模型说成中文，要重来一次。
    Reset,
    /// 状态字段更新。
    Status(Box<StatusUpdate>),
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
                })),
                crate::turn::TurnEvent::Token(delta) => UiEvent::Token(delta),
                crate::turn::TurnEvent::Reset => UiEvent::Reset,
                crate::turn::TurnEvent::Report(text) => UiEvent::Message(Role::Coach, text),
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
        })));
    }
    let _ = tx.send(UiEvent::Status(Box::new(StatusUpdate {
        hint: Some("输入回答".to_string()),
        busy: Some(false),
        attempts: None,
    })));
    let _ = tx.send(UiEvent::History(history));
    let _ = tx.send(UiEvent::Done);
}

/// 自由对话：不推进状态机，仅维护上下文并落库。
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
    })));

    if let Err(e) = service
        .record_message("user".to_string(), text.clone())
        .await
    {
        send(UiEvent::Message(Role::System, format!("保存消息失败：{e}")));
    }
    history.push(ChatMessage::user(text));
    let mut streamed = String::new();
    match service
        .chat_stream(config, history.clone(), |event| match event {
            opensay_app::StreamEvent::Token(delta) => {
                streamed.push_str(delta);
                send(UiEvent::Token(delta.to_string()));
            }
            opensay_app::StreamEvent::Reset => {
                streamed.clear();
                send(UiEvent::Reset);
            }
        })
        .await
    {
        Ok(text) => {
            let text = if text.trim().is_empty() {
                streamed
            } else {
                text
            };
            if text.trim().is_empty() {
                history.pop();
            } else {
                if let Err(e) = service
                    .record_message("assistant".to_string(), text.clone())
                    .await
                {
                    send(UiEvent::Message(
                        Role::System,
                        format!("保存老师回复失败：{e}"),
                    ));
                }
                history.push(ChatMessage::assistant(text));
            }
        }
        Err(e) => {
            history.pop();
            send(UiEvent::Message(Role::System, format!("对话失败：{e}")));
        }
    }

    send(UiEvent::Status(Box::new(StatusUpdate {
        hint: Some("自由对话".to_string()),
        busy: Some(false),
        attempts: None,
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
    hint: String,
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
    status: Status,
    scroll: usize,
    /// 追加内容时是否跟到最新一行；用户主动上滚后暂停，提交时恢复。
    follow: bool,
    busy: bool,
    chat_history: Vec<ChatMessage>,
    free_chat: bool,
    picker: Option<Picker>,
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
        let mut messages: Vec<Message> = startup_warnings
            .into_iter()
            .map(|warning| Message::new(Role::System, format!("警告：{warning}")))
            .collect();
        messages.push(Message::new(
            Role::System,
            if has_session {
                "会话已开始。输入回答提交打分，/help 查看会话命令，Esc 退出。".to_string()
            } else {
                "尚未开始会话：/topic <话题> 新建，或 /pick、/restore 恢复历史。\n/help 查看命令，Esc 退出。".to_string()
            },
        ));
        Tui {
            config,
            service,
            session_topic: topic.clone(),
            topic,
            session_id,
            messages,
            input: String::new(),
            status: Status {
                provider,
                model,
                attempts: "0/0".to_string(),
                hint: if has_session {
                    "输入回答".to_string()
                } else {
                    "请先新建或恢复会话".to_string()
                },
            },
            scroll: 0,
            follow: true,
            busy: false,
            chat_history: Vec::new(),
            free_chat: false,
            picker: None,
        }
    }

    fn push(&mut self, role: Role, text: impl Into<String>) {
        self.messages.push(Message::new(role, text));
    }

    fn apply(&mut self, event: UiEvent) {
        match event {
            UiEvent::Message(role, text) => self.push(role, text),
            UiEvent::Reset => {
                // 作废：把刚流入老师消息的那半句清掉，等重试的内容。
                if self.messages.last().map(|m| m.role) == Some(Role::Coach) {
                    if let Some(last) = self.messages.last_mut() {
                        last.text.clear();
                    }
                }
            }
            UiEvent::Token(delta) => {
                if self.messages.last().map(|m| m.role) != Some(Role::Coach) {
                    self.push(Role::Coach, "");
                }
                if let Some(last) = self.messages.last_mut() {
                    last.text.push_str(&delta);
                }
            }
            UiEvent::Status(update) => {
                let StatusUpdate {
                    attempts,
                    hint,
                    busy,
                } = *update;
                if let Some(v) = attempts {
                    self.status.attempts = v;
                }
                if let Some(v) = hint {
                    self.status.hint = v;
                }
                if let Some(v) = busy {
                    self.busy = v;
                }
            }
            UiEvent::Command(outcome) => self.apply_command(*outcome),
            UiEvent::History(history) => self.chat_history = history,
            UiEvent::Prompt(prompt) => self.topic = prompt,
            UiEvent::Picker(sessions) => {
                self.busy = false;
                if sessions.is_empty() {
                    self.push(Role::System, "没有符合条件的会话");
                    self.picker = None;
                    self.status.hint = "输入回答".to_string();
                } else {
                    self.picker = Some(Picker {
                        sessions,
                        selected: 0,
                    });
                    self.status.hint = "↑↓ 选择 · Enter 打开 · Esc 关闭".to_string();
                }
            }
            UiEvent::Done => {}
        }
    }

    /// 对话区可滚动的最大行数。标题栏 / 输入区 / 状态栏各占 3 行，正文再扣上下边框。
    fn max_scroll(&self, terminal: &Term) -> usize {
        let height = match terminal.size() {
            Ok(size) => size.height,
            Err(_) => return 0,
        };
        let view_height = height.saturating_sub(11) as usize;
        let lines: usize = self
            .messages
            .iter()
            .map(|m| m.text.split('\n').count() + 1)
            .sum();
        lines.saturating_sub(view_height)
    }

    fn apply_command(&mut self, outcome: commands::Outcome) {
        self.busy = false;
        self.status.hint = "输入回答".to_string();
        let mut reset_status = false;

        if outcome.toggle_chat {
            if self.session_id.is_none() {
                self.push(Role::System, "请先使用 /topic <话题> 新建会话");
            } else {
                self.free_chat = !self.free_chat;
                self.status.hint = if self.free_chat {
                    "自由对话".to_string()
                } else {
                    "输入回答".to_string()
                };
                self.push(
                    Role::System,
                    if self.free_chat {
                        "已进入自由对话模式（/chat 退出）"
                    } else {
                        "已退出自由对话模式，回到陪练模式"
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
            self.push(Role::System, format!("当前问题：{}", self.topic));
        }

        if let Some(snapshot) = &outcome.snapshot {
            self.status.attempts = format!("{}/{}", snapshot.attempts, snapshot.max_attempts);
            self.status.hint = match snapshot.state {
                PracticeState::NeedsCorrection => "修改后重新提交",
                PracticeState::AwaitingScore => "等待打分",
                _ => "输入回答",
            }
            .to_string();
        } else if reset_status {
            self.status.attempts = "0/0".to_string();
        }
        if self.session_id.is_none() {
            self.status.hint = "请先新建或恢复会话".to_string();
        }
    }

    fn draw(&self, terminal: &mut Term) -> io::Result<()> {
        let size = terminal.size()?;
        let area = Rect::new(0, 0, size.width, size.height);
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(5),
                Constraint::Length(3),
                Constraint::Length(3),
            ])
            .split(area);

        let title = Paragraph::new(format!(
            " 开口 OpenSay  ·  {}  ·  {}  ·  第 {} 次",
            self.status.provider, self.status.model, self.status.attempts
        ))
        .style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
        .block(Block::default().borders(Borders::BOTTOM));

        let lines: Vec<Line> = self
            .messages
            .iter()
            .flat_map(|m| {
                let (prefix, color) = match m.role {
                    Role::User => ("你  ", Color::Green),
                    Role::Coach => ("老师", Color::Yellow),
                    Role::Hint => ("小译", Color::Magenta),
                    Role::System => ("系统", Color::DarkGray),
                };
                let mut parts: Vec<Line> = Vec::new();
                for (i, text) in m.text.split('\n').enumerate() {
                    parts.push(Line::from(vec![
                        Span::styled(
                            if i == 0 { prefix } else { "    " },
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(text.to_string(), Style::default().fg(Color::White)),
                    ]));
                }
                parts.push(Line::from(""));
                parts
            })
            .collect();

        let view_height = chunks[1].height.saturating_sub(2) as usize;
        let max_scroll = lines.len().saturating_sub(view_height);
        let scroll = if self.follow {
            max_scroll
        } else {
            self.scroll.min(max_scroll)
        };
        let body = Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll as u16, 0))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(if self.topic.is_empty() {
                        " 对话 ".to_string()
                    } else {
                        format!(" 对话 · 当前问题：{} ", self.topic)
                    }),
            );

        let input_widget = Paragraph::new(format!("> {}", self.input))
            .style(Style::default().fg(Color::White))
            .block(Block::default().borders(Borders::ALL).title(if self.busy {
                " 输入（处理中） "
            } else {
                " 输入 "
            }));

        let status = Paragraph::new(format!(
            " {}  |  ↑↓ 滚动 · Enter 提交 · Esc 退出",
            self.status.hint
        ))
        .style(Style::default().fg(Color::DarkGray))
        .block(Block::default().borders(Borders::TOP));

        // 一帧画完：ratatui 每次 draw 都会清掉上一帧，分块画只会留下最后一块。
        terminal.draw(|f| {
            f.render_widget(title, chunks[0]);
            f.render_widget(body, chunks[1]);
            f.render_widget(input_widget, chunks[2]);
            f.render_widget(status, chunks[3]);

            if let Some(picker) = &self.picker {
                let picker_area = centered_rect(72, 60, area);
                let lines: Vec<Line> = picker
                    .sessions
                    .iter()
                    .enumerate()
                    .map(|(index, session)| {
                        let selected = index == picker.selected;
                        Line::from(vec![
                            Span::styled(
                                if selected { "▸ " } else { "  " },
                                Style::default()
                                    .fg(Color::Cyan)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                format!(
                                    "{}{} · {}",
                                    if session.pinned { "[置顶] " } else { "" },
                                    session.topic,
                                    commands::relative_time(
                                        session.started_at,
                                        std::time::SystemTime::now()
                                            .duration_since(std::time::UNIX_EPOCH)
                                            .map(|d| d.as_millis() as i64)
                                            .unwrap_or(0)
                                    )
                                ),
                                Style::default().fg(if selected { Color::White } else { Color::Gray }),
                            ),
                        ])
                    })
                    .collect();
                let widget = Paragraph::new(lines).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" 选择会话 · ↑↓ 移动 · Enter 打开 · Esc 关闭 "),
                );
                f.render_widget(Clear, picker_area);
                f.render_widget(widget, picker_area);
            }
        })?;

        Ok(())
    }

    pub async fn run(mut self) -> io::Result<()> {
        use crossterm::{
            event::{DisableMouseCapture, EnableMouseCapture},
            execute,
            terminal::{
                disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
            },
        };

        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let mut terminal = Term::new(CrosstermBackend::new(stdout))?;
        terminal.clear()?;

        let (tx, mut rx) = mpsc::unbounded_channel::<UiEvent>();
        let result = self.event_loop(&mut terminal, &tx, &mut rx).await;

        disable_raw_mode()?;
        execute!(
            terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        )?;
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
            if !s.prompt.trim().is_empty() {
                self.topic = s.prompt;
            }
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

                            if self.picker.is_some() {
                                match key.code {
                                    KeyCode::Esc => {
                                        self.picker = None;
                                        self.status.hint = "输入回答".to_string();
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
                                            self.busy = true;
                                            self.status.hint = "恢复会话中…".to_string();
                                            let tx = tx.clone();
                                            let service = Arc::clone(&self.service);
                                            let config = Arc::clone(&self.config);
                                            tokio::spawn(async move {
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

                            match key.code {
                                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                                KeyCode::Esc => break,
                                KeyCode::Up => {
                                    if self.follow {
                                        self.scroll = self.max_scroll(terminal);
                                        self.follow = false;
                                    }
                                    self.scroll = self.scroll.saturating_sub(1);
                                }
                                KeyCode::Down => {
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
                                KeyCode::Backspace => { self.input.pop(); }
                                KeyCode::Char(ch) => self.input.push(ch),
                                KeyCode::Enter => {
                                    if self.busy || self.input.trim().is_empty() {
                                        continue;
                                    }
                                    let answer = std::mem::take(&mut self.input);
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
                                                        "自由对话".to_string()
                                                    } else {
                                                        "输入回答".to_string()
                                                    };
                                                    self.push(
                                                        Role::System,
                                                        if self.free_chat {
                                                            "已进入自由对话模式（/chat 退出）"
                                                        } else {
                                                            "已退出自由对话模式，回到陪练模式"
                                                        },
                                                    );
                                                }
                                            }
                                            Ok(Some(commands::Command::Pick { query, limit })) => {
                                                self.busy = true;
                                                self.status.hint = "加载会话…".to_string();
                                                let tx = tx.clone();
                                                let service = Arc::clone(&self.service);
                                                tokio::spawn(async move {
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
                                                            })));
                                                        }
                                                    }
                                                });
                                            }
                                            Ok(Some(command)) => {
                                                self.busy = true;
                                                self.status.hint = "执行命令中…".to_string();
                                                let tx = tx.clone();
                                                let service = Arc::clone(&self.service);
                                                let config = Arc::clone(&self.config);
                                                let current = commands::CurrentSession {
                                                    id: self.session_id.clone(),
                                                };
                                                tokio::spawn(async move {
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
                                        tokio::spawn(async move {
                                            run_chat(&service, &config, answer, history, tx).await;
                                        });
                                    } else {
                                        let topic = self.topic.clone();
                                        let session_topic = self.session_topic.clone();
                                        let history = self.chat_history.clone();
                                        tokio::spawn(async move {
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
                            self.draw(terminal)?;
                        }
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
}
