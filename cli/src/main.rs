//! OpenSay 命令行陪练。
//!
//! ```text
//! opensay --config config.json --topic "Describe your weekend"
//! opensay --config config.json              # 进入后手动输入话题
//! ```
//!
//! 一轮流程：start_session → 作答 → submit → score_answer → chat_stream → next_turn。
//! 与桌面端共用 `CoachService`，不重复实现任何业务规则。

mod command;
mod configure;
mod tui;

use opensay_app::{App, CoachService};
use opensay_core::{Config, MachineSnapshot, PracticeState, ScoreReport, Thresholds, Verdict};
use opensay_model::ChatMessage;
use std::io::{self, BufRead, Write};

struct Args {
    config: Option<String>,
    topic: Option<String>,
    help: bool,
    version: bool,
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
  -V, --version      显示版本

全屏 TUI: Enter 提交 · ↑↓/PgUp/PgDn 滚动 · Esc 退出 · /help 查看命令
";

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        config: None,
        topic: None,
        help: false,
        version: false,
        no_tui: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--config" => args.config = Some(it.next().ok_or("--config 缺少取值")?),
            "--topic" => args.topic = Some(it.next().ok_or("--topic 缺少取值")?),
            "--no-tui" => args.no_tui = true,
            "-h" | "--help" => args.help = true,
            "-V" | "--version" => args.version = true,
            other => return Err(format!("未知参数: {other}")),
        }
    }
    Ok(args)
}

fn help_text() -> String {
    format!("{HELP}\n{}", command::COMMAND_HELP)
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

fn verdict_text(v: Verdict) -> &'static str {
    match v {
        Verdict::NeedsCorrection => "需修改",
        Verdict::Confirmed => "通过",
        Verdict::AutoPassed => "自动放行",
    }
}

fn print_report(report: &ScoreReport, thresholds: &Thresholds) {
    println!("── 打分 ──");
    for d in &report.dimensions {
        println!("  {:<12} {:>3}  (权重 {:.2})", d.name, d.score, d.weight);
        if let Some(c) = &d.comment {
            println!("              {}", c);
        }
    }
    println!(
        "  总分 {} · {}",
        report.total,
        verdict_text(report.verdict(thresholds))
    );
    for c in &report.comments {
        println!("  · {c}");
    }
}

