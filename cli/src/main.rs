//! OpenSay 命令行陪练。
//!
//! ```text
//! opensay --config config.json --topic "Describe your weekend"
//! opensay --config config.json              # 进入后手动输入话题
//! ```
//!
//! 一轮流程：start_session → 作答 → submit → score_answer → chat_stream → next_turn。
//! 与桌面端共用 `CoachService`，不重复实现任何业务规则。

mod configure;
mod tui;

use opensay_app::App;
use opensay_core::{
    PracticeState, ScoreReport, SessionFilter, SessionSort, Thresholds, Verdict,
};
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

全屏 TUI: Enter 提交 · ↑↓/PgUp/PgDn 滚动 · Esc 退出
轻量模式: /quit /sessions /topic /restore /configure /config /help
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
        let tui = tui::Tui::new(Arc::new(config), Arc::new(service), topic);
        if let Err(e) = tui.run().await {
            eprintln!("TUI 运行失败：{e}");
        }
        return;
    }

    loop {
        let snapshot = match service.snapshot().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("读取状态失败: {e}");
                return;
            }
        };
        let label = if snapshot.attempts == 0 {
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
            let mut parts = input.splitn(2, char::is_whitespace);
            let cmd = parts.next().unwrap_or("");
            let rest = parts.next().unwrap_or("").trim();
            match cmd {
                "/quit" => break,
                "/topic" => {
                    if rest.is_empty() {
                        println!("用法: /topic <话题>");
                        continue;
                    }
                    topic = rest.to_string();
                    match service.start_session(&config, topic.clone()).await {
                        Ok(s) => println!("会话 {} 已开始 · 话题「{}」", s.id, s.topic),
                        Err(e) => eprintln!("开始会话失败: {e}"),
                    }
                    continue;
                }
                "/sessions" => match service
                    .list_sessions(20, SessionSort::Recent, SessionFilter::All)
                    .await
                {
                    Ok(list) => {
                        for s in list {
                            println!("  {}  {}  {}", s.id, s.topic, s.started_at);
                        }
                    }
                    Err(e) => eprintln!("查询失败: {e}"),
                },
                "/restore" => {
                    if rest.is_empty() {
                        println!("用法: /restore <会话 id>");
                        continue;
                    }
                    match service.restore(rest.to_string()).await {
                        Ok(_) => println!("已恢复会话"),
                        Err(e) => eprintln!("恢复失败: {e}"),
                    }
                }
                "/configure" => match configure::run(&config) {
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
                "/config" => configure::show(&config),
                "/help" => print!("{HELP}"),
                other => println!("未知命令: {other}"),
            }
            continue;
        }

        if let Err(e) = service.submit().await {
            eprintln!("提交失败: {e}");
            continue;
        }

        let report = match service.score_answer(&config, topic.clone(), input.clone()).await {
            Ok(s) => s.last_report,
            Err(e) => {
                eprintln!("打分失败: {e}");
                continue;
            }
        };
        if let Some(report) = report {
            print_report(&report, &thresholds);
        }

        let snapshot = match service.snapshot().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("读取状态失败: {e}");
                return;
            }
        };
        if snapshot.state != PracticeState::TurnComplete {
            continue;
        }

        println!("── 老师反馈 ──");
        let history = vec![ChatMessage::user(format!(
            "话题：{topic}\n我的回答：{input}"
        ))];
        if let Err(e) = service
            .chat_stream(&config, history, |delta| {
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

    println!("已退出");
}
