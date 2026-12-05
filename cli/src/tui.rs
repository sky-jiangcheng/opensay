//! opencode 风格全屏 TUI：对话区 / 输入区 / 状态栏，流式 token 实时渲染。
//!
//! 业务计算全部在 `CoachService`；本模块只负责输入采集与渲染，不含规则。

use opensay_app::CoachService;
use opensay_core::{Config, MachineSnapshot, PracticeState, ScoreReport, Thresholds, Verdict};
use opensay_model::ChatMessage;
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
    Terminal,
};
use std::io::{self, Stdout};
use std::sync::Arc;
use tokio::sync::mpsc;

use crate::command::{self, Command, Parsed};
use crate::configure;

type Term = Terminal<CrosstermBackend<Stdout>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Coach,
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

enum UiEvent {
    /// 一段得分/系统文本（追加为新消息）。
    Message(Role, String),
    /// 流式 token：追加到当前老师消息。
    Token(String),
    /// 状态字段更新（state/attempts/hint/busy）。
    Status {
        state: Option<String>,
        attempts: Option<String>,
        hint: Option<String>,
        busy: Option<bool>,
    },
    Done,
}

fn verdict_text(v: Verdict) -> &'static str {
    match v {
        Verdict::NeedsCorrection => "需修改",
        Verdict::Confirmed => "通过",
        Verdict::AutoPassed => "自动放行",
    }
}

fn report_text(report: &ScoreReport, thresholds: &Thresholds) -> String {
    let mut out = String::from("打分结果：\n");
    for d in &report.dimensions {
        out.push_str(&format!(
            "  {:<12} {:>3}  (权重 {:.2})\n",
            d.name, d.score, d.weight
        ));
        if let Some(c) = &d.comment {
            out.push_str(&format!("              {c}\n"));
        }
    }
    out.push_str(&format!(
        "  总分 {} · {}",
        report.total,
        verdict_text(report.verdict(thresholds))
    ));
    for c in &report.comments {
        out.push_str(&format!("\n  · {c}"));
    }
    out
}

/// 一整轮的业务链，在异步 task 中运行，只通过 channel 与 UI 通信。
///
/// `submit_first = false` 用于「打分失败后重试」：回答已提交过，只重跑打分，
/// 否则状态机会因重复提交而拒绝。
async fn run_turn(
    service: &CoachService,
    config: &Config,
    topic: &str,
    answer: String,
    submit_first: bool,
    tx: mpsc::UnboundedSender<UiEvent>,
) {
    let send = |e: UiEvent| {
        let _ = tx.send(e);
    };

    send(UiEvent::Status {
        hint: Some("评分中…".to_string()),
        busy: Some(true),
        state: None,
        attempts: None,
    });

    if submit_first {
        if let Err(e) = service.submit().await {
            send(UiEvent::Message(Role::System, format!("提交失败：{e}")));
            send(UiEvent::Status {
                hint: Some("输入回答".to_string()),
                busy: Some(false),
                state: None,
                attempts: None,
            });
            send(UiEvent::Done);
            return;
        }
    }

    match service
        .score_answer(config, topic.to_string(), answer.clone())
        .await
    {
        Ok(snapshot) => {
            if let Some(report) = snapshot.last_report {
                send(UiEvent::Message(
                    Role::Coach,
                    report_text(&report, &config.correction.thresholds),
                ));
            }
            send(UiEvent::Status {
                state: Some(format!("{:?}", snapshot.state).to_lowercase()),
                attempts: Some(format!("{}/{}", snapshot.attempts, snapshot.max_attempts)),
                hint: None,
                busy: None,
            });

            if snapshot.state == PracticeState::TurnComplete {
                send(UiEvent::Status {
                    hint: Some("老师反馈中…".to_string()),
                    state: None,
                    attempts: None,
                    busy: None,
                });
                let history = vec![ChatMessage::user(format!(
                    "话题：{topic}\n我的回答：{answer}"
                ))];
                if let Err(e) = service
                    .chat_stream(config, history, |delta| {
                        send(UiEvent::Token(delta.to_string()));
                    })
                    .await
                {
                    send(UiEvent::Message(Role::System, format!("对话失败：{e}")));
                }
                if let Err(e) = service.next_turn().await {
                    send(UiEvent::Message(
                        Role::System,
                        format!("进入下一轮失败：{e}"),
                    ));
                }
            }
        }
        Err(e) => {
            send(UiEvent::Message(
                Role::System,
                format!("打分失败：{e}\n可输入 /retry 重试，或 /reset 放弃本轮"),
            ));
        }
    }

    if let Ok(s) = service.snapshot().await {
        send(UiEvent::Status {
            state: Some(format!("{:?}", s.state).to_lowercase()),
            attempts: Some(format!("{}/{}", s.attempts, s.max_attempts)),
            hint: None,
            busy: None,
        });
    }
    send(UiEvent::Status {
        hint: Some("输入回答".to_string()),
        busy: Some(false),
        state: None,
        attempts: None,
    });
    send(UiEvent::Done);
}

