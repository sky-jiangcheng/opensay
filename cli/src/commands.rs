//! CLI 会话命令：行模式与全屏 TUI 共用同一套解析和执行逻辑。
//!
//! 业务全部委托给 `CoachService`，这里只负责命令语法、结果文案与历史回放格式。

use opensay_app::CoachService;
use opensay_core::{
    Config, MachineSnapshot, MessageRecord, MistakeItem, PracticeState, ScoreRecord, Session,
    SessionFilter, SessionHistory, SessionMode, SessionSort, TurnRecord, Verdict,
};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub const HELP: &str = "\
会话命令：
  /sessions [关键词] [--pinned|--low|--recent] [--sort recent|oldest|topic] [--limit N]
  /restore <会话 id>        恢复会话并回放历史
  /topic <话题>             新建会话
  /pin <会话 id>            置顶 / 取消置顶
  /unpin <会话 id>          取消置顶
  /rename <会话 id> <新话题>
  /delete <会话 id> [--yes] 删除会话（需 --yes 确认）
  /export [会话 id] [md|json] [路径]
  /review [--below N] [--limit N]  列出低分轮次（错题本）
  /trail [会话 id]          查看轮次得分轨迹
  /pick [关键词]            选择并恢复会话（TUI 支持 ↑↓）
  /chat                     切换助力模式（每句给更优表达并续聊）
  /config                   查看当前配置（仅行模式）
  /configure                重新配置（仅行模式）
  /help                     显示帮助
  /quit                     退出

全屏 TUI 支持以上会话命令（/configure、/config 请用 --no-tui 行模式）。
TUI 键位：F1 或空输入时按 ? 打开帮助浮层；/ 命令面板（支持模糊搜索与会话 id 补全）；
Ctrl+C 忙时中断当前请求、空闲时退出；Esc 退出。";