/// 打分完成后的统一收尾：打印报告，本轮完成时请求老师反馈并进入下一轮。
async fn finish_scored_turn(
    service: &CoachService,
    config: &Config,
    topic: &str,
    answer: &str,
    snapshot: MachineSnapshot,
    thresholds: &Thresholds,
) {
    if let Some(report) = &snapshot.last_report {
        print_report(report, thresholds);
    }
    if snapshot.state != PracticeState::TurnComplete {
        return;
    }

    println!("── 老师反馈 ──");
    let history = vec![ChatMessage::user(format!(
        "话题：{topic}\n我的回答：{answer}"
    ))];
    if let Err(e) = service
        .chat_stream(config, history, |delta| {
            print!("{delta}");
            let _ = io::stdout().flush();
        })
        .await
    {
        eprintln!("\n对话失败: {e}");
    }
    println!();

    if let Err(e) = service.next_turn().await {
        eprintln!("进入下一轮失败: {e}");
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
        .map(std::path::PathBuf::from)
        .unwrap_or_else(configure::config_path);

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
    let mut config = app.config;
    let service = app.service;
    let mut thresholds = config.correction.thresholds;

    use std::io::IsTerminal;
    use std::sync::Arc;

    // TTY 下默认全屏 TUI；非 TTY（管道/CI）或 --no-tui 用轻量行模式。
    let use_tui = !args.no_tui && io::stdin().is_terminal() && io::stdout().is_terminal();

    let mut topic = match args.topic {
        Some(t) => t,
        None => match prompt("话题> ") {
            Some(t) if !t.is_empty() => t,
            _ => return,
        },
    };

    match service.start_session(&config, topic.clone()).await {
        Ok(s) => {
            if !use_tui {
                println!("会话 {} 已开始 · 话题「{}」", s.id, s.topic);
            }
        }
        Err(e) => {
            eprintln!("开始会话失败: {e}");
            return;
        }
    }

    if use_tui {
        let tui = tui::Tui::new(Arc::new(config), Arc::new(service), topic, config_file);
        if let Err(e) = tui.run().await {
            eprintln!("TUI 运行失败：{e}");
        }
        return;
    }

    let mut last_answer: Option<String> = None;

    loop {
        let snapshot = match service.snapshot().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("读取状态失败: {e}");
                return;
            }
        };

        // 上次打分失败会停在 AwaitingScore：此时不能再提交，只能重试或重置。
        let awaiting_score = snapshot.state == PracticeState::AwaitingScore;
        let label = if awaiting_score {
            "重试> "
        } else if snapshot.attempts == 0 {
            "作答> "
        } else {
            "修改> "
        };
        if awaiting_score {
            println!("打分未完成：/retry 重试打分，/reset 放弃本轮");
        }

        let input = match prompt(label) {
            Some(s) => s,
            None => break,
        };
        if input.is_empty() {
            continue;
        }

        if let Some(parsed) = command::parse(&input) {
            let cmd = match parsed {
                command::Parsed::Command(cmd) => cmd,
                command::Parsed::Error(msg) => {
                    println!("{msg}");
                    continue;
                }
            };
            match cmd {
                command::Command::Quit => break,
                command::Command::Help => print!("{}", help_text()),
                command::Command::Topic(new_topic) => {
                    match service.start_session(&config, new_topic.clone()).await {
                        Ok(s) => {
                            topic = new_topic;
                            last_answer = None;
                            println!("会话 {} 已开始 · 话题「{}」", s.id, s.topic);
                        }
                        Err(e) => eprintln!("开始会话失败: {e}"),
                    }
                }
                command::Command::Sessions(limit) => match service.list_sessions(limit).await {
                    Ok(list) => {
                        for line in command::session_lines(&list) {
                            println!("{line}");
                        }
                    }
                    Err(e) => eprintln!("查询失败: {e}"),
                },
                command::Command::Restore(id) => match service.restore(id.clone()).await {
                    Ok(snapshot) => {
                        if let Ok(list) = service.list_sessions(1000).await {
                            if let Some(s) = list.into_iter().find(|s| s.id == id) {
                                topic = s.topic;
                            }
                        }
                        last_answer = None;
                        println!(
                            "已恢复会话 {} · 状态 {} · 话题「{}」",
                            id,
                            snapshot.state.as_str(),
                            topic
                        );
                    }
                    Err(e) => eprintln!("恢复失败: {e}"),
                },
                command::Command::LowScore { below, limit } => {
                    let below = below.unwrap_or(thresholds.confirm_score);
                    match service.low_score_turns(below, limit).await {
                        Ok(list) => {
                            println!("错题本（低于 {} 分）:", below);
                            for line in command::low_turn_lines(&list) {
                                println!("{line}");
                            }
                        }
                        Err(e) => eprintln!("查询失败: {e}"),
                    }
                }
                command::Command::Reset => match service.reset().await {
                    Ok(snapshot) => {
                        last_answer = None;
                        println!("已重置 · 状态 {}", snapshot.state.as_str());
                    }
                    Err(e) => eprintln!("重置失败: {e}"),
                },
                command::Command::Retry => {
                    let Some(answer) = last_answer.clone() else {
                        println!("没有可重试的打分");
                        continue;
                    };
                    if !awaiting_score {
                        println!("当前状态无需重试");
                        continue;
                    }
                    match service
                        .score_answer(&config, topic.clone(), answer.clone())
                        .await
                    {
                        Ok(snapshot) => {
                            last_answer = None;
                            finish_scored_turn(
                                &service,
                                &config,
                                &topic,
                                &answer,
                                snapshot,
                                &thresholds,
                            )
                            .await;
                        }
                        Err(e) => eprintln!("打分失败: {e}"),
                    }
                }
                command::Command::Status => {
                    for line in command::status_lines(&snapshot, &thresholds) {
                        println!("{line}");
                    }
                }
                command::Command::Config => configure::show(&config, &config_file),
                command::Command::Configure => match configure::run(&config, &config_file) {
                    Some(cfg) => {
                        let t = cfg.correction.thresholds;
                        if let Err(e) = service.set_thresholds(t).await {
                            eprintln!("更新阈值失败: {e}");
                        } else {
                            config = cfg;
                            thresholds = t;
                            println!("配置已更新，立即生效");
                        }
                    }
                    None => println!("配置已取消"),
                },
            }
            continue;
        }

        if awaiting_score {
            println!("当前处于待打分状态：/retry 重试，/reset 放弃本轮");
            continue;
        }

        if let Err(e) = service.submit().await {
            eprintln!("提交失败: {e}");
            continue;
        }
        last_answer = Some(input.clone());

        match service
            .score_answer(&config, topic.clone(), input.clone())
            .await
        {
            Ok(snapshot) => {
                last_answer = None;
                finish_scored_turn(&service, &config, &topic, &input, snapshot, &thresholds).await;
            }
            Err(e) => {
                eprintln!("打分失败: {e}");
                println!("可输入 /retry 重试，或 /reset 放弃本轮");
            }
        }
    }

    println!("已退出");
}
