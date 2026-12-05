//! 内联对话 REPL：scrollback 记录、底部输入区、命令面板、流式反馈与中断对账。

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use opensay_app::CoachService;
use opensay_core::{Config, MachineSnapshot, PracticeState, ScoreReport};
use opensay_model::ChatMessage;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use crate::command::{self, CommandAction, CommandState, Parsed};
use crate::editor::{self, EditEvent, LineEditor};
use crate::init;
use crate::palette::{self, Palette};
use crate::picker::{self, Item};
use crate::terminal::{self, LiveRegion, Theme, Tone, UiLine};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Submitting,
    Scoring,
    Streaming,
    Finishing,
}

enum TurnEventKind {
    Phase(Phase),
    Report(ScoreReport),
    Tokens(String),
    Block(Tone, String),
    Done,
    Failed(String),
}

struct TurnEvent {
    id: u64,
    kind: TurnEventKind,
}

struct ActiveTurn {
    id: u64,
    join: tokio::task::JoinHandle<()>,
    started: Instant,
    phase: Phase,
    pending: String,
    stream_started: bool,
    last_flush: Instant,
    last_spin: Instant,
}

pub struct Repl {
    config: Config,
    config_file: PathBuf,
    service: Arc<CoachService>,
    tx: mpsc::UnboundedSender<TurnEvent>,
    rx: Option<mpsc::UnboundedReceiver<TurnEvent>>,
    state: CommandState,
    editor: LineEditor,
    palette: Palette,
    live: LiveRegion,
    active: Option<ActiveTurn>,
    next_id: u64,
    snapshot: Option<MachineSnapshot>,
    hint: Option<String>,
    last_ctrl_c: Option<Instant>,
    history_path: PathBuf,
}

impl Repl {
    pub fn new(
        config: Config,
        service: Arc<CoachService>,
        topic: Option<String>,
        config_file: PathBuf,
    ) -> Self {
        let history_path = editor::history_path(&config_file);
        let history = editor::load_history(&history_path);
        let (tx, rx) = mpsc::unbounded_channel();
        Repl {
            state: CommandState {
                topic: topic.unwrap_or_default(),
                last_answer: None,
                thresholds: config.correction.thresholds,
            },
            config,
            config_file,
            service,
            tx,
            rx: Some(rx),
            editor: LineEditor::new(false).with_history(history),
            palette: Palette::new(),
            live: LiveRegion::new(),
            active: None,
            next_id: 1,
            snapshot: None,
            hint: None,
            last_ctrl_c: None,
            history_path,
        }
    }

    pub async fn run(mut self) -> io::Result<()> {
        self.sync_snapshot().await;

        if self.state.topic.trim().is_empty() {
            let Some(topic) = init::prompt_line(
                &mut self.live,
                "话题> ",
                "",
                false,
                "Enter 开始 · Esc 退出",
            ) else {
                self.live.clear()?;
                return Ok(());
            };
            if topic.trim().is_empty() {
                self.live.clear()?;
                return Ok(());
            }
            self.state.topic = topic.trim().to_string();
        }

        match self
            .service
            .start_session(&self.config, self.state.topic.clone())
            .await
        {
            Ok(session) => {
                self.note(format!(
                    "会话 {} 已开始 · 话题「{}」",
                    session.id, session.topic
                ))?;
            }
            Err(e) => {
                self.note_error(format!("开始会话失败: {e}"))?;
                self.live.clear()?;
                return Ok(());
            }
        }
        self.sync_snapshot().await;
        self.draw_idle()?;

        let mut rx = self.rx.take().expect("事件通道只取一次");
        loop {
            tokio::select! {
                polled = tokio::task::spawn_blocking(poll_event) => {
                    let event = match polled {
                        Ok(result) => result?,
                        Err(_) => None,
                    };
                    if let Some(event) = event {
                        if self.handle_event(event).await? {
                            break;
                        }
                    }
                }
                Some(turn_event) = rx.recv() => {
                    self.handle_turn_event(turn_event).await;
                }
                _ = tokio::time::sleep(Duration::from_millis(80)) => {
                    self.tick();
                }
            }
        }

        self.live.clear()?;
        let _ = terminal::stream_line("再见", Tone::Dim);
        Ok(())
    }

