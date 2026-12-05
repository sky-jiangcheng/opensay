//! 内联终端渲染：raw mode 守卫、底部活区、折行与样式。
//!
//! 不使用 alternate screen：完成的消息直接写入 scrollback，底部只重绘
//! 输入行 / 状态行 / 命令面板，行为与 Claude Code 一致。

use crossterm::{
    cursor::{MoveTo, MoveToColumn, MoveUp, Show},
    event::{DisableBracketedPaste, EnableBracketedPaste},
    execute,
    style::ResetColor,
    terminal::{self as cterm, Clear, ClearType},
};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Once;
use unicode_width::UnicodeWidthChar;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Dim,
    Accent,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    Plain,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::Plain => "plain",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            "plain" | "none" | "no-color" => Some(Theme::Plain),
            _ => None,
        }
    }
}

static THEME: AtomicU8 = AtomicU8::new(0);

pub fn theme() -> Theme {
    match THEME.load(Ordering::Relaxed) {
        1 => Theme::Light,
        2 => Theme::Plain,
        _ => Theme::Dark,
    }
}

pub fn set_theme(theme: Theme) {
    THEME.store(
        match theme {
            Theme::Dark => 0,
            Theme::Light => 1,
            Theme::Plain => 2,
        },
        Ordering::Relaxed,
    );
}

pub fn theme_path(config_file: &Path) -> PathBuf {
    config_file.with_extension("theme")
}

/// 启动时初始化主题：`NO_COLOR` 优先降级为无色，其次读取配置文件旁的 theme 文件。
pub fn init_theme(config_file: &Path) {
    if std::env::var_os("NO_COLOR").is_some() {
        set_theme(Theme::Plain);
        return;
    }
    if let Ok(text) = fs::read_to_string(theme_path(config_file)) {
        if let Some(theme) = Theme::parse(&text) {
            set_theme(theme);
        }
    }
}

pub fn save_theme(config_file: &Path, theme: Theme) -> io::Result<()> {
    let path = theme_path(config_file);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, format!("{}\n", theme.as_str()))
}

#[derive(Debug, Clone)]
pub struct UiLine {
    pub text: String,
    pub tone: Tone,
}

impl UiLine {
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        UiLine {
            text: text.into(),
            tone,
        }
    }

    pub fn plain(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Plain)
    }

    pub fn dim(text: impl Into<String>) -> Self {
        Self::new(text, Tone::Dim)
    }
}

pub fn width() -> usize {
    match cterm::size() {
        Ok((w, _)) if w > 0 => w as usize,
        _ => 80,
    }
}

pub fn height() -> usize {
    match cterm::size() {
        Ok((_, h)) if h > 0 => h as usize,
        _ => 24,
    }
}

pub fn clear_screen() -> io::Result<()> {
    let mut out = io::stdout();
    execute!(out, Clear(ClearType::All), MoveTo(0, 0))?;
    out.flush()
}

pub fn wrap_plain(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = vec![String::new()];
    let mut col = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if col + w > width && col > 0 {
            lines.push(String::new());
            col = 0;
        }
        if let Some(last) = lines.last_mut() {
            last.push(ch);
        }
        col += w;
    }
    lines
}

pub fn truncate_plain(text: &str, width: usize) -> String {
    let width = width.max(1);
    let mut out = String::new();
    let mut col = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if col + w > width.saturating_sub(1) {
            out.push('…');
            return out;
        }
        out.push(ch);
        col += w;
    }
    out
}

fn write_tone(out: &mut impl Write, text: &str, tone: Tone) -> io::Result<()> {
    let color = color_code(tone);
    if let Some(color) = color {
        write!(out, "\x1b[38;5;{color}m")?;
    }
    write!(out, "{text}")?;
    if color.is_some() {
        write!(out, "\x1b[0m")?;
    }
    Ok(())
}

fn color_code(tone: Tone) -> Option<u8> {
    match (theme(), tone) {
        (Theme::Plain, _) | (_, Tone::Plain) => None,
        (Theme::Dark, Tone::Dim) => Some(240),
        (Theme::Dark, Tone::Accent) => Some(51),
        (Theme::Dark, Tone::Error) => Some(203),
        (Theme::Light, Tone::Dim) => Some(242),
        (Theme::Light, Tone::Accent) => Some(25),
        (Theme::Light, Tone::Error) => Some(160),
    }
}