struct Status {
    provider: String,
    model: String,
    state: String,
    attempts: String,
    hint: String,
}

pub struct Tui {
    config: Arc<Config>,
    config_file: std::path::PathBuf,
    service: Arc<CoachService>,
    topic: String,
    messages: Vec<Message>,
    input: String,
    status: Status,
    scroll: usize,
    busy: bool,
    /// 最近一次提交的回答，用于打分失败后的 /retry。
    last_answer: Option<String>,
}

impl Tui {
    pub fn new(
        config: Arc<Config>,
        service: Arc<CoachService>,
        topic: String,
        config_file: std::path::PathBuf,
    ) -> Self {
        let provider = config
            .model
            .provider
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "custom".to_string());
        let model = config.model.model_id.clone();
        Tui {
            config,
            config_file,
            service,
            topic,
            messages: vec![Message::new(
                Role::System,
                "会话已开始。输入回答提交打分，/help 查看命令，Esc 退出。",
            )],
            input: String::new(),
            status: Status {
                provider,
                model,
                state: "idle".to_string(),
                attempts: "0/0".to_string(),
                hint: "输入回答".to_string(),
            },
            scroll: 0,
            busy: false,
            last_answer: None,
        }
    }

    fn push(&mut self, role: Role, text: impl Into<String>) {
        self.messages.push(Message::new(role, text));
    }

    fn apply_snapshot_status(&mut self, snapshot: &MachineSnapshot) {
        self.status.state = snapshot.state.as_str().to_string();
        self.status.attempts = format!("{}/{}", snapshot.attempts, snapshot.max_attempts);
    }

    async fn sync_status(&mut self) {
        if let Ok(snapshot) = self.service.snapshot().await {
            self.apply_snapshot_status(&snapshot);
        }
    }

    fn spawn_turn(&self, answer: String, submit_first: bool, tx: &mpsc::UnboundedSender<UiEvent>) {
        let tx = tx.clone();
        let service = Arc::clone(&self.service);
        let config = Arc::clone(&self.config);
        let topic = self.topic.clone();
        tokio::spawn(async move {
            run_turn(&service, &config, &topic, answer, submit_first, tx).await;
        });
    }

    /// 处理斜杠命令；返回 `true` 表示退出 TUI。
    async fn handle_command(
        &mut self,
        cmd: Command,
        terminal: &mut Term,
        tx: &mpsc::UnboundedSender<UiEvent>,
    ) -> io::Result<bool> {
        match cmd {
            Command::Help => self.push(Role::System, command::COMMAND_HELP),
            Command::Quit => return Ok(true),
            Command::Topic(new_topic) => {
                match self
                    .service
                    .start_session(&self.config, new_topic.clone())
                    .await
                {
                    Ok(s) => {
                        self.topic = new_topic;
                        self.last_answer = None;
                        self.push(
                            Role::System,
                            format!("会话 {} 已开始 · 话题「{}」", s.id, s.topic),
                        );
                        self.sync_status().await;
                    }
                    Err(e) => self.push(Role::System, format!("开始会话失败：{e}")),
                }
            }
            Command::Sessions(limit) => match self.service.list_sessions(limit).await {
                Ok(list) => self.push(Role::System, command::session_lines(&list).join("\n")),
                Err(e) => self.push(Role::System, format!("查询失败：{e}")),
            },
            Command::Restore(id) => match self.service.restore(id.clone()).await {
                Ok(snapshot) => {
                    if let Ok(list) = self.service.list_sessions(1000).await {
                        if let Some(s) = list.into_iter().find(|s| s.id == id) {
                            self.topic = s.topic;
                        }
                    }
                    self.last_answer = None;
                    self.push(
                        Role::System,
                        format!(
                            "已恢复会话 {} · 状态 {} · 话题「{}」",
                            id,
                            snapshot.state.as_str(),
                            self.topic
                        ),
                    );
                    self.apply_snapshot_status(&snapshot);
                }
                Err(e) => self.push(Role::System, format!("恢复失败：{e}")),
            },
            Command::LowScore { below, limit } => {
                let below = below.unwrap_or(self.config.correction.thresholds.confirm_score);
                match self.service.low_score_turns(below, limit).await {
                    Ok(list) => {
                        let mut text = format!("错题本（低于 {} 分）\n", below);
                        text.push_str(&command::low_turn_lines(&list).join("\n"));
                        self.push(Role::System, text);
                    }
                    Err(e) => self.push(Role::System, format!("查询失败：{e}")),
                }
            }
            Command::Reset => match self.service.reset().await {
                Ok(snapshot) => {
                    self.last_answer = None;
                    self.push(
                        Role::System,
                        format!("已重置 · 状态 {}", snapshot.state.as_str()),
                    );
                    self.apply_snapshot_status(&snapshot);
                }
                Err(e) => self.push(Role::System, format!("重置失败：{e}")),
            },
            Command::Retry => {
                let Some(answer) = self.last_answer.clone() else {
                    self.push(Role::System, "没有可重试的打分");
                    return Ok(false);
                };
                match self.service.snapshot().await {
                    Ok(snapshot) if snapshot.state == PracticeState::AwaitingScore => {
                        self.spawn_turn(answer, false, tx);
                    }
                    Ok(_) => self.push(Role::System, "当前状态无需重试"),
                    Err(e) => self.push(Role::System, format!("读取状态失败：{e}")),
                }
            }
            Command::Status => match self.service.snapshot().await {
                Ok(snapshot) => {
                    let text = command::status_lines(&snapshot, &self.config.correction.thresholds)
                        .join("\n");
                    self.push(Role::System, text);
                }
                Err(e) => self.push(Role::System, format!("读取状态失败：{e}")),
            },
            Command::Config => self.push(
                Role::System,
                configure::summary(&self.config, &self.config_file),
            ),
            Command::Configure => self.configure_interactive(terminal).await?,
        }
        Ok(false)
    }

    /// 配置向导需要独占终端：暂时退出全屏界面，向导结束后恢复。
    async fn configure_interactive(&mut self, terminal: &mut Term) -> io::Result<()> {
        use crossterm::{
            execute,
            terminal::{
                disable_raw_mode, enable_raw_mode, Clear, ClearType, EnterAlternateScreen,
                LeaveAlternateScreen,
            },
        };

        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen)?;

        let base = (*self.config).clone();
        let path = self.config_file.clone();
        let result = tokio::task::spawn_blocking(move || configure::run(&base, &path)).await;

        enable_raw_mode()?;
        execute!(
            terminal.backend_mut(),
            EnterAlternateScreen,
            Clear(ClearType::All)
        )?;
        terminal.clear()?;

        match result {
            Ok(Some(cfg)) => {
                let thresholds = cfg.correction.thresholds;
                if let Err(e) = self.service.set_thresholds(thresholds).await {
                    self.push(Role::System, format!("更新阈值失败：{e}"));
                } else {
                    self.config = Arc::new(cfg);
                    self.status.provider = self
                        .config
                        .model
                        .provider
                        .map(|p| p.as_str().to_string())
                        .unwrap_or_else(|| "custom".to_string());
                    self.status.model = self.config.model.model_id.clone();
                    self.push(Role::System, "配置已更新，立即生效");
                }
            }
            Ok(None) => self.push(Role::System, "配置已取消"),
            Err(e) => self.push(Role::System, format!("配置向导异常：{e}")),
        }
        Ok(())
    }

    fn apply(&mut self, event: UiEvent) {
        match event {
            UiEvent::Message(role, text) => self.push(role, text),
            UiEvent::Token(delta) => {
                if self.messages.last().map(|m| m.role) != Some(Role::Coach) {
                    self.push(Role::Coach, "");
                }
                if let Some(last) = self.messages.last_mut() {
                    last.text.push_str(&delta);
                }
            }
            UiEvent::Status {
                state,
                attempts,
                hint,
                busy,
            } => {
                if let Some(v) = state {
                    self.status.state = v;
                }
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
            UiEvent::Done => {}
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
        terminal.draw(|f| f.render_widget(title, chunks[0]))?;

        let lines: Vec<Line> = self
            .messages
            .iter()
            .flat_map(|m| {
                let (prefix, color) = match m.role {
                    Role::User => ("你  ", Color::Green),
                    Role::Coach => ("老师", Color::Yellow),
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
        let scroll = self.scroll.min(max_scroll);
        let body = Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((scroll as u16, 0))
            .block(Block::default().borders(Borders::ALL).title(" 对话 "));
        terminal.draw(|f| f.render_widget(body, chunks[1]))?;

        let input_widget = Paragraph::new(format!("> {}", self.input))
            .style(Style::default().fg(Color::White))
            .block(Block::default().borders(Borders::ALL).title(if self.busy {
                " 输入（处理中） "
            } else {
                " 输入 "
            }));
        terminal.draw(|f| f.render_widget(input_widget, chunks[2]))?;

        let status = Paragraph::new(format!(
            " {}  |  {}  |  ↑↓ 滚动 · Enter 提交 · /help 命令 · Esc 退出",
            self.status.hint, self.status.state
        ))
        .style(Style::default().fg(Color::DarkGray))
        .block(Block::default().borders(Borders::TOP));
        terminal.draw(|f| f.render_widget(status, chunks[3]))?;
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

        if let Ok(snapshot) = self.service.snapshot().await {
            self.apply_snapshot_status(&snapshot);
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
                            match key.code {
                                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                                KeyCode::Esc => break,
                                KeyCode::Up => { self.scroll = self.scroll.saturating_sub(1); }
                                KeyCode::Down => { self.scroll += 1; }
                                KeyCode::PageUp => { self.scroll = self.scroll.saturating_sub(10); }
                                KeyCode::PageDown => { self.scroll += 10; }
                                KeyCode::Backspace => { self.input.pop(); }
                                KeyCode::Char(ch) => self.input.push(ch),
                                KeyCode::Enter => {
                                    if self.busy || self.input.trim().is_empty() {
                                        continue;
                                    }
                                    let text = std::mem::take(&mut self.input);
                                    if let Some(parsed) = command::parse(&text) {
                                        match parsed {
                                            Parsed::Error(msg) => {
                                                self.push(Role::System, msg);
                                                self.draw(terminal)?;
                                            }
                                            Parsed::Command(cmd) => {
                                                if self.handle_command(cmd, terminal, tx).await? {
                                                    break;
                                                }
                                                self.draw(terminal)?;
                                            }
                                        }
                                        continue;
                                    }
                                    self.push(Role::User, text.clone());
                                    self.last_answer = Some(text.clone());
                                    self.spawn_turn(text, true, tx);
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