    async fn handle_event(&mut self, event: Event) -> io::Result<bool> {
        match event {
            Event::Resize(_, _) => {
                terminal::clear_screen()?;
                self.live.invalidate();
                self.redraw()?;
            }
            Event::Paste(text) => {
                if self.active.is_none() {
                    self.editor.insert_str(&text);
                    self.palette.reset();
                    self.draw_idle()?;
                }
            }
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                return self.handle_key(key).await;
            }
            _ => {}
        }
        Ok(false)
    }

    async fn handle_key(&mut self, key: crossterm::event::KeyEvent) -> io::Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        if self.active.is_some() {
            if key.code == KeyCode::Esc || (key.code == KeyCode::Char('c') && ctrl) {
                self.interrupt().await?;
            }
            return Ok(false);
        }

        if key.code == KeyCode::Char('c') && ctrl {
            if !self.editor.is_empty() {
                self.editor.clear();
                self.palette.reset();
                self.last_ctrl_c = None;
                self.draw_idle()?;
            } else if self
                .last_ctrl_c
                .map(|t| t.elapsed() < Duration::from_secs(2))
                .unwrap_or(false)
            {
                return Ok(true);
            } else {
                self.last_ctrl_c = Some(Instant::now());
                self.note("再按一次 Ctrl+C 退出")?;
                self.draw_idle()?;
            }
            return Ok(false);
        }
        self.last_ctrl_c = None;

        if key.code == KeyCode::Char('d') && ctrl {
            if self.editor.is_empty() {
                return Ok(true);
            }
            return Ok(false);
        }
        if key.code == KeyCode::Char('l') && ctrl {
            terminal::clear_screen()?;
            self.live.invalidate();
            self.draw_idle()?;
            return Ok(false);
        }

        let candidates = palette::candidates(&self.editor.text());
        let palette_open = !candidates.is_empty();

        match key.code {
            KeyCode::Esc => {
                self.editor.clear();
                self.palette.reset();
                self.draw_idle()?;
            }
            KeyCode::Up => {
                if palette_open {
                    self.palette.clamp(candidates.len());
                    self.palette.up(candidates.len());
                } else if self.editor.has_newline() {
                    self.editor.move_up();
                } else {
                    self.editor.history_prev();
                }
                self.draw_idle()?;
                return Ok(false);
            }
            KeyCode::Down => {
                if palette_open {
                    self.palette.clamp(candidates.len());
                    self.palette.down(candidates.len());
                } else if self.editor.has_newline() {
                    self.editor.move_down();
                } else {
                    self.editor.history_next();
                }
                self.draw_idle()?;
                return Ok(false);
            }
            KeyCode::Tab if palette_open => {
                self.palette.clamp(candidates.len());
                if let Some(spec) = self.palette.selected(&candidates) {
                    let (completed, _) = palette::completion(spec);
                    self.editor.set_text(&completed);
                }
                self.draw_idle()?;
                return Ok(false);
            }
            KeyCode::Enter if !key.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) => {
                if palette_open {
                    self.palette.clamp(candidates.len());
                    if let Some(spec) = self.palette.selected(&candidates) {
                        let (completed, execute) = palette::completion(spec);
                        if execute {
                            self.editor.clear();
                            self.palette.reset();
                            return self.dispatch(spec.name).await;
                        }
                        self.editor.set_text(&completed);
                        self.draw_idle()?;
                        return Ok(false);
                    }
                }
                let text = self.editor.text();
                if text.trim().is_empty() {
                    return Ok(false);
                }
                self.editor.clear();
                self.palette.reset();
                return self.dispatch(text.trim()).await;
            }
            _ => match self.editor.handle_key(key.code, key.modifiers) {
                EditEvent::Submit => {}
                EditEvent::Cancel => {
                    self.editor.clear();
                    self.palette.reset();
                }
                EditEvent::None => {}
            },
        }

        self.palette.reset();
        self.draw_idle()?;
        Ok(false)
    }

    async fn dispatch(&mut self, text: &str) -> io::Result<bool> {
        if text.starts_with('/') {
            self.print_out(vec![(Tone::Dim, format!("> {text}"))])?;
        }
        match command::parse(text) {
            None => {
                self.sync_snapshot().await;
                match self.snapshot.as_ref().map(|s| s.state) {
                    Some(PracticeState::AwaitingScore) => {
                        if let Err(e) = self.service.reset().await {
                            self.note_error(format!("重置失败: {e}"))?;
                            return Ok(false);
                        }
                        self.state.last_answer = None;
                        self.hint = None;
                        self.note("已放弃未完成的打分，重新开始本轮")?;
                    }
                    Some(PracticeState::TurnComplete) => {
                        if let Err(e) = self.service.next_turn().await {
                            self.note_error(format!("进入下一轮失败: {e}"))?;
                            return Ok(false);
                        }
                    }
                    _ => {}
                }
                self.start_turn(text.to_string(), true, true);
                Ok(false)
            }
            Some(Parsed::Error(msg)) => {
                self.note_error(msg)?;
                self.draw_idle()?;
                Ok(false)
            }
            Some(Parsed::Command(cmd)) => {
                self.sync_snapshot().await;
                let snapshot = self
                    .snapshot
                    .clone()
                    .unwrap_or_else(empty_snapshot);
                let (action, out) = command::execute(
                    cmd,
                    &mut self.state,
                    &self.service,
                    &self.config,
                    &self.config_file,
                    &snapshot,
                )
                .await;
                self.print_out(out)?;
                match action {
                    CommandAction::Quit => return Ok(true),
                    CommandAction::Configure => {
                        self.run_configure().await?;
                        return Ok(false);
                    }
                    CommandAction::PickSession => {
                        self.pick_session().await?;
                        return Ok(false);
                    }
                    CommandAction::PickTheme => {
                        self.pick_theme()?;
                        return Ok(false);
                    }
                    CommandAction::NewTurn {
                        answer,
                        submit_first,
                    } => {
                        self.start_turn(answer, submit_first, false);
                        return Ok(false);
                    }
                    CommandAction::None => {}
                }
                self.sync_snapshot().await;
                self.draw_idle()?;
                Ok(false)
            }
        }
    }

    async fn pick_session(&mut self) -> io::Result<()> {
        self.live.clear()?;
        let sessions = match self.service.list_sessions(50).await {
            Ok(list) => list,
            Err(e) => {
                self.note_error(format!("查询失败: {e}"))?;
                self.draw_idle()?;
                return Ok(());
            }
        };
        if sessions.is_empty() {
            self.note("暂无会话")?;
            self.draw_idle()?;
            return Ok(());
        }
        let items: Vec<Item> = sessions
            .iter()
            .map(|s| {
                Item::new(s.topic.clone())
                    .with_detail(format!("{}  ·  {}", s.id, s.started_at))
            })
            .collect();
        let Some(index) = picker::select(
            &mut self.live,
            "选择要恢复的会话（↑↓ 选择 · Enter 恢复 · Esc 取消）",
            &items,
        )?
        else {
            self.note("已取消")?;
            self.draw_idle()?;
            return Ok(());
        };
        let id = sessions[index].id.clone();
        let topic = sessions[index].topic.clone();
        match self.service.restore(id.clone()).await {
            Ok(restored) => {
                self.state.topic = topic.clone();
                self.state.last_answer = None;
                self.hint = None;
                self.note(format!(
                    "已恢复会话 {} · 状态 {} · 话题「{}」",
                    id,
                    restored.state.as_str(),
                    topic
                ))?;
            }
            Err(e) => self.note_error(format!("恢复失败: {e}"))?,
        }
        self.sync_snapshot().await;
        self.draw_idle()
    }

    fn pick_theme(&mut self) -> io::Result<()> {
        const THEMES: [Theme; 3] = [Theme::Dark, Theme::Light, Theme::Plain];
        self.live.clear()?;
        let current = terminal::theme();
        let items: Vec<Item> = THEMES
            .iter()
            .map(|theme| {
                let label = if *theme == current {
                    format!("{}（当前）", theme.as_str())
                } else {
                    theme.as_str().to_string()
                };
                let detail = match theme {
                    Theme::Dark => "深色终端 · 青色强调",
                    Theme::Light => "浅色终端 · 蓝色强调",
                    Theme::Plain => "无色输出 · 兼容 NO_COLOR / 录屏",
                };
                Item::new(label).with_detail(detail)
            })
            .collect();
        if let Some(index) = picker::select(
            &mut self.live,
            "选择配色（↑↓ 选择 · Enter 确认 · Esc 取消）",
            &items,
        )? {
            let theme = THEMES[index];
            terminal::set_theme(theme);
            if let Err(e) = terminal::save_theme(&self.config_file, theme) {
                self.note_error(format!("主题保存失败: {e}"))?;
            } else {
                self.note(format!("主题已切换为 {}", theme.as_str()))?;
            }
        }
        self.draw_idle()
    }

    async fn run_configure(&mut self) -> io::Result<()> {
        self.live.clear()?;
        let base = self.config.clone();
        if let Some(config) = init::run_at(&base, &self.config_file, &mut self.live) {
            let thresholds = config.correction.thresholds;
            if let Err(e) = self.service.set_thresholds(thresholds).await {
                self.note_error(format!("更新阈值失败: {e}"))?;
            } else {
                self.config = config;
                self.state.thresholds = thresholds;
                self.note("配置已更新，立即生效")?;
            }
        } else {
            self.note("配置已取消")?;
        }
        self.sync_snapshot().await;
        self.draw_idle()
    }

    fn start_turn(&mut self, answer: String, submit_first: bool, record_history: bool) {
        if record_history {
            let shown = answer.replace('\n', "\n  ");
            let _ = self.print_out(vec![(Tone::Plain, format!("> {shown}"))]);
            self.editor.push_history(&answer);
            editor::append_history(&self.history_path, &answer);
        }
        self.state.last_answer = Some(answer.clone());
        self.hint = None;

        let id = self.next_id;
        self.next_id += 1;
        let service = Arc::clone(&self.service);
        let config = self.config.clone();
        let topic = self.state.topic.clone();
        let tx = self.tx.clone();
        let join = tokio::spawn(async move {
            run_turn(service, config, topic, answer, submit_first, id, tx).await;
        });

        let now = Instant::now();
        self.active = Some(ActiveTurn {
            id,
            join,
            started: now,
            phase: Phase::Submitting,
            pending: String::new(),
            stream_started: false,
            last_flush: now,
            last_spin: now - Duration::from_millis(200),
        });
        let _ = self.draw_busy();
    }

    async fn handle_turn_event(&mut self, event: TurnEvent) {
        if self.active.as_ref().map(|a| a.id) != Some(event.id) {
            return;
        }
        match event.kind {
            TurnEventKind::Phase(phase) => {
                if let Some(active) = self.active.as_mut() {
                    active.phase = phase;
                }
                self.redraw_quiet();
            }
            TurnEventKind::Report(report) => {
                let lines = command::report_lines(&report, &self.state.thresholds);
                let _ = self.print_out(lines);
            }
            TurnEventKind::Tokens(text) => {
                let started = self
                    .active
                    .as_ref()
                    .map(|a| a.stream_started)
                    .unwrap_or(false);
                if !started {
                    let _ = self.live.clear();
                    let _ = terminal::stream_line("✻ 老师反馈", Tone::Accent);
                    if let Some(active) = self.active.as_mut() {
                        active.stream_started = true;
                    }
                }
                if let Some(active) = self.active.as_mut() {
                    active.pending.push_str(&text);
                }
                let due = self
                    .active
                    .as_ref()
                    .map(|a| {
                        a.pending.len() >= 512
                            || a.pending.contains('\n')
                            || a.last_flush.elapsed() >= Duration::from_millis(50)
                    })
                    .unwrap_or(false);
                if due {
                    self.flush_stream(false);
                }
            }
            TurnEventKind::Block(tone, text) => {
                self.flush_stream(true);
                let _ = self.print_out(vec![(tone, text)]);
            }
            TurnEventKind::Done => {
                self.flush_stream(true);
                self.active = None;
                self.state.last_answer = None;
                self.sync_snapshot().await;
                self.redraw_quiet();
            }
            TurnEventKind::Failed(message) => {
                self.flush_stream(true);
                let _ = self.print_out(vec![(Tone::Error, message)]);
                self.active = None;
                self.hint = Some("/retry 重试或 /reset 放弃本轮".to_string());
                self.sync_snapshot().await;
                self.redraw_quiet();
            }
        }
    }

    fn flush_stream(&mut self, finish: bool) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if !active.stream_started {
            return;
        }
        if !active.pending.is_empty() {
            let _ = terminal::stream_write(&active.pending);
            active.pending.clear();
            active.last_flush = Instant::now();
        }
        if finish {
            let _ = terminal::stream_write("\r\n");
            active.stream_started = false;
        }
    }

    fn tick(&mut self) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.stream_started {
            let due = active.last_flush.elapsed() >= Duration::from_millis(50);
            if due {
                self.flush_stream(false);
            }
        } else if active.last_spin.elapsed() >= Duration::from_millis(100) {
            let _ = self.draw_busy();
        }
    }

    async fn interrupt(&mut self) -> io::Result<()> {
        let was_streaming = self
            .active
            .as_ref()
            .map(|a| a.stream_started)
            .unwrap_or(false);
        if was_streaming {
            self.flush_stream(true);
        }
        if let Some(turn) = self.active.take() {
            turn.join.abort();
            let _ = turn.join.await;
        }
        self.live.clear()?;
        self.note("已中断")?;
        self.sync_snapshot().await;

        match self.snapshot.as_ref().map(|s| s.state) {
            Some(PracticeState::AwaitingScore) => {
                self.hint = Some("/retry 重试或 /reset 放弃本轮".to_string());
            }
            Some(PracticeState::TurnComplete) => {
                if let Err(e) = self.service.next_turn().await {
                    self.note_error(format!("进入下一轮失败: {e}"))?;
                } else {
                    self.state.last_answer = None;
                    self.note("已中断反馈，进入下一轮")?;
                }
            }
            _ => {}
        }
        self.sync_snapshot().await;
        self.draw_idle()
    }

    fn draw_idle(&mut self) -> io::Result<()> {
        let width = terminal::width();
        let mut lines: Vec<UiLine> = Vec::new();

        let candidates = palette::candidates(&self.editor.text());
        self.palette.clamp(candidates.len());
        if !candidates.is_empty() {
            let offset = self.palette.index.saturating_sub(5);
            for (i, spec) in candidates.iter().enumerate().skip(offset).take(6) {
                let selected = i == self.palette.index;
                let usage = if spec.args.is_empty() {
                    spec.name.to_string()
                } else {
                    format!("{} {}", spec.name, spec.args)
                };
                let marker = if selected { "❯" } else { " " };
                let text = format!("{marker} {:<24} {}", usage, spec.desc);
                let tone = if selected { Tone::Accent } else { Tone::Dim };
                for part in terminal::wrap_plain(&text, width) {
                    lines.push(UiLine::new(part, tone));
                }
            }
        }

        let palette_rows = lines.len();
        let render = self.editor.render("> ", width);
        for line in render.lines {
            lines.push(UiLine::plain(line));
        }

        let status = self.status_text();
        lines.push(UiLine::dim(terminal::truncate_plain(&status, width)));

        let cursor = (palette_rows + render.cursor_row, render.cursor_col);
        self.live.draw(&lines, Some(cursor))?;
        Ok(())
    }

    fn draw_busy(&mut self) -> io::Result<()> {
        let Some(active) = self.active.as_mut() else {
            return self.draw_idle();
        };
        if active.stream_started {
            return Ok(());
        }
        let verb = match active.phase {
            Phase::Submitting => "提交中",
            Phase::Scoring => "正在评分",
            Phase::Streaming => "老师反馈中",
            Phase::Finishing => "整理中",
        };
        let elapsed = active.started.elapsed().as_secs_f32();
        let width = terminal::width();
        let text = terminal::truncate_plain(
            &format!("✻ {verb}… {elapsed:.1}s  (Esc 中断)"),
            width,
        );
        active.last_spin = Instant::now();
        self.live.draw(&[UiLine::new(text, Tone::Accent)], None)
    }

    fn redraw(&mut self) -> io::Result<()> {
        if self.active.is_some() {
            self.draw_busy()
        } else {
            self.draw_idle()
        }
    }

    fn redraw_quiet(&mut self) {
        let _ = self.redraw();
    }

    fn status_text(&self) -> String {
        let provider = self
            .config
            .model
            .provider
            .map(|p| p.as_str())
            .unwrap_or("custom");
        let model = &self.config.model.model_id;
        let state = self
            .snapshot
            .as_ref()
            .map(|s| s.state.as_str())
            .unwrap_or("idle");
        let attempts = self
            .snapshot
            .as_ref()
            .map(|s| format!("{}/{}", s.attempts, s.max_attempts))
            .unwrap_or_else(|| "0/0".to_string());
        let mut text = format!(
            "{provider}/{model} · {state} · 尝试 {attempts} · Enter 提交 · Ctrl+J 换行 · / 命令 · Ctrl+C 退出"
        );
        if let Some(hint) = &self.hint {
            text.push_str(" · ");
            text.push_str(hint);
        }
        text
    }

    async fn sync_snapshot(&mut self) {
        self.snapshot = self.service.snapshot().await.ok();
    }

    fn print_out(&mut self, out: Vec<(Tone, String)>) -> io::Result<()> {
        if out.is_empty() {
            return Ok(());
        }
        let lines: Vec<UiLine> = out
            .into_iter()
            .map(|(tone, text)| UiLine::new(text, tone))
            .collect();
        self.live.print_above(&lines)?;
        Ok(())
    }

    fn note(&mut self, text: impl Into<String>) -> io::Result<()> {
        self.print_out(vec![(Tone::Dim, text.into())])
    }

    fn note_error(&mut self, text: impl Into<String>) -> io::Result<()> {
        self.print_out(vec![(Tone::Error, text.into())])
    }
}