/// 斜杠命令面板的条目：命令名 + 一句话说明。
/// 与 [`HELP`] 保持同一份命令集合，输入框里敲 `/` 时展示。
pub const COMMAND_PALETTE: &[(&str, &str)] = &[
    ("/topic", "新建会话并开始一轮练习"),
    ("/pick", "选择并恢复一个历史会话"),
    ("/sessions", "列出 / 搜索历史会话"),
    ("/restore", "按 id 恢复会话并回放历史"),
    ("/chat", "切换助力模式（每句给更优表达并续聊）"),
    ("/review", "查看低分轮次（错题本）"),
    ("/trail", "查看当前会话的得分轨迹"),
    ("/pin", "置顶 / 取消置顶会话"),
    ("/unpin", "取消置顶会话"),
    ("/rename", "重命名会话"),
    ("/delete", "删除会话"),
    ("/export", "导出会话为 Markdown / JSON"),
    ("/config", "查看当前配置（行模式）"),
    ("/configure", "重新配置 provider（行模式）"),
    ("/help", "显示全部命令"),
    ("/quit", "退出"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportKind {
    Markdown,
    Json,
}

impl ExportKind {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "md" | "markdown" => Some(ExportKind::Markdown),
            "json" => Some(ExportKind::Json),
            _ => None,
        }
    }

    fn as_arg(self) -> &'static str {
        match self {
            ExportKind::Markdown => "markdown",
            ExportKind::Json => "json",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterSpec {
    All,
    Pinned,
    LowScore,
    Recent,
}

impl FilterSpec {
    fn resolve(self, confirm_score: u8, now: i64) -> SessionFilter {
        match self {
            FilterSpec::All => SessionFilter::All,
            FilterSpec::Pinned => SessionFilter::Pinned,
            FilterSpec::LowScore => SessionFilter::LowScore(confirm_score),
            FilterSpec::Recent => SessionFilter::Since(now - 7 * 24 * 60 * 60 * 1000),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionQuery {
    pub query: Option<String>,
    pub sort: SessionSort,
    pub filter: FilterSpec,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help,
    Quit,
    NewTopic(String),
    Sessions(SessionQuery),
    Restore(String),
    Pin(String),
    Unpin(String),
    Rename {
        id: String,
        topic: String,
    },
    Delete {
        id: String,
        confirm: bool,
    },
    Export {
        id: Option<String>,
        format: ExportKind,
        path: Option<PathBuf>,
    },
    Configure,
    Config,
    Chat,
    Review {
        below: Option<u8>,
        limit: usize,
    },
    Trail(Option<String>),
    Pick {
        query: Option<String>,
        limit: usize,
    },
    Unknown(String),
}

/// 解析以 `/` 开头的命令；非命令输入返回 `Ok(None)`。
pub fn parse(input: &str) -> Result<Option<Command>, String> {
    let input = input.trim();
    if !input.starts_with('/') {
        return Ok(None);
    }
    let (name, rest) = match input.split_once(char::is_whitespace) {
        Some((name, rest)) => (name.to_ascii_lowercase(), rest.trim()),
        None => (input.to_ascii_lowercase(), ""),
    };

    let command = match name.as_str() {
        "/quit" | "/exit" => Command::Quit,
        "/help" => Command::Help,
        "/topic" => {
            if rest.is_empty() {
                return Err("用法: /topic <话题>".to_string());
            }
            Command::NewTopic(rest.to_string())
        }
        "/sessions" => parse_sessions(rest)?,
        "/chat" => Command::Chat,
        "/review" => parse_review(rest)?,
        "/trail" => Command::Trail((!rest.is_empty()).then(|| rest.to_string())),
        "/pick" => parse_pick(rest)?,
        "/restore" => {
            if rest.is_empty() {
                return Err("用法: /restore <会话 id>".to_string());
            }
            Command::Restore(rest.to_string())
        }
        "/pin" => {
            if rest.is_empty() {
                return Err("用法: /pin <会话 id>".to_string());
            }
            Command::Pin(rest.to_string())
        }
        "/unpin" => {
            if rest.is_empty() {
                return Err("用法: /unpin <会话 id>".to_string());
            }
            Command::Unpin(rest.to_string())
        }
        "/rename" => {
            let (id, topic) = rest
                .split_once(char::is_whitespace)
                .ok_or_else(|| "用法: /rename <会话 id> <新话题>".to_string())?;
            let topic = topic.trim();
            if id.is_empty() || topic.is_empty() {
                return Err("用法: /rename <会话 id> <新话题>".to_string());
            }
            Command::Rename {
                id: id.to_string(),
                topic: topic.to_string(),
            }
        }
        "/delete" => parse_delete(rest)?,
        "/export" => parse_export(rest)?,
        "/configure" => Command::Configure,
        "/config" => Command::Config,
        other => Command::Unknown(other.to_string()),
    };
    Ok(Some(command))
}

fn parse_sessions(rest: &str) -> Result<Command, String> {
    let mut words = Vec::new();
    let mut sort = SessionSort::Recent;
    let mut filter = FilterSpec::All;
    let mut limit = 20usize;

    let mut it = rest.split_whitespace();
    while let Some(token) = it.next() {
        match token {
            "--pinned" => filter = FilterSpec::Pinned,
            "--low" | "--low-score" => filter = FilterSpec::LowScore,
            "--recent" | "--7d" => filter = FilterSpec::Recent,
            "--sort" => {
                let value = it.next().ok_or("--sort 缺少取值")?;
                sort = SessionSort::parse(value).ok_or_else(|| format!("未知排序: {value}"))?;
            }
            "--limit" => {
                let value = it.next().ok_or("--limit 缺少取值")?;
                limit = value.parse().map_err(|_| format!("无效 limit: {value}"))?;
            }
            other if other.starts_with("--") => return Err(format!("未知参数: {other}")),
            word => words.push(word),
        }
    }
    if limit == 0 {
        return Err("limit 必须大于 0".to_string());
    }

    Ok(Command::Sessions(SessionQuery {
        query: (!words.is_empty()).then(|| words.join(" ")),
        sort,
        filter,
        limit,
    }))
}

fn parse_delete(rest: &str) -> Result<Command, String> {
    let mut id = None;
    let mut confirm = false;
    for token in rest.split_whitespace() {
        match token {
            "--yes" | "-y" => confirm = true,
            other if other.starts_with('-') => return Err(format!("未知参数: {other}")),
            other => {
                if id.is_some() {
                    return Err("用法: /delete <会话 id> [--yes]".to_string());
                }
                id = Some(other.to_string());
            }
        }
    }
    Ok(Command::Delete {
        id: id.ok_or_else(|| "用法: /delete <会话 id> [--yes]".to_string())?,
        confirm,
    })
}

fn parse_review(rest: &str) -> Result<Command, String> {
    let mut below = None;
    let mut limit = 20usize;
    let mut it = rest.split_whitespace();
    while let Some(token) = it.next() {
        match token {
            "--below" => {
                let value = it.next().ok_or("--below 缺少取值")?;
                let parsed: u8 = value
                    .parse()
                    .map_err(|_| format!("无效 --below: {value}"))?;
                if parsed > 100 {
                    return Err("--below 必须在 0-100 之间".to_string());
                }
                below = Some(parsed);
            }
            "--limit" => {
                let value = it.next().ok_or("--limit 缺少取值")?;
                limit = value.parse().map_err(|_| format!("无效 limit: {value}"))?;
            }
            other => return Err(format!("未知参数: {other}")),
        }
    }
    if limit == 0 {
        return Err("limit 必须大于 0".to_string());
    }
    Ok(Command::Review { below, limit })
}

fn parse_pick(rest: &str) -> Result<Command, String> {
    let mut words = Vec::new();
    let mut limit = 20usize;
    let mut it = rest.split_whitespace();
    while let Some(token) = it.next() {
        match token {
            "--limit" => {
                let value = it.next().ok_or("--limit 缺少取值")?;
                limit = value.parse().map_err(|_| format!("无效 limit: {value}"))?;
            }
            other if other.starts_with("--") => return Err(format!("未知参数: {other}")),
            word => words.push(word),
        }
    }
    if limit == 0 {
        return Err("limit 必须大于 0".to_string());
    }
    Ok(Command::Pick {
        query: (!words.is_empty()).then(|| words.join(" ")),
        limit,
    })
}

fn parse_export(rest: &str) -> Result<Command, String> {
    let mut tokens = rest.split_whitespace().peekable();
    let mut id = None;
    let mut format = ExportKind::Markdown;

    if let Some(first) = tokens.next() {
        if let Some(parsed) = ExportKind::parse(first) {
            format = parsed;
        } else {
            id = Some(first.to_string());
            if let Some(next) = tokens.peek() {
                if let Some(parsed) = ExportKind::parse(next) {
                    format = parsed;
                    tokens.next();
                }
            }
        }
    }

    let path: Vec<&str> = tokens.collect();
    Ok(Command::Export {
        id,
        format,
        path: (!path.is_empty()).then(|| PathBuf::from(path.join(" "))),
    })
}

#[derive(Debug, Clone, Default)]
pub struct CurrentSession {
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Restored {
    pub session: Session,
    pub history: SessionHistory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    User,
    Coach,
    /// 中文提示助手小译：陪练里额外出现的那个说中文的角色。
    Hint,
    System,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptLine {
    pub speaker: Speaker,
    pub text: String,
}

impl TranscriptLine {
    fn system(text: impl Into<String>) -> Self {
        TranscriptLine {
            speaker: Speaker::System,
            text: text.into(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub lines: Vec<String>,
    pub started: Option<Session>,
    pub restored: Option<Restored>,
    pub renamed: Option<Session>,
    pub deleted: Option<String>,
    pub snapshot: Option<MachineSnapshot>,
    pub quit: bool,
    pub toggle_chat: bool,
}

pub async fn execute(
    command: Command,
    service: &CoachService,
    config: &Config,
    current: &CurrentSession,
) -> Outcome {
    let mut out = Outcome::default();

    match command {
        Command::Help => out.lines.push(HELP.to_string()),
        Command::Quit => out.quit = true,
        Command::NewTopic(topic) => {
            // 对话对象沿用配置里当前选的人，CLI 与桌面端保持一致。
            match service
                .start_session(config, topic, config.app.role, SessionMode::Coach)
                .await
            {
                Ok(session) => {
                    out.lines
                        .push(format!("会话已开始 · 话题「{}」", session.topic));
                    out.started = Some(session);
                }
                Err(e) => out.lines.push(format!("开始会话失败: {e}")),
            }
        }
        Command::Sessions(query) => {
            let now = now_millis();
            let filter = query
                .filter
                .resolve(config.correction.thresholds.confirm_score, now);
            let result = match query.query {
                Some(keyword) => {
                    service
                        .search_sessions(keyword, query.limit, query.sort, filter)
                        .await
                }
                None => service.list_sessions(query.limit, query.sort, filter).await,
            };
            match result {
                Ok(sessions) => {
                    if sessions.is_empty() {
                        out.lines.push("没有符合条件的会话".to_string());
                    } else {
                        out.lines.extend(format_sessions(&sessions, now));
                    }
                }
                Err(e) => out.lines.push(format!("查询会话失败: {e}")),
            }
        }
        Command::Restore(id) => match restore(service, id).await {
            Ok((session, history, snapshot)) => {
                out.lines.push(format!("已恢复会话「{}」", session.topic));
                out.restored = Some(Restored { session, history });
                out.snapshot = Some(snapshot);
            }
            Err(e) => out.lines.push(format!("恢复失败: {e}")),
        },
        Command::Pin(id) => match service.get_session(id.clone()).await {
            Ok(session) => match service.set_session_pinned(id, !session.pinned).await {
                Ok(updated) => out.lines.push(format!(
                    "{}「{}」",
                    if updated.pinned {
                        "已置顶"
                    } else {
                        "已取消置顶"
                    },
                    updated.topic
                )),
                Err(e) => out.lines.push(format!("更新置顶失败: {e}")),
            },
            Err(e) => out.lines.push(format!("查询会话失败: {e}")),
        },
        Command::Unpin(id) => match service.set_session_pinned(id, false).await {
            Ok(updated) => out.lines.push(format!("已取消置顶「{}」", updated.topic)),
            Err(e) => out.lines.push(format!("更新置顶失败: {e}")),
        },
        Command::Rename { id, topic } => match service.rename_session(id, topic).await {
            Ok(updated) => {
                out.lines.push(format!("已重命名为「{}」", updated.topic));
                out.renamed = Some(updated);
            }
            Err(e) => out.lines.push(format!("重命名失败: {e}")),
        },
        Command::Delete { id, confirm } => {
            if !confirm {
                out.lines
                    .push(format!("删除不可恢复。确认请执行 /delete {id} --yes"));
            } else {
                match service.delete_session(id.clone()).await {
                    Ok(()) => {
                        out.lines.push("会话已删除".to_string());
                        out.deleted = Some(id);
                    }
                    Err(e) => out.lines.push(format!("删除失败: {e}")),
                }
            }
        }
        Command::Export { id, format, path } => {
            let session_id = id.or_else(|| current.id.clone());
            let Some(session_id) = session_id else {
                out.lines
                    .push("当前没有会话可导出，请指定会话 id".to_string());
                return out;
            };
            match service
                .export_session(session_id, format.as_arg().to_string())
                .await
            {
                Ok(export) => {
                    let target = path
                        .map(|path| {
                            if path.is_dir() {
                                path.join(&export.filename)
                            } else {
                                path
                            }
                        })
                        .unwrap_or_else(|| PathBuf::from(&export.filename));
                    match std::fs::write(&target, export.content) {
                        Ok(()) => out.lines.push(format!("已导出到 {}", target.display())),
                        Err(e) => out
                            .lines
                            .push(format!("写入 {} 失败: {e}", target.display())),
                    }
                }
                Err(e) => out.lines.push(format!("导出失败: {e}")),
            }
        }
        Command::Configure | Command::Config => out.lines.push(
            "TUI 中不支持配置向导；请退出后使用 opensay --no-tui 执行 /configure 或 /config。"
                .to_string(),
        ),
        Command::Chat => out.toggle_chat = true,
        Command::Review { below, limit } => {
            let below = below.unwrap_or(config.correction.thresholds.confirm_score);
            match service.list_mistakes(below, limit).await {
                Ok(items) if items.is_empty() => {
                    out.lines.push(format!("没有低于 {below} 分的练习记录"));
                }
                Ok(items) => out.lines.extend(format_mistakes(&items)),
                Err(e) => out.lines.push(format!("读取错题本失败: {e}")),
            }
        }
        Command::Trail(id) => {
            let session_id = id.or_else(|| current.id.clone());
            let Some(session_id) = session_id else {
                out.lines
                    .push("当前没有会话可查看，请指定会话 id".to_string());
                return out;
            };
            match service.get_session(session_id.clone()).await {
                Ok(session) => match service.session_history(session_id).await {
                    Ok(history) => out.lines.extend(format_trail(&session, &history)),
                    Err(e) => out.lines.push(format!("读取轨迹失败: {e}")),
                },
                Err(e) => out.lines.push(format!("读取会话失败: {e}")),
            }
        }
        Command::Pick { query, limit } => {
            let result = match query {
                Some(keyword) => {
                    service
                        .search_sessions(keyword, limit, SessionSort::Recent, SessionFilter::All)
                        .await
                }
                None => {
                    service
                        .list_sessions(limit, SessionSort::Recent, SessionFilter::All)
                        .await
                }
            };
            match result {
                Ok(sessions) if sessions.is_empty() => {
                    out.lines.push("没有符合条件的会话".to_string());
                }
                Ok(sessions) => {
                    out.lines.extend(format_sessions(&sessions, now_millis()));
                    out.lines
                        .push("使用 /restore <id> 打开；TUI 下可用 ↑↓ 选择后回车".to_string());
                }
                Err(e) => out.lines.push(format!("查询会话失败: {e}")),
            }
        }
        Command::Unknown(name) => out
            .lines
            .push(format!("未知命令: {name}（输入 /help 查看帮助）")),
    }

    out
}

async fn restore(
    service: &CoachService,
    session_id: String,
) -> Result<(Session, SessionHistory, MachineSnapshot), String> {
    let session = service
        .get_session(session_id.clone())
        .await
        .map_err(|e| e.to_string())?;
    let history = service
        .session_history(session_id.clone())
        .await
        .map_err(|e| e.to_string())?;
    let snapshot = service
        .restore(session_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok((session, history, snapshot))
}

pub fn format_mistakes(items: &[MistakeItem]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            let score = item
                .score
                .as_ref()
                .map(|score| {
                    format!(
                        "{} 分 · {}",
                        score.total,
                        crate::turn::verdict_text(score.verdict)
                    )
                })
                .unwrap_or_else(|| "未打分".to_string());
            format!(
                "{} · 第 {} 轮 · {} · {}",
                item.topic, item.turn.ordinal, score, item.turn.session_id
            )
        })
        .collect()
}

pub fn format_trail(session: &Session, history: &SessionHistory) -> Vec<String> {
    let mut lines = vec![format!(
        "会话「{}」 · {} 轮 · {} 次打分",
        session.topic,
        history.turns.len(),
        history.scores.len()
    )];
    if history.turns.is_empty() {
        lines.push("还没有练习记录。".to_string());
        return lines;
    }
    for turn in &history.turns {
        let state = if was_released(turn, &history.scores) {
            "未达标放行"
        } else {
            crate::turn::state_text(turn.state)
        };
        lines.push(format!(
            "第 {} 轮 · {} · 尝试 {}",
            turn.ordinal, state, turn.attempts
        ));
        let mut scores: Vec<_> = history
            .scores
            .iter()
            .filter(|score| score.turn_id == turn.id)
            .collect();
        if scores.is_empty() {
            lines.push("  暂无打分".to_string());
        } else {
            scores.sort_by_key(|score| (score.created_at, score.attempt));
            for score in scores {
                lines.push(format!(
                    "  第 {} 次 · {} 分 · {}",
                    score.attempt,
                    score.total,
                    crate::turn::verdict_text(score.verdict)
                ));
            }
        }
    }
    lines
}

pub fn format_sessions(sessions: &[Session], now: i64) -> Vec<String> {
    sessions
        .iter()
        .map(|session| {
            // 分数和桌面端会话列表一样带出来：两边看的是同一份信息。
            let score = match session.last_score {
                Some(total) => format!(" · {total} 分"),
                None => String::new(),
            };
            format!(
                "{}{} · {}{} · {}",
                if session.pinned { "[置顶] " } else { "" },
                session.topic,
                session.id,
                score,
                relative_time(session.started_at, now)
            )
        })
        .collect()
}

pub fn relative_time(started_at: i64, now: i64) -> String {
    let minutes = now.saturating_sub(started_at).max(0) / 60_000;
    if minutes < 1 {
        "刚刚".to_string()
    } else if minutes < 60 {
        format!("{minutes} 分钟前")
    } else if minutes < 60 * 24 {
        format!("{} 小时前", minutes / 60)
    } else {
        format!("{} 天前", minutes / (60 * 24))
    }
}

/// 将落库历史展开成可回放的对话行，行模式与 TUI 各自渲染。
pub fn transcript(session: &Session, history: &SessionHistory) -> Vec<TranscriptLine> {
    let mut lines = vec![TranscriptLine::system(format!(
        "会话「{}」 · {} 轮 · {} 次打分",
        session.topic,
        history.turns.len(),
        history.scores.len()
    ))];

    if history.turns.is_empty() {
        lines.push(TranscriptLine::system("这个会话还没有练习记录。"));
        return lines;
    }

    for turn in &history.turns {
        let state = if was_released(turn, &history.scores) {
            "未达标放行"
        } else {
            crate::turn::state_text(turn.state)
        };
        let mut heading = format!(
            "第 {} 轮 · {} · 尝试 {}",
            turn.ordinal, state, turn.attempts
        );
        if !turn.prompt.trim().is_empty() {
            heading.push_str(&format!("\n当前问题：{}", turn.prompt));
        }
        lines.push(TranscriptLine::system(heading));

        let mut items: Vec<(i64, u8, TranscriptLine)> = Vec::new();
        for message in history.messages.iter().filter(|m| m.turn_id == turn.id) {
            items.push((message.created_at, 1, message_line(message)));
        }
        for score in history.scores.iter().filter(|s| s.turn_id == turn.id) {
            let released = turn.state == PracticeState::TurnComplete
                && score.attempt == turn.attempts
                && score.verdict == Verdict::NeedsCorrection;
            let mut text = format!(
                "评分 {} · {}",
                score.total,
                if released {
                    "未达标放行"
                } else {
                    crate::turn::verdict_text(score.verdict)
                }
            );
            for dimension in &score.dimensions {
                text.push_str(&format!(
                    "\n  {}：{} 分（权重 {:.0}%）",
                    dimension.name,
                    dimension.score,
                    dimension.weight * 100.0
                ));
                if let Some(comment) = &dimension.comment {
                    text.push_str(&format!("\n    点评：{comment}"));
                }
            }
            items.push((score.created_at, 2, TranscriptLine::system(text)));
        }
        items.sort_by_key(|(created_at, order, _)| (*created_at, *order));
        lines.extend(items.into_iter().map(|(_, _, line)| line));
    }

    lines
}

fn message_line(message: &MessageRecord) -> TranscriptLine {
    match message.role.as_str() {
        "user" => TranscriptLine {
            speaker: Speaker::User,
            text: message.content.clone(),
        },
        "assistant" => TranscriptLine {
            speaker: Speaker::Coach,
            text: message.content.clone(),
        },
        // 中文提示：说中文的那个角色，单独标名，别混进「老师」的话里。
        role if role == opensay_core::HINT_ROLE => TranscriptLine {
            speaker: Speaker::Hint,
            text: message.content.clone(),
        },
        _ => TranscriptLine::system(message.content.clone()),
    }
}

/// 是否属于「次数用尽后的最佳努力放行」。
///
/// 判定依据是**落库的状态**：`turn.state` 由状态机推进时写入，已经是权威值；
/// 而判定为 NeedsCorrection 却仍然 TurnComplete 的唯一路径就是「次数用尽强制放行」
/// （core 的 `state_after_score`）。这里不再自己推导公式，只读事实。
fn was_released(turn: &TurnRecord, scores: &[ScoreRecord]) -> bool {
    turn.state == PracticeState::TurnComplete
        && scores.iter().any(|score| {
            score.turn_id == turn.id
                && score.attempt == turn.attempts
                && score.verdict == Verdict::NeedsCorrection
        })
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use opensay_core::DimensionScore;

    fn session(id: &str, topic: &str, pinned: bool, started_at: i64) -> Session {
        Session {
            id: id.to_string(),
            topic: topic.to_string(),
            config_version: "1.0.0".to_string(),
            started_at,
            pinned,
            role: None,
            mode: SessionMode::Coach,
            target_language: opensay_core::Language::En,
            ui_language: opensay_core::UiLanguage::ZhCn,
            last_score: None,
        }
    }

    #[test]
    fn non_slash_input_is_not_a_command() {
        assert_eq!(parse("hello world").unwrap(), None);
    }

    #[test]
    fn parse_sessions_with_query_and_flags() {
        let parsed = parse("/sessions favorite food --pinned --sort topic --limit 5")
            .unwrap()
            .unwrap();
        assert_eq!(
            parsed,
            Command::Sessions(SessionQuery {
                query: Some("favorite food".to_string()),
                sort: SessionSort::Topic,
                filter: FilterSpec::Pinned,
                limit: 5,
            })
        );
    }

    #[test]
    fn parse_rename_keeps_topic_spaces() {
        let parsed = parse("/rename ses_1 My new topic").unwrap().unwrap();
        assert_eq!(
            parsed,
            Command::Rename {
                id: "ses_1".to_string(),
                topic: "My new topic".to_string(),
            }
        );
    }

    #[test]
    fn parse_delete_requires_confirmation() {
        let parsed = parse("/delete ses_1").unwrap().unwrap();
        assert_eq!(
            parsed,
            Command::Delete {
                id: "ses_1".to_string(),
                confirm: false,
            }
        );
        let parsed = parse("/delete ses_1 --yes").unwrap().unwrap();
        assert_eq!(
            parsed,
            Command::Delete {
                id: "ses_1".to_string(),
                confirm: true,
            }
        );
    }

    #[test]
    fn parse_export_defaults_to_current_markdown() {
        let parsed = parse("/export").unwrap().unwrap();
        assert_eq!(
            parsed,
            Command::Export {
                id: None,
                format: ExportKind::Markdown,
                path: None,
            }
        );

        let parsed = parse("/export ses_1 json out.json").unwrap().unwrap();
        assert_eq!(
            parsed,
            Command::Export {
                id: Some("ses_1".to_string()),
                format: ExportKind::Json,
                path: Some(PathBuf::from("out.json")),
            }
        );
    }

    #[test]
    fn parse_rejects_invalid_flags() {
        assert!(parse("/pin").is_err());
        assert!(parse("/sessions --sort newest").is_err());
        assert!(parse("/sessions --limit 0").is_err());
    }

    #[test]
    fn relative_time_boundaries() {
        let now = 10_000_000_000;
        assert_eq!(relative_time(now - 30_000, now), "刚刚");
        assert_eq!(relative_time(now - 5 * 60_000, now), "5 分钟前");
        assert_eq!(relative_time(now - 3 * 3_600_000, now), "3 小时前");
        assert_eq!(relative_time(now - 2 * 86_400_000, now), "2 天前");
    }

    #[test]
    fn format_sessions_marks_pinned() {
        let now = 1_000_000_000;
        let rows = format_sessions(
            &[
                session("ses_1", "Pinned", true, now - 60_000),
                session("ses_2", "Plain", false, now - 120_000),
            ],
            now,
        );
        assert_eq!(rows[0], "[置顶] Pinned · ses_1 · 1 分钟前");
        assert_eq!(rows[1], "Plain · ses_2 · 2 分钟前");
    }

    #[test]
    fn format_sessions_shows_last_score() {
        let now = 1_000_000_000;
        let mut scored = session("ses_1", "Scored", false, now - 60_000);
        scored.last_score = Some(88);
        let rows = format_sessions(
            &[scored, session("ses_2", "Plain", false, now - 120_000)],
            now,
        );
        assert_eq!(rows[0], "Scored · ses_1 · 88 分 · 1 分钟前");
        assert_eq!(rows[1], "Plain · ses_2 · 2 分钟前");
    }

    #[test]
    fn transcript_orders_messages_and_scores() {
        let session = session("ses_1", "Demo", false, 0);
        let turn = TurnRecord {
            id: "turn_1".to_string(),
            session_id: "ses_1".to_string(),
            ordinal: 1,
            prompt: String::new(),
            state: PracticeState::TurnComplete,
            attempts: 1,
            created_at: 10,
        };
        let mut history = SessionHistory {
            turns: vec![turn],
            messages: vec![
                MessageRecord {
                    id: "m1".to_string(),
                    turn_id: "turn_1".to_string(),
                    role: "user".to_string(),
                    content: "hello".to_string(),
                    created_at: 20,
                },
                MessageRecord {
                    id: "m2".to_string(),
                    turn_id: "turn_1".to_string(),
                    role: "assistant".to_string(),
                    content: "good".to_string(),
                    created_at: 40,
                },
            ],
            scores: vec![ScoreRecord {
                id: "s1".to_string(),
                turn_id: "turn_1".to_string(),
                attempt: 1,
                total: 92,
                verdict: Verdict::Confirmed,
                dimensions: vec![DimensionScore {
                    name: "语法".to_string(),
                    score: 92,
                    weight: 0.3,
                    comment: Some("语法准确".to_string()),
                }],
                model_id: "test".to_string(),
                created_at: 30,
                upgrade: None,
                alternatives: vec![],
            }],
        };

        let lines = transcript(&session, &history);
        assert!(matches!(lines[0].speaker, Speaker::System));
        assert_eq!(lines[1].text, "第 1 轮 · 本轮完成 · 尝试 1");
        assert_eq!(lines[2].speaker, Speaker::User);
        assert_eq!(lines[2].text, "hello");
        assert!(lines[3].text.starts_with("评分 92 · 通过"));
        assert!(lines[3].text.contains("语法：92 分（权重 30%）"));
        assert!(lines[3].text.contains("点评：语法准确"));
        assert_eq!(lines[4].speaker, Speaker::Coach);
        assert_eq!(lines[4].text, "good");

        history.scores[0].total = 70;
        history.scores[0].verdict = Verdict::NeedsCorrection;
        let released = transcript(&session, &history);
        assert_eq!(released[1].text, "第 1 轮 · 未达标放行 · 尝试 1");
        assert!(released[3].text.starts_with("评分 70 · 未达标放行"));
    }

    #[test]
    fn parse_chat_review_trail_and_pick() {
        assert_eq!(parse("/chat").unwrap().unwrap(), Command::Chat);
        assert_eq!(
            parse("/review --below 70 --limit 5").unwrap().unwrap(),
            Command::Review {
                below: Some(70),
                limit: 5,
            }
        );
        assert_eq!(
            parse("/trail ses_1").unwrap().unwrap(),
            Command::Trail(Some("ses_1".to_string()))
        );
        assert_eq!(
            parse("/pick favorite food --limit 3").unwrap().unwrap(),
            Command::Pick {
                query: Some("favorite food".to_string()),
                limit: 3,
            }
        );
        assert!(parse("/review --below 101").is_err());
    }

    #[test]
    fn format_mistakes_shows_score_and_topic() {
        let turn = TurnRecord {
            id: "turn_1".to_string(),
            session_id: "ses_1".to_string(),
            ordinal: 2,
            prompt: String::new(),
            state: PracticeState::NeedsCorrection,
            attempts: 1,
            created_at: 10,
        };
        let score = ScoreRecord {
            id: "s1".to_string(),
            turn_id: "turn_1".to_string(),
            attempt: 1,
            total: 61,
            verdict: Verdict::NeedsCorrection,
            dimensions: vec![],
            model_id: "test".to_string(),
            created_at: 20,
            upgrade: None,
            alternatives: vec![],
        };
        let rows = format_mistakes(&[MistakeItem {
            turn,
            score: Some(score),
            topic: "Demo".to_string(),
        }]);
        assert_eq!(rows, vec!["Demo · 第 2 轮 · 61 分 · 需修改 · ses_1"]);
    }

    #[test]
    fn format_trail_lists_attempt_scores() {
        let session = session("ses_1", "Demo", false, 0);
        let turn = TurnRecord {
            id: "turn_1".to_string(),
            session_id: "ses_1".to_string(),
            ordinal: 1,
            prompt: String::new(),
            state: PracticeState::NeedsCorrection,
            attempts: 2,
            created_at: 10,
        };
        let scores = vec![
            ScoreRecord {
                id: "s1".to_string(),
                turn_id: "turn_1".to_string(),
                attempt: 1,
                total: 70,
                verdict: Verdict::NeedsCorrection,
                dimensions: vec![],
                model_id: "test".to_string(),
                created_at: 20,
                upgrade: None,
                alternatives: vec![],
            },
            ScoreRecord {
                id: "s2".to_string(),
                turn_id: "turn_1".to_string(),
                attempt: 2,
                total: 88,
                verdict: Verdict::Confirmed,
                dimensions: vec![],
                model_id: "test".to_string(),
                created_at: 30,
                upgrade: None,
                alternatives: vec![],
            },
        ];
        let lines = format_trail(
            &session,
            &SessionHistory {
                turns: vec![turn],
                messages: vec![],
                scores,
            },
        );
        assert_eq!(lines[0], "会话「Demo」 · 1 轮 · 2 次打分");
        assert_eq!(lines[1], "第 1 轮 · 需修改 · 尝试 2");
        assert_eq!(lines[2], "  第 1 次 · 70 分 · 需修改");
        assert_eq!(lines[3], "  第 2 次 · 88 分 · 通过");
    }
}
