//! 通用箭头选择器：供应商、最近会话、主题等复用。

use crate::terminal::{self, LiveRegion, Tone, UiLine};
use crossterm::cursor;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use std::io::{self, Write};

pub struct Item {
    pub label: String,
    pub detail: Option<String>,
}

impl Item {
    pub fn new(label: impl Into<String>) -> Self {
        Item {
            label: label.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// 在底部活区内显示可选列表，返回选中下标；Esc/q 返回 None。
pub fn select(
    region: &mut LiveRegion,
    title: &str,
    items: &[Item],
) -> io::Result<Option<usize>> {
    if items.is_empty() {
        return Ok(None);
    }
    let mut stdout = io::stdout();
    execute!(stdout, cursor::Hide)?;
    let result = select_loop(region, title, items);
    let _ = region.clear();
    let _ = execute!(stdout, cursor::Show);
    let _ = stdout.flush();
    result
}

fn select_loop(
    region: &mut LiveRegion,
    title: &str,
    items: &[Item],
) -> io::Result<Option<usize>> {
    let mut index = 0usize;
    let mut offset = 0usize;

    'outer: loop {
        let height = terminal::height();
        let rows_per_item = if items.iter().any(|i| i.detail.is_some()) {
            2
        } else {
            1
        };
        let max_items = ((height.saturating_sub(4)) / rows_per_item).max(1);
        if index < offset {
            offset = index;
        }
        if index >= offset + max_items {
            offset = index + 1 - max_items;
        }

        let mut lines = vec![UiLine::new(title, Tone::Accent), UiLine::plain("")];
        for (i, item) in items.iter().enumerate().skip(offset).take(max_items) {
            let marker = if i == index { "❯ " } else { "  " };
            let tone = if i == index {
                Tone::Accent
            } else {
                Tone::Plain
            };
            let label = terminal::truncate_plain(&item.label, terminal::width().saturating_sub(2));
            lines.push(UiLine::new(format!("{marker}{label}"), tone));
            if let Some(detail) = &item.detail {
                let detail = terminal::truncate_plain(detail, terminal::width().saturating_sub(6));
                lines.push(UiLine::dim(format!("    {detail}")));
            }
        }
        if offset + max_items < items.len() {
            lines.push(UiLine::dim("  ↓ 更多"));
        }
        region.draw(&lines, None)?;

        loop {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                    KeyCode::Up => {
                        index = if index == 0 {
                            items.len() - 1
                        } else {
                            index - 1
                        };
                        continue 'outer;
                    }
                    KeyCode::Down => {
                        index = (index + 1) % items.len();
                        continue 'outer;
                    }
                    KeyCode::Enter => return Ok(Some(index)),
                    KeyCode::Esc => return Ok(None),
                    KeyCode::Char('q') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                        return Ok(None);
                    }
                    KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        let _ = terminal::clear_screen();
                        region.invalidate();
                        continue 'outer;
                    }
                    _ => {}
                },
                Event::Resize(_, _) => {
                    let _ = terminal::clear_screen();
                    region.invalidate();
                    continue 'outer;
                }
                _ => {}
            }
        }
    }
}
