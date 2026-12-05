//! opencode 风格全屏 TUI：对话区 / 输入区 / 状态栏，流式 token 实时渲染。
//!
//! 业务计算全部在 `CoachService`；本模块只负责输入采集与渲染，不含规则。

use opensay_app::CoachService;
use opensay_core::{Config, PracticeState, ScoreReport, Thresholds, Verdict};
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

use crate::commands;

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
    /// 会话命令执行完成。
    Command(commands::Outcome),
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
async fn run_turn(
    service: &CoachService,
    config: &Config,
    topic: &str,
    answer: String,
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

    match service.score_answer(config, topic.to_string(), answer.clone()).await {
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
                    send(UiEvent::Message(Role::System, format!("进入下一轮失败：{e}")));
                }
            }
        }
        Err(e) => {
            // 打分失败时撤销本次提交，否则状态机会停在 awaiting_score。
            let _ = service.cancel_submit().await;
            send(UiEvent::Message(Role::System, format!("打分失败：{e}")));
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
    service: Arc<CoachService>,
    topic: String,
    session_id: Option<String>,
    messages: Vec<Message>,
    input: String,
    status: Status,
    scroll: usize,
    busy: bool,
}

impl Tui {
    pub fn new(
        config: Arc<Config>,
        service: Arc<CoachService>,
        topic: String,
        session_id: Option<String>,
    ) -> Self {
        let provider = config
            .model
            .provider
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "custom".to_string());
        let model = config.model.model_id.clone();
        Tui {
            config,
            service,
            topic,
            session_id,
            messages: vec![Message::new(
                Role::System,
                "会话已开始。输入回答提交打分，/help 查看会话命令，Esc 退出。",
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
        }
    }

    fn push(&mut self, role: Role, text: impl Into<String>) {
        self.messages.push(Message::new(role, text));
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
            UiEvent::Command(outcome) => self.apply_command(outcome),
            UiEvent::Done => {}
        }
    }

    fn apply_command(&mut self, outcome: commands::Outcome) {
        self.busy = false;
        self.status.hint = "输入回答".to_string();
        let mut reset_status = false;

        if let Some(session) = &outcome.started {
            self.session_id = Some(session.id.clone());
            self.topic = session.topic.clone();
            self.messages.clear();
            reset_status = true;
        }
        if let Some(restored) = &outcome.restored {
            self.session_id = Some(restored.session.id.clone());
            self.topic = restored.session.topic.clone();
            self.messages.clear();
        }
        if let Some(id) = &outcome.deleted {
            if self.session_id.as_deref() == Some(id.as_str()) {
                self.session_id = None;
                self.topic.clear();
                self.messages.clear();
                reset_status = true;
            }
        }
        if let Some(session) = &outcome.renamed {
            if self.session_id.as_deref() == Some(session.id.as_str()) {
                self.topic = session.topic.clone();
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
                    commands::Speaker::System => Role::System,
                };
                self.push(role, line.text);
            }
        }

        if let Some(snapshot) = &outcome.snapshot {
            self.status.state = format!("{:?}", snapshot.state).to_lowercase();
            self.status.attempts = format!("{}/{}", snapshot.attempts, snapshot.max_attempts);
            self.status.hint = match snapshot.state {
                PracticeState::NeedsCorrection => "修改后重新提交",
                PracticeState::AwaitingScore => "等待打分",
                _ => "输入回答",
            }
            .to_string();
        } else if reset_status {
            self.status.state = "idle".to_string();
            self.status.attempts = "0/0".to_string();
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
            " {}  |  {}  |  ↑↓ 滚动 · Enter 提交 · Esc 退出",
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
            terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
        };

        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let mut terminal = Term::new(CrosstermBackend::new(stdout))?;
        terminal.clear()?;

        let (tx, mut rx) = mpsc::unbounded_channel::<UiEvent>();
        let result = self.event_loop(&mut terminal, &tx, &mut rx).await;

        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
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
            self.status.state = format!("{:?}", s.state).to_lowercase();
            self.status.attempts = format!("{}/{}", s.attempts, s.max_attempts);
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
                                                    let _ = tx.send(UiEvent::Command(outcome));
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
                                    let topic = self.topic.clone();
                                    tokio::spawn(async move {
                                        run_turn(&service, &config, &topic, answer, tx).await;
                                    });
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