pub struct TerminalGuard;

impl TerminalGuard {
    pub fn enter() -> io::Result<Self> {
        install_panic_hook();
        cterm::enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(out, EnableBracketedPaste, Show)?;
        out.flush()?;
        Ok(TerminalGuard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut out = io::stdout();
        let _ = execute!(out, DisableBracketedPaste, ResetColor, Show);
        let _ = cterm::disable_raw_mode();
        let _ = out.flush();
    }
}

fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = cterm::disable_raw_mode();
            let _ = execute!(io::stdout(), DisableBracketedPaste, ResetColor, Show);
            previous(info);
        }));
    });
}

/// 底部活区。`clear` 依赖上一次绘制时光标所在的相对行，
/// 而不是简单地上移整个区域高度。
#[derive(Default)]
pub struct LiveRegion {
    prev_rows: usize,
    cursor_row: usize,
}

impl LiveRegion {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) -> io::Result<()> {
        if self.prev_rows == 0 {
            return Ok(());
        }
        let up = self.cursor_row.min(self.prev_rows.saturating_sub(1));
        let mut out = io::stdout().lock();
        if up > 0 {
            execute!(out, MoveUp(up as u16))?;
        }
        execute!(out, MoveToColumn(0), Clear(ClearType::FromCursorDown))?;
        out.flush()?;
        self.prev_rows = 0;
        self.cursor_row = 0;
        Ok(())
    }

    pub fn invalidate(&mut self) {
        self.prev_rows = 0;
        self.cursor_row = 0;
    }

    pub fn draw(&mut self, lines: &[UiLine], cursor: Option<(usize, usize)>) -> io::Result<()> {
        self.clear()?;
        if lines.is_empty() {
            return Ok(());
        }
        let max_rows = height().saturating_sub(1).max(1);
        let rows = lines.len().min(max_rows);

        let mut out = io::stdout().lock();
        for (i, line) in lines.iter().take(rows).enumerate() {
            write_tone(&mut out, &line.text, line.tone)?;
            if i + 1 < rows {
                write!(out, "\r\n")?;
            }
        }

        let (target_row, target_col) = match cursor {
            Some((r, c)) => (r.min(rows.saturating_sub(1)), c),
            None => (rows.saturating_sub(1), 0),
        };
        let up = rows.saturating_sub(1).saturating_sub(target_row);
        if up > 0 {
            execute!(out, MoveUp(up as u16))?;
        }
        execute!(out, MoveToColumn(target_col as u16))?;
        out.flush()?;

        self.prev_rows = rows;
        self.cursor_row = target_row;
        Ok(())
    }

    /// 把完成的消息写入 scrollback，然后清空活区等待下次重绘。
    pub fn print_above(&mut self, lines: &[UiLine]) -> io::Result<()> {
        self.clear()?;
        let mut out = io::stdout().lock();
        for line in lines {
            for (i, part) in line.text.split('\n').enumerate() {
                if i > 0 {
                    write!(out, "\r\n")?;
                }
                write_tone(&mut out, part, line.tone)?;
            }
            write!(out, "\r\n")?;
        }
        out.flush()
    }
}

pub fn stream_write(text: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())?;
    out.flush()
}

pub fn stream_line(text: &str, tone: Tone) -> io::Result<()> {
    let mut out = io::stdout().lock();
    write_tone(&mut out, text, tone)?;
    write!(out, "\r\n")?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_ascii_and_cjk() {
        assert_eq!(wrap_plain("abcdef", 3), vec!["abc", "def"]);
        assert_eq!(wrap_plain("你好世界", 4), vec!["你好", "世界"]);
    }

    #[test]
    fn parses_theme_names() {
        assert_eq!(Theme::parse("dark"), Some(Theme::Dark));
        assert_eq!(Theme::parse("LIGHT"), Some(Theme::Light));
        assert_eq!(Theme::parse("plain"), Some(Theme::Plain));
        assert_eq!(Theme::parse("other"), None);
    }

    #[test]
    fn truncates_with_ellipsis() {
        assert_eq!(truncate_plain("abcdef", 4), "abc…");
        assert_eq!(truncate_plain("ab", 4), "ab");
    }
}
