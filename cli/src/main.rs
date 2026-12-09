//! OpenSay 命令行陪练。
//!
//! ```text
//! opensay --config config.json --topic "Describe your weekend"
//! opensay --config config.json              # 进入后手动输入话题
//! ```
//!
//! 一轮流程：start_session → 作答 → submit → score_answer → chat_stream → next_turn。
//! 与桌面端共用 `CoachService`，不重复实现任何业务规则。

mod commands;
mod configure;
mod tui;
mod turn;

use crate::turn::TurnEvent;
use opensay_app::App;
use opensay_core::SessionMode;

use opensay_model::ChatMessage;
use std::io::{self, BufRead, Write};

struct Args {
    config: Option<String>,
    topic: Option<String>,
    help: bool,
    no_tui: bool,
}

const HELP: &str = "\
opensay —— AI 表达陪练（命令行）

用法:
  opensay [选项]

选项:
  --config <path>    配置文件（默认 ~/.config/opensay/config.json，首次运行引导配置）
  --topic <text>     首个练习话题（省略则进入后询问）
  --no-tui           强制使用轻量行模式（默认 TTY 下启用全屏 TUI）
  -h, --help         显示帮助

全屏 TUI: Enter 提交 · ↑↓/PgUp/PgDn 滚动 · / 命令面板 · F1 / ?（空输入）帮助 · Ctrl+C 忙时中断 / 空闲退出 · Esc 退出
轻量模式: /quit /sessions /topic /restore /pin /rename /delete /export /chat /review /trail /pick /configure /config /help
";

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        config: None,
        topic: None,
        help: false,
        no_tui: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--config" => args.config = Some(it.next().ok_or("--config 缺少取值")?),
            "--topic" => args.topic = Some(it.next().ok_or("--topic 缺少取值")?),
            "--no-tui" => args.no_tui = true,
            "-h" | "--help" => args.help = true,
            other => return Err(format!("未知参数: {other}")),
        }
    }
    Ok(args)
}

fn prompt(label: &str) -> Option<String> {
    print!("{label}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) => None,
        Ok(_) => Some(line.trim().to_string()),
        Err(e) => {
            eprintln!("读取输入失败: {e}");
            None
        }
    }
}

fn print_outcome(
    outcome: &commands::Outcome,
    session_id: &mut Option<String>,
    session_topic: &mut String,
    topic: &mut String,
    chat_history: &mut Vec<ChatMessage>,
    free_chat: &mut bool,
) {
    if outcome.toggle_chat {
        if session_id.is_none() {
            println!("请先使用 /topic <话题> 新建会话");
        } else {
            *free_chat = !*free_chat;
            println!(
                "{}",
                if *free_chat {
                    "已进入自由对话模式（/chat 退出）"
                } else {
                    "已退出自由对话模式，回到陪练模式"
                }
            );
        }
    }
    for line in &outcome.lines {
        println!("{line}");
    }
    if let Some(session) = &outcome.started {
        *session_id = Some(session.id.clone());
        *session_topic = session.topic.clone();
        *topic = session.topic.clone();
        chat_history.clear();
        *free_chat = false;
        println!("当前问题：{topic}");
    }
    if let Some(restored) = &outcome.restored {
        *session_id = Some(restored.session.id.clone());
        *session_topic = restored.session.topic.clone();
        *topic = outcome
            .snapshot
            .as_ref()
            .map(|s| s.prompt.clone())
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| restored.session.topic.clone());
        chat_history.clear();
        chat_history.extend(
            restored
                .history
                .messages
                .iter()
                .filter(|m| m.role == "user" || m.role == "assistant")
                .map(|m| ChatMessage {
                    role: m.role.clone(),
                    content: m.content.clone(),
                }),
        );
        *free_chat = false;
        for line in commands::transcript(&restored.session, &restored.history) {
            let prefix = match line.speaker {
                commands::Speaker::User => "你  ",
                commands::Speaker::Coach => "老师",
                commands::Speaker::Hint => "小译",
                commands::Speaker::System => "系统",
            };
            println!("{prefix} {}", line.text);
        }
        println!("当前问题：{topic}");
    }
    if let Some(session) = &outcome.renamed {
        if session_id.as_deref() == Some(session.id.as_str()) {
            *session_topic = session.topic.clone();
        }
    }
    if let Some(id) = &outcome.deleted {
        if session_id.as_deref() == Some(id.as_str()) {
            *session_id = None;
            session_topic.clear();
            topic.clear();
            chat_history.clear();
            *free_chat = false;
        }
    }
}

