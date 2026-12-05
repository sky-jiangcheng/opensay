//! 输入编辑：多行缓冲、光标、编辑键、历史、掩码与折行渲染。
//!
//! 与终端无关：按键用 crossterm 的 KeyCode 表示，渲染只返回纯文本行和光标坐标，
//! 便于单元测试，也便于初始化向导与对话 REPL 复用。

use crossterm::event::{KeyCode, KeyModifiers};
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use unicode_width::UnicodeWidthChar;

const HISTORY_LIMIT: usize = 500;

#[derive(Debug, PartialEq, Eq)]
pub enum EditEvent {
    None,
    Submit,
    Cancel,
}

#[derive(Debug)]
pub struct InputRender {
    pub lines: Vec<String>,
    pub cursor_row: usize,
    pub cursor_col: usize,
}

#[derive(Debug)]
pub struct LineEditor {
    chars: Vec<char>,
    cursor: usize,
    history: Vec<String>,
    history_idx: Option<usize>,
    draft: String,
    mask: bool,
}

impl LineEditor {
    pub fn new(mask: bool) -> Self {
        LineEditor {
            chars: Vec::new(),
            cursor: 0,
            history: Vec::new(),
            history_idx: None,
            draft: String::new(),
            mask,
        }
    }

    pub fn with_history(mut self, history: Vec<String>) -> Self {
        self.history = history;
        self
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn set_text(&mut self, text: &str) {
        self.set_chars(text);
        self.history_idx = None;
    }

    fn set_chars(&mut self, text: &str) {
        self.chars = normalize(text).chars().collect();
        self.cursor = self.chars.len();
    }

    pub fn clear(&mut self) {
        self.chars.clear();
        self.cursor = 0;
        self.history_idx = None;
        self.draft.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn has_newline(&self) -> bool {
        self.chars.contains(&'\n')
    }

    pub fn insert_str(&mut self, text: &str) {
        for ch in normalize(text).chars() {
            self.insert_char(ch);
        }
    }

    fn insert_char(&mut self, ch: char) {
        self.chars.insert(self.cursor, ch);
        self.cursor += 1;
    }

    /// 在当前光标处换行（Ctrl+J / Alt+Enter / Shift+Enter）。
    pub fn insert_newline(&mut self) {
        self.insert_char('\n');
    }

    fn line_start(&self, idx: usize) -> usize {
        let mut i = idx.min(self.chars.len());
        while i > 0 && self.chars[i - 1] != '\n' {
            i -= 1;
        }
        i
    }

    fn line_end(&self, idx: usize) -> usize {
        let mut i = idx.min(self.chars.len());
        while i < self.chars.len() && self.chars[i] != '\n' {
            i += 1;
        }
        i
    }

    /// 在多行缓冲内上移一行；若没有上一行返回 false。
    pub fn move_up(&mut self) -> bool {
        let start = self.line_start(self.cursor);
        if start == 0 {
            return false;
        }
        let prev_start = self.line_start(start - 1);
        let prev_end = start - 1;
        let col = self.cursor - start;
        self.cursor = (prev_start + col).min(prev_end);
        true
    }

    /// 在多行缓冲内下移一行；若没有下一行返回 false。
    pub fn move_down(&mut self) -> bool {
        let end = self.line_end(self.cursor);
        if end >= self.chars.len() {
            return false;
        }
        let next_start = end + 1;
        let next_end = self.line_end(next_start);
        let col = self.cursor - self.line_start(self.cursor);
        self.cursor = (next_start + col).min(next_end);
        true
    }

    /// 处理编辑键；Up/Down 不在这里处理，交给调用方（多行移动、历史或命令面板）。
    pub fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> EditEvent {
        match code {
            KeyCode::Enter
                if modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) =>
            {
                self.insert_newline();
            }
            KeyCode::Enter => return EditEvent::Submit,
            KeyCode::Esc => return EditEvent::Cancel,
            KeyCode::Backspace => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.chars.remove(self.cursor);
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.chars.len() {
                    self.chars.remove(self.cursor);
                }
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => {
                if self.cursor < self.chars.len() {
                    self.cursor += 1;
                }
            }
            KeyCode::Home => self.cursor = self.line_start(self.cursor),
            KeyCode::End => self.cursor = self.line_end(self.cursor),
            KeyCode::Char(ch) if modifiers.contains(KeyModifiers::CONTROL) => match ch {
                'a' => self.cursor = self.line_start(self.cursor),
                'e' => self.cursor = self.line_end(self.cursor),
                'j' => self.insert_newline(),
                'u' => {
                    let start = self.line_start(self.cursor);
                    self.chars.drain(start..self.cursor);
                    self.cursor = start;
                }
                'k' => {
                    let end = self.line_end(self.cursor);
                    self.chars.drain(self.cursor..end);
                }
                'w' => {
                    while self.cursor > 0 && self.chars[self.cursor - 1].is_whitespace() {
                        self.cursor -= 1;
                        self.chars.remove(self.cursor);
                    }
                    while self.cursor > 0 && !self.chars[self.cursor - 1].is_whitespace() {
                        self.cursor -= 1;
                        self.chars.remove(self.cursor);
                    }
                }
                _ => {}
            },
            KeyCode::Char(ch) if !ch.is_control() => self.insert_char(ch),
            _ => {}
        }
        EditEvent::None
    }

    pub fn push_history(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        if self.history.last().map(|s| s.as_str()) == Some(line) {
            return;
        }
        self.history.push(line.to_string());
        if self.history.len() > HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.history_idx = None;
    }

    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next = match self.history_idx {
            None => {
                self.draft = self.text();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(next);
        let text = self.history[next].clone();
        self.set_chars(&text);
    }

    pub fn history_next(&mut self) {
        let Some(idx) = self.history_idx else {
            return;
        };
        if idx + 1 < self.history.len() {
            self.history_idx = Some(idx + 1);
            let text = self.history[idx + 1].clone();
            self.set_chars(&text);
        } else {
            self.history_idx = None;
            let draft = std::mem::take(&mut self.draft);
            self.set_chars(&draft);
        }
    }

    /// 按终端宽度硬折行，返回显示行与光标坐标。
    ///
    /// 第一行带 `prefix`，后续逻辑行使用等宽的缩进；显式换行与自动折行都会增加显示行。
    pub fn render(&self, prefix: &str, width: usize) -> InputRender {
        let prefix_width = display_width(prefix);
        let width = width.max(prefix_width + 2).max(2);
        let indent_width = prefix_width.min(width.saturating_sub(1));
        let indent: String = " ".repeat(indent_width);
        let mut lines: Vec<String> = vec![prefix.to_string()];
        let mut col = prefix_width;
        let mut cursor_row = 0usize;
        let mut cursor_col = prefix_width;
        let mut recorded = self.cursor == 0;

        for (i, ch) in self.chars.iter().enumerate() {
            if i == self.cursor {
                cursor_row = lines.len() - 1;
                cursor_col = col;
                recorded = true;
            }
            if *ch == '\n' {
                lines.push(indent.clone());
                col = indent_width;
                continue;
            }
            let (shown, w) = if self.mask {
                ('*', 1)
            } else {
                (*ch, ch.width().unwrap_or(0))
            };
            if col + w > width && col > 0 {
                lines.push(String::new());
                col = 0;
            }
            if let Some(last) = lines.last_mut() {
                last.push(shown);
            }
            col += w;
        }
        if !recorded {
            cursor_row = lines.len() - 1;
            cursor_col = col;
        }
        if cursor_col >= width {
            cursor_col = 0;
            cursor_row += 1;
            while lines.len() <= cursor_row {
                lines.push(String::new());
            }
        }

        InputRender {
            lines,
            cursor_row,
            cursor_col,
        }
    }
}

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut after_cr = false;
    for ch in text.chars() {
        if ch == '\r' {
            out.push('\n');
            after_cr = true;
            continue;
        }
        if ch == '\n' {
            if !after_cr {
                out.push('\n');
            }
            after_cr = false;
            continue;
        }
        after_cr = false;
        if !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

fn display_width(text: &str) -> usize {
    text.chars().map(|c| c.width().unwrap_or(0)).sum()
}

pub fn history_path(config_file: &Path) -> std::path::PathBuf {
    config_file
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("history")
}

pub fn load_history(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = text
        .lines()
        .map(decode_history)
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.len() > HISTORY_LIMIT {
        lines.drain(..lines.len() - HISTORY_LIMIT);
    }
    lines
}

pub fn append_history(path: &Path, line: &str) {
    let line = line.trim();
    if line.is_empty() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", encode_history(line));
    }
}

fn encode_history(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

fn decode_history(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_and_edits_at_cursor() {
        let mut e = LineEditor::new(false);
        e.insert_str("hello");
        e.handle_key(KeyCode::Left, KeyModifiers::NONE);
        e.handle_key(KeyCode::Left, KeyModifiers::NONE);
        e.handle_key(KeyCode::Char('X'), KeyModifiers::NONE);
        assert_eq!(e.text(), "helXlo");
        e.handle_key(KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(e.text(), "hello");
    }

    #[test]
    fn paste_preserves_newlines() {
        let mut e = LineEditor::new(false);
        e.insert_str("a\nb\r\nc");
        assert_eq!(e.text(), "a\nb\nc");
    }

    #[test]
    fn ctrl_j_inserts_newline() {
        let mut e = LineEditor::new(false);
        e.insert_str("ab");
        e.handle_key(KeyCode::Char('j'), KeyModifiers::CONTROL);
        assert_eq!(e.text(), "ab\n");
        e.handle_key(KeyCode::Char('c'), KeyModifiers::NONE);
        assert_eq!(e.text(), "ab\nc");
    }

    #[test]
    fn mask_hides_text_but_keeps_length() {
        let mut e = LineEditor::new(true);
        e.insert_str("secret");
        let render = e.render("Key> ", 40);
        assert_eq!(render.lines, vec!["Key> ******"]);
        assert_eq!(render.cursor_col, 11);
    }

    #[test]
    fn render_wraps_wide_chars() {
        let mut e = LineEditor::new(false);
        e.set_text("你好世界");
        let render = e.render("> ", 6);
        assert_eq!(render.lines, vec!["> 你好".to_string(), "世界".to_string()]);
        assert_eq!(render.cursor_row, 1);
        assert_eq!(render.cursor_col, 4);
    }

    #[test]
    fn render_multiline_with_indent() {
        let mut e = LineEditor::new(false);
        e.set_text("one\ntwo");
        let render = e.render("> ", 20);
        assert_eq!(render.lines, vec!["> one".to_string(), "  two".to_string()]);
        assert_eq!(render.cursor_row, 1);
        assert_eq!(render.cursor_col, 5);
    }

    #[test]
    fn vertical_movement_across_logical_lines() {
        let mut e = LineEditor::new(false);
        e.set_text("abc\ndef");
        e.handle_key(KeyCode::Home, KeyModifiers::NONE);
        assert_eq!(e.cursor, 4);
        assert!(e.move_up());
        assert_eq!(e.cursor, 0);
        assert!(e.move_down());
        assert_eq!(e.cursor, 4);
    }

    #[test]
    fn history_navigation_restores_draft() {
        let mut e = LineEditor::new(false).with_history(vec!["one".into(), "two".into()]);
        e.set_text("draft");
        e.history_prev();
        assert_eq!(e.text(), "two");
        e.history_prev();
        assert_eq!(e.text(), "one");
        e.history_next();
        assert_eq!(e.text(), "two");
        e.history_next();
        assert_eq!(e.text(), "draft");
    }

    #[test]
    fn history_escaping_roundtrip() {
        let text = "line1\nline2\\end";
        assert_eq!(decode_history(&encode_history(text)), text);
    }

    #[test]
    fn multiline_history_roundtrips_through_file() {
        let path = std::env::temp_dir().join(format!(
            "opensay-history-{}-{}.txt",
            std::process::id(),
            "multiline"
        ));
        let _ = fs::remove_file(&path);
        append_history(&path, "line1\nline2");
        assert_eq!(load_history(&path), vec!["line1\nline2".to_string()]);
        let _ = fs::remove_file(&path);
    }
}
