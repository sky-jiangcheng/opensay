//! 非 TTY / `--no-tui` 的轻量行模式。
//!
//! 与内联 REPL 共用 `command` 层；这里只做逐行输入与打印。

use opensay_app::CoachService;
use opensay_core::{Config, PracticeState};
use opensay_model::ChatMessage;
use std::io::{self, BufRead, Write};
use std::path::Path;

use crate::command::{self, CommandAction, CommandState};
use crate::configure;
use crate::terminal::{self, Tone};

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

fn print_out(out: Vec<(Tone, String)>) {
    for (tone, text) in out {
        match tone {
            Tone::Error => eprintln!("{text}"),
            _ => println!("{text}"),
        }
    }
}

pub async fn run(
    mut config: Config,
    service: CoachService,
    mut state: CommandState,
    config_file: &Path,
) -> io::Result<()> {
    loop {
        let snapshot = match service.snapshot().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("读取状态失败: {e}");
                return Ok(());
            }
        };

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
            let (action, out) = command::execute(
                cmd,
                &mut state,
                &service,
                &config,
                config_file,
                &snapshot,
            )
            .await;
            print_out(out);
            match action {
                CommandAction::Quit => break,
                CommandAction::Configure => match configure::run(&config, config_file) {
                    Some(new_config) => {
                        let thresholds = new_config.correction.thresholds;
                        if let Err(e) = service.set_thresholds(thresholds).await {
                            eprintln!("更新阈值失败: {e}");
                        } else {
                            config = new_config;
                            state.thresholds = thresholds;
                            println!("配置已更新，立即生效");
                        }
                    }
                    None => println!("配置已取消"),
                },
                CommandAction::PickSession => println!(
                    "当前模式不支持交互选择；请用 /sessions 查看后 /restore <id>"
                ),
                CommandAction::PickTheme => println!(
                    "当前主题: {}；使用 /theme dark|light|plain 切换",
                    terminal::theme().as_str()
                ),
                CommandAction::NewTurn { answer, submit_first } => {
                    if submit_first {
                        if let Err(e) = service.submit().await {
                            eprintln!("提交失败: {e}");
                            continue;
                        }
                    }
                    match service
                        .score_answer(&config, state.topic.clone(), answer.clone())
                        .await
                    {
                        Ok(scored) => {
                            state.last_answer = None;
                            finish_turn(&service, &config, &state.topic, &answer, scored).await;
                            continue;
                        }
                        Err(e) => eprintln!("打分失败: {e}"),
                    }
                }
                CommandAction::None => {}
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
        state.last_answer = Some(input.clone());

        match service
            .score_answer(&config, state.topic.clone(), input.clone())
            .await
        {
            Ok(scored) => {
                state.last_answer = None;
                finish_turn(&service, &config, &state.topic, &input, scored).await;
            }
            Err(e) => {
                eprintln!("打分失败: {e}");
                println!("可输入 /retry 重试，或 /reset 放弃本轮");
            }
        }
    }

    println!("已退出");
    Ok(())
}

async fn finish_turn(
    service: &CoachService,
    config: &Config,
    topic: &str,
    answer: &str,
    snapshot: opensay_core::MachineSnapshot,
) {
    if let Some(report) = &snapshot.last_report {
        let thresholds = config.correction.thresholds;
        for (_, line) in command::report_lines(report, &thresholds) {
            println!("{line}");
        }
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
