//! OpenSay 命令行陪练。
//!
//! TTY 下使用 Claude Code 风格的内联 REPL：历史消息进入终端 scrollback，
//! 底部固定输入区与状态行；非 TTY/`--no-tui` 回退到轻量行模式。
//!
//! 一轮流程：start_session → 作答 → submit → score_answer → chat_stream → next_turn。
//! 业务规则与桌面端共用 `CoachService`。

mod command;
mod configure;
mod editor;
mod init;
mod line_mode;
mod palette;
mod picker;
mod repl;
mod terminal;

use opensay_app::App;
use opensay_core::Config;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;

struct Args {
    config: Option<String>,
    topic: Option<String>,
    help: bool,
    version: bool,
    no_tui: bool,
    init: bool,
}

const HELP: &str = "\
opensay —— AI 表达陪练（命令行）

用法:
  opensay [选项]
  opensay init                 重新运行模型配置向导

选项:
  --config <path>    配置文件（默认 ~/.config/opensay/config.json）
  --topic <text>     首个练习话题（省略则进入后询问）
  --no-tui           强制使用轻量行模式（默认 TTY 下启用内联 REPL）
  -h, --help         显示帮助
  -V, --version      显示版本
";

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        config: None,
        topic: None,
        help: false,
        version: false,
        no_tui: false,
        init: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--config" => args.config = Some(it.next().ok_or("--config 缺少取值")?),
            "--topic" => args.topic = Some(it.next().ok_or("--topic 缺少取值")?),
            "--no-tui" => args.no_tui = true,
            "-h" | "--help" => args.help = true,
            "-V" | "--version" => args.version = true,
            "init" => args.init = true,
            other => return Err(format!("未知参数: {other}")),
        }
    }
    Ok(args)
}

fn help_text() -> String {
    format!("{HELP}\n{}", command::help_text())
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

fn enter_terminal() -> terminal::TerminalGuard {
    match terminal::TerminalGuard::enter() {
        Ok(guard) => guard,
        Err(e) => {
            eprintln!("初始化终端失败: {e}");
            std::process::exit(2);
        }
    }
}

fn print_banner(config: &Config, config_file: &std::path::Path) {
    let provider = config
        .model
        .provider
        .map(|p| p.as_str())
        .unwrap_or("custom");
    let _ = terminal::stream_line(
        &format!("✻ 开口 OpenSay  v{}", env!("CARGO_PKG_VERSION")),
        terminal::Tone::Accent,
    );
    let _ = terminal::stream_line(
        &format!("  英语表达陪练 · {provider}/{}", config.model.model_id),
        terminal::Tone::Dim,
    );
    let _ = terminal::stream_line(
        &format!("  配置 {}", config_file.display()),
        terminal::Tone::Dim,
    );
    let _ = terminal::stream_line(
        "  输入回答开始练习 · /help 命令 · Ctrl+C 退出",
        terminal::Tone::Dim,
    );
    let _ = terminal::stream_line("", terminal::Tone::Plain);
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
    if args.version {
        println!("opensay {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.help {
        print!("{}", help_text());
        return;
    }

    configure::load_master_into_env();

    let config_file = args
        .config
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(configure::config_path);
    terminal::init_theme(&config_file);

    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    let interactive = terminal && !args.no_tui;

    let (base, load_failed) = if config_file.exists() {
        match Config::load(&config_file) {
            Ok(config) => (config, false),
            Err(e) => {
                eprintln!("加载配置失败: {e}");
                if !args.init {
                    std::process::exit(2);
                }
                (Config::default(), true)
            }
        }
    } else {
        (Config::default(), false)
    };

    if args.init {
        if interactive {
            let _guard = enter_terminal();
            print_banner(&base, &config_file);
            let mut live = terminal::LiveRegion::new();
            if init::run_at(&base, &config_file, &mut live).is_none() {
                let _ = live.clear();
                let _ = terminal::stream_line("已取消", terminal::Tone::Dim);
            }
        } else {
            configure::run(&base, &config_file);
        }
        return;
    }

    if interactive {
        let _guard = enter_terminal();
        let config = if !config_file.exists() || load_failed {
            let _ = terminal::stream_line("首次运行 · 配置模型", terminal::Tone::Accent);
            let _ = terminal::stream_line("", terminal::Tone::Plain);
            let mut live = terminal::LiveRegion::new();
            match init::run_at(&base, &config_file, &mut live) {
                Some(config) => config,
                None => {
                    let _ = live.clear();
                    eprintln!("未配置模型，已退出");
                    return;
                }
            }
        } else {
            base
        };

        print_banner(&config, &config_file);
        let app = App::from_config(config);
        let repl = repl::Repl::new(
            app.config,
            Arc::new(app.service),
            args.topic.clone(),
            config_file,
        );
        if let Err(e) = repl.run().await {
            eprintln!("运行失败: {e}");
        }
        return;
    }

    // 非 TTY / --no-tui：轻量行模式。
    let config = if !config_file.exists() || load_failed {
        configure::ensure_config(&base, &config_file).unwrap_or_else(|| {
            eprintln!("未配置模型，使用默认配置");
            Config::default()
        })
    } else {
        base
    };
    let app = App::from_config(config);
    let config = app.config;
    let service = app.service;
    let thresholds = config.correction.thresholds;

    let topic = match args.topic {
        Some(topic) => topic,
        None => match prompt("话题> ") {
            Some(topic) if !topic.is_empty() => topic,
            _ => return,
        },
    };

    match service.start_session(&config, topic.clone()).await {
        Ok(session) => println!("会话 {} 已开始 · 话题「{}」", session.id, session.topic),
        Err(e) => {
            eprintln!("开始会话失败: {e}");
            return;
        }
    }

    let state = command::CommandState {
        topic,
        last_answer: None,
        thresholds,
    };
    if let Err(e) = line_mode::run(config, service, state, &config_file).await {
        eprintln!("运行失败: {e}");
    }
}