#[tokio::main]
async fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("参数错误: {e}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    if args.help {
        print!("{HELP}");
        return;
    }

    configure::load_master_into_env();

    let app = match &args.config {
        Some(path) => match App::load(path) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("加载配置失败: {e}");
                std::process::exit(2);
            }
        },
        None => {
            let path = configure::config_path();
            if path.exists() {
                match App::load(&path) {
                    Ok(a) => a,
                    Err(e) => {
                        eprintln!("加载配置失败: {e}");
                        std::process::exit(2);
                    }
                }
            } else {
                match configure::ensure_config() {
                    Some(cfg) => App::from_config(cfg),
                    None => App::from_config(opensay_core::Config::default()),
                }
            }
        }
    };
    let startup_warnings = app.startup_warnings.clone();
    let mut config = app.config;
    let service = app.service;

    use std::io::IsTerminal;
    use std::sync::Arc;

    // TTY 下默认全屏 TUI；非 TTY（管道/CI）或 --no-tui 用轻量行模式。
    let use_tui = !args.no_tui && io::stdin().is_terminal() && io::stdout().is_terminal();

    // 允许留空直接进入，再 /pick 或 /restore；不必为了看历史先创建新会话。
    let mut topic = match args.topic {
        Some(t) => t,
        None => match prompt("话题（留空进入历史会话）> ") {
            Some(t) => t.trim().to_string(),
            None => return,
        },
    };

    let mut session_id = None;
    let mut session_topic = String::new();
    if !topic.is_empty() {
        let session = match service
            .start_session(
                &config,
                topic.clone(),
                config.app.role,
                opensay_core::SessionMode::Coach,
            )
            .await
        {
            Ok(s) => {
                if !use_tui {
                    println!("会话 {} 已开始 · 话题「{}」", s.id, s.topic);
                }
                s
            }
            Err(e) => {
                eprintln!("开始会话失败: {e}");
                return;
            }
        };
        session_topic = session.topic.clone();
        session_id = Some(session.id);
    }
    let mut chat_history: Vec<ChatMessage> = Vec::new();
    let mut free_chat = false;

    if use_tui {
        let tui = tui::Tui::new(
            Arc::new(config),
            Arc::new(service),
            topic,
            session_id,
            startup_warnings,
        );
        if let Err(e) = tui.run().await {
            eprintln!("TUI 运行失败：{e}");
        }
        return;
    }

    for warning in &startup_warnings {
        eprintln!("警告：{warning}");
    }
    if session_id.is_none() {
        println!("尚未开始会话：/topic <话题> 新建，或 /pick、/restore 恢复历史。");
    }

    loop {
        let snapshot = match service.snapshot().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("读取状态失败: {e}");
                return;
            }
        };
        let label = if free_chat {
            "对话> "
        } else if snapshot.attempts == 0 {
            "作答> "
        } else {
            "修改> "
        };

        let input = match prompt(label) {
            Some(s) => s,
            None => break,
        };
        if input.is_empty() {
            continue;
        }

        if input.starts_with('/') {
            let command = match commands::parse(&input) {
                Ok(Some(command)) => command,
                Ok(None) => continue,
                Err(e) => {
                    println!("{e}");
                    continue;
                }
            };

            match command {
                commands::Command::Quit => break,
                commands::Command::Help => println!("{}", commands::HELP),
                commands::Command::Configure => match configure::run(&config) {
                    Some(cfg) => {
                        let t = cfg.correction.thresholds;
                        if let Err(e) = service.set_thresholds(t).await {
                            eprintln!("更新阈值失败: {e}");
                        } else {
                            config = cfg;
                            println!("配置已更新，立即生效");
                        }
                    }
                    None => println!("配置已取消"),
                },
                commands::Command::Config => configure::show(&config),
                other => {
                    let outcome = commands::execute(
                        other,
                        &service,
                        &config,
                        &commands::CurrentSession {
                            id: session_id.clone(),
                        },
                    )
                    .await;
                    print_outcome(
                        &outcome,
                        &mut session_id,
                        &mut session_topic,
                        &mut topic,
                        &mut chat_history,
                        &mut free_chat,
                    );
                }
            }
            continue;
        }

        if free_chat {
            if let Err(e) = service
                .record_message("user".to_string(), input.clone())
                .await
            {
                eprintln!("保存消息失败: {e}");
            }
            chat_history.push(ChatMessage::user(input.clone()));
            let mut streamed = String::new();
            match service
                .chat_stream(&config, chat_history.clone(), SessionMode::Free, |event| match event {
                    opensay_app::StreamEvent::Token(delta) => {
                        print!("{delta}");
                        let _ = io::stdout().flush();
                        streamed.push_str(delta);
                    }
                    opensay_app::StreamEvent::Reset => {
                        // 上一段被判定为中文，作废重来。
                        print!("\n（回复说成了中文，已作废并重试）");
                        let _ = io::stdout().flush();
                        streamed.clear();
                    }
                })
                .await
            {
                Ok(text) => {
                    println!();
                    let text = if text.trim().is_empty() {
                        streamed
                    } else {
                        text
                    };
                    if text.trim().is_empty() {
                        chat_history.pop();
                    } else {
                        let _ = service
                            .record_message("assistant".to_string(), text.clone())
                            .await;
                        chat_history.push(ChatMessage::assistant(text));
                    }
                }
                Err(e) => {
                    chat_history.pop();
                    eprintln!("\n对话失败: {e}");
                }
            }
            continue;
        }

        if session_id.is_none() {
            println!("请先使用 /topic <话题> 新建会话");
            continue;
        }

        // 一轮的业务链与 TUI 共用（见 `turn` 模块），这里只负责打印。
        let mut feedback_header_printed = false;
        let thresholds = config.correction.thresholds;
        let outcome = turn::run_turn(
            &service,
            &config,
            &topic,
            &session_topic,
            &input,
            &mut chat_history,
            |event| match event {
                TurnEvent::Token(delta) => {
                    if !feedback_header_printed {
                        feedback_header_printed = true;
                        println!("\n── 老师反馈 ──");
                    }
                    print!("{delta}");
                    let _ = io::stdout().flush();
                }
                TurnEvent::Reset => {
                    // 上一段被判成中文作废：换行重来，别把中文残句留在屏幕上。
                    feedback_header_printed = false;
                    println!("\n（回复说成了中文，已作废并重试）");
                }
                TurnEvent::Score { report, released } => {
                    println!("\n{}", turn::report_text(&report, &thresholds, released));
                }
                TurnEvent::Hint(text) => {
                    println!("\n── 小译（中文提示）──\n{text}");
                }
                TurnEvent::Prompt(_) => {}
                TurnEvent::Notice(text) => {
                    eprintln!("{text}");
                }
                TurnEvent::Status { .. } => {}
            },
        )
        .await;

        if !outcome.next_prompt.is_empty() {
            topic = outcome.next_prompt.clone();
        }
    }

    println!("已退出");
}