fn poll_event() -> io::Result<Option<Event>> {
    if event::poll(Duration::from_millis(60))? {
        Ok(Some(event::read()?))
    } else {
        Ok(None)
    }
}

fn empty_snapshot() -> MachineSnapshot {
    MachineSnapshot {
        state: PracticeState::Idle,
        attempts: 0,
        max_attempts: 0,
        attempts_remaining: 0,
        last_report: None,
        history: Vec::new(),
    }
}

async fn run_turn(
    service: Arc<CoachService>,
    config: Config,
    topic: String,
    answer: String,
    submit_first: bool,
    id: u64,
    tx: mpsc::UnboundedSender<TurnEvent>,
) {
    fn emit(tx: &mpsc::UnboundedSender<TurnEvent>, id: u64, kind: TurnEventKind) {
        let _ = tx.send(TurnEvent { id, kind });
    }

    emit(&tx, id, TurnEventKind::Phase(Phase::Submitting));
    if submit_first {
        if let Err(e) = service.submit().await {
            emit(&tx, id, TurnEventKind::Failed(format!("提交失败：{e}")));
            return;
        }
    }

    emit(&tx, id, TurnEventKind::Phase(Phase::Scoring));
    match service.score_answer(&config, topic.clone(), answer.clone()).await {
        Ok(snapshot) => {
            let complete = snapshot.state == PracticeState::TurnComplete;
            if let Some(report) = snapshot.last_report {
                emit(&tx, id, TurnEventKind::Report(report));
            }
            if complete {
                emit(&tx, id, TurnEventKind::Phase(Phase::Streaming));
                let history = vec![ChatMessage::user(format!(
                    "话题：{topic}\n我的回答：{answer}"
                ))];
                if let Err(e) = service
                    .chat_stream(&config, history, |delta| {
                        emit(&tx, id, TurnEventKind::Tokens(delta.to_string()));
                    })
                    .await
                {
                    emit(&tx, id, TurnEventKind::Block(Tone::Error, format!("对话失败：{e}")));
                }
                if let Err(e) = service.next_turn().await {
                    emit(
                        &tx,
                        id,
                        TurnEventKind::Block(Tone::Error, format!("进入下一轮失败：{e}")),
                    );
                }
            }
            emit(&tx, id, TurnEventKind::Phase(Phase::Finishing));
            emit(&tx, id, TurnEventKind::Done);
        }
        Err(e) => {
            emit(&tx, id, TurnEventKind::Failed(format!("打分失败：{e}")));
        }
    }
}
