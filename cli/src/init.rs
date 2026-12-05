//! 首启 / `opensay init` 向导：箭头选择供应商、掩码输入密钥、校验后落盘。
//!
//! 只在 TTY 下使用；非 TTY 仍走 `configure.rs` 的逐行问答。

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use opensay_core::{
    build_provider_config, ensure_master_key, providers, save_config_file_at, ChatOverride, Config,
};
use std::path::Path;

use crate::editor::{EditEvent, LineEditor};
use crate::picker::{self, Item};
use crate::terminal::{self, LiveRegion, Tone, UiLine};

pub fn run_at(base: &Config, path: &Path, region: &mut LiveRegion) -> Option<Config> {
    let spec = choose_provider(region)?;
    region
        .print_above(&[UiLine::new(
            format!("已选择供应商：{}", spec.display_name),
            Tone::Accent,
        )])
        .ok()?;

    let master = ensure_master_key();
    let mut model_id = String::new();
    let mut api_key: Option<String> = None;
    let mut base_url = spec.base_url.map(str::to_string);
    let mut temperature = 0.3f32;

    loop {
        let id = prompt_line(
            region,
            "打分模型> ",
            &model_id,
            false,
            "输入模型名 · Esc 取消",
        )?;
        if id.trim().is_empty() {
            let _ = region.print_above(&[UiLine::new("模型名不能为空", Tone::Error)]);
            continue;
        }
        model_id = id.trim().to_string();
        let _ = region.print_above(&[UiLine::dim(format!("打分模型：{model_id}"))]);

        let key_label = if spec.api_key_required {
            "API Key> "
        } else {
            "API Key（留空表示不需要）> "
        };
        let existing_key = api_key.as_deref().unwrap_or("");
        let key = prompt_line(region, key_label, existing_key, true, "输入不会回显 · Enter 确认")?;
        api_key = if key.trim().is_empty() {
            None
        } else {
            Some(key.trim().to_string())
        };
        let _ = region.print_above(&[UiLine::dim(format!(
            "API Key：{}",
            if api_key.is_some() { "已设置" } else { "未设置" }
        ))]);

        let default_url = base_url.clone().unwrap_or_default();
        let url = prompt_line(
            region,
            "base_url> ",
            &default_url,
            false,
            "OpenAI 兼容端点 · Esc 取消",
        )?;
        base_url = if url.trim().is_empty() {
            None
        } else {
            Some(url.trim().to_string())
        };
        let _ = region.print_above(&[UiLine::dim(format!(
            "base_url：{}",
            base_url.as_deref().unwrap_or("(供应商预设)")
        ))]);

        let temp = prompt_line(
            region,
            "打分温度> ",
            &temperature.to_string(),
            false,
            "建议 0.3 · Enter 使用默认",
        )?;
        temperature = temp.trim().parse().unwrap_or(0.3);
        let _ = region.print_above(&[UiLine::dim(format!("打分温度：{temperature}"))]);

        let different = prompt_line(
            region,
            "对话模型是否与打分不同？(y/N)> ",
            "N",
            false,
            "N 表示沿用打分模型",
        )?;
        let chat = if different.trim().eq_ignore_ascii_case("y") {
            let chat_id = prompt_line(region, "对话模型> ", &model_id, false, "输入对话模型名")?;
            let chat_temp = prompt_line(region, "对话温度> ", "0.7", false, "建议 0.7")?;
            Some(ChatOverride {
                model_id: if chat_id.trim() == model_id {
                    None
                } else {
                    Some(chat_id.trim().to_string())
                },
                temperature: Some(chat_temp.trim().parse().unwrap_or(0.7)),
                ..Default::default()
            })
        } else {
            None
        };
        let _ = region.print_above(&[UiLine::dim(format!(
            "对话模型：{}",
            if chat.is_some() {
                "单独配置"
            } else {
                "沿用打分模型"
            }
        ))]);

        match build_provider_config(
            base,
            spec.id,
            &model_id,
            api_key.as_deref(),
            base_url.clone(),
            temperature,
            chat,
            &master,
        ) {
            Ok(config) => match save_config_file_at(&config, path) {
                Ok(saved) => {
                    let _ = region.print_above(&[
                        UiLine::new(format!("✓ 配置已保存到 {}", saved.display()), Tone::Accent),
                        UiLine::dim(format!(
                            "主密钥保存在 {}，运行时自动读取",
                            opensay_core::master_key_path().display()
                        )),
                    ]);
                    return Some(config);
                }
                Err(e) => {
                    let _ = region.print_above(&[UiLine::new(
                        format!("写入配置失败：{e}"),
                        Tone::Error,
                    )]);
                }
            },
            Err(e) => {
                let _ = region.print_above(&[
                    UiLine::new(format!("配置校验失败：{e}"), Tone::Error),
                    UiLine::dim("请重新填写"),
                ]);
            }
        }
    }
}

fn choose_provider(region: &mut LiveRegion) -> Option<providers::ProviderSpec> {
    let all = providers::default_registry();
    let items: Vec<Item> = all
        .iter()
        .map(|spec| {
            let auth = if spec.api_key_required {
                "需 Key"
            } else if spec.id == providers::ProviderId::Custom {
                "可选 Key"
            } else {
                "免 Key"
            };
            let detail = match spec.base_url {
                Some(url) => format!("{}  —  {url}", spec.note),
                None => spec.note.to_string(),
            };
            Item::new(format!("{}  ·  {auth}", spec.display_name)).with_detail(detail)
        })
        .collect();
    let index = picker::select(
        region,
        "选择模型供应商（↑↓ 选择 · Enter 确认 · Esc 取消）",
        &items,
    )
    .ok()??;
    all.get(index).cloned()
}

/// 单行输入。供向导与 REPL 的话题询问复用。
pub fn prompt_line(
    region: &mut LiveRegion,
    label: &str,
    initial: &str,
    mask: bool,
    hint: &str,
) -> Option<String> {
    let mut editor = LineEditor::new(mask);
    editor.set_text(initial);

    loop {
        let width = terminal::width();
        let render = editor.render(label, width);
        let mut lines: Vec<UiLine> = render
            .lines
            .into_iter()
            .map(UiLine::plain)
            .collect();
        lines.push(UiLine::dim(hint));
        region
            .draw(&lines, Some((render.cursor_row, render.cursor_col)))
            .ok()?;

        match event::read() {
            Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                if key.code == KeyCode::Char('c')
                    && key
                        .modifiers
                        .contains(crossterm::event::KeyModifiers::CONTROL)
                {
                    let _ = region.clear();
                    return None;
                }
                if key.code == KeyCode::Char('d')
                    && key
                        .modifiers
                        .contains(crossterm::event::KeyModifiers::CONTROL)
                    && editor.is_empty()
                {
                    let _ = region.clear();
                    return None;
                }
                match editor.handle_key(key.code, key.modifiers) {
                    EditEvent::Submit => {
                        let _ = region.clear();
                        return Some(editor.text().replace('\n', " "));
                    }
                    EditEvent::Cancel => {
                        let _ = region.clear();
                        return None;
                    }
                    EditEvent::None => {}
                }
            }
            Ok(Event::Paste(text)) => editor.insert_str(&text),
            Ok(Event::Resize(_, _)) => {
                let _ = terminal::clear_screen();
                region.invalidate();
            }
            _ => {}
        }
    }
}
