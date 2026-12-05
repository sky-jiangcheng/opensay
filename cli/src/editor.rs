//! 单行输入编辑：光标、编辑键、历史、掩码与折行渲染。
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
        self.chars = text.chars().filter(|c| !c.is_control()).collect();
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

    pub fn insert_str(&mut self, text: &str) {
        for ch in text.chars() {
            if ch == '\n' || ch == '\r' {
                self.insert_char(' ');
            } else if !ch.is_control() {
                self.insert_char(ch);
            }
        }
    }

    fn insert_char(&mut self, ch: char) {
        self.chars.insert(self.cursor, ch);
        self.cursor += 1;
    }

    /// 处理编辑键；Up/Down 不在这里处理，交给调用方（历史或命令面板）。
    pub fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> EditEvent {
        match code {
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
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.chars.len(),
            KeyCode::Char(ch) if modifiers.contains(KeyModifiers::CONTROL) => match ch {
                'a' => self.cursor = 0,
                'e' => self.cursor = self.chars.len(),
                'u' => {
                    self.chars.drain(..self.cursor);
                    self.cursor = 0;
                }
                'k' => self.chars.truncate(self.cursor),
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
    pub fn render(&self, prefix: &str, width: usize) -> InputRender {
        let width = width.max(2);
        let mut lines: Vec<String> = vec![String::new()];
        let mut col = 0usize;

        for ch in prefix.chars() {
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

        let mut cursor_row = 0usize;
        let mut cursor_col = col;
        if self.cursor != 0 {
            cursor_col = 0;
        }
        let mut recorded = self.cursor == 0;

        for (i, ch) in self.chars.iter().enumerate() {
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
            if i + 1 == self.cursor {
                cursor_row = lines.len() - 1;
                cursor_col = col;
                recorded = true;
            }
        }
        if !recorded {
            cursor_row = lines.len() - 1;
            cursor_col = col;
        }

        InputRender {
            lines,
            cursor_row,
            cursor_col,
        }
    }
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
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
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
        let _ = writeln!(file, "{line}");
    }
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
    fn paste_newlines_become_spaces() {
        let mut e = LineEditor::new(false);
        e.insert_str("a\nb\r\nc");
        assert_eq!(e.text(), "a b  c");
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
}
