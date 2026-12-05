//! 斜杠命令：解析、元数据、展示格式与共享执行。
//!
//! 全屏/内联 REPL 与行模式共用这一层，避免两套命令语义漂移。
//! 这里不做终端渲染，只返回带语气的文本行。

use opensay_app::CoachService;
use opensay_core::{Config, MachineSnapshot, ScoreReport, Session, Thresholds, TurnRecord, Verdict};
use std::path::Path;

use crate::terminal::{self, Theme, Tone};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Quit,
    Topic(String),
    Sessions(usize),
    Restore(String),
    Resume,
    Theme(Option<String>),
    LowScore { below: Option<u8>, limit: usize },
    Reset,
    Retry,
    Status,
    Config,
    Configure,
    Init,
}

pub enum Parsed {
    Command(Command),
    Error(String),
}

pub struct CommandSpec {
    pub name: &'static str,
    pub args: &'static str,
    pub desc: &'static str,
    pub takes_args: bool,
}

pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "/help",
        args: "",
        desc: "显示帮助与快捷键",
        takes_args: false,
    },
    CommandSpec {
        name: "/quit",
        args: "",
        desc: "退出",
        takes_args: false,
    },
    CommandSpec {
        name: "/topic",
        args: "<话题>",
        desc: "新建会话并切换话题",
        takes_args: true,
    },
    CommandSpec {
        name: "/sessions",
        args: "[条数]",
        desc: "最近会话（默认 20）",
        takes_args: true,
    },
    CommandSpec {
        name: "/restore",
        args: "<会话 id>",
        desc: "恢复会话并继续最新一轮",
        takes_args: true,
    },
    CommandSpec {
        name: "/resume",
        args: "",
        desc: "交互选择并恢复最近会话",
        takes_args: false,
    },
    CommandSpec {
        name: "/low",
        args: "[分数] [条数]",
        desc: "错题本：低于分数的轮次",
        takes_args: true,
    },
    CommandSpec {
        name: "/retry",
        args: "",
        desc: "重跑上次失败的打分",
        takes_args: false,
    },
    CommandSpec {
        name: "/reset",
        args: "",
        desc: "重置当前一轮",
        takes_args: false,
    },
    CommandSpec {
        name: "/status",
        args: "",
        desc: "查看状态机快照",
        takes_args: false,
    },
    CommandSpec {
        name: "/config",
        args: "",
        desc: "查看当前配置",
        takes_args: false,
    },
    CommandSpec {
        name: "/configure",
        args: "",
        desc: "重新配置模型供应商",
        takes_args: false,
    },
    CommandSpec {
        name: "/init",
        args: "",
        desc: "重新运行初始化向导",
        takes_args: false,
    },
    CommandSpec {
        name: "/theme",
        args: "[dark|light|plain]",
        desc: "切换配色；省略参数时交互选择",
        takes_args: false,
    },
];

pub const DEFAULT_LIMIT: usize = 20;

pub type Out = Vec<(Tone, String)>;

/// 命令执行后需要 UI 做的额外动作。
pub enum CommandAction {
    None,
    Quit,
    Configure,
    PickSession,
    PickTheme,
    NewTurn { answer: String, submit_first: bool },
}

/// 命令执行期间可变的状态，由调用方持有。
pub struct CommandState {
    pub topic: String,
    pub last_answer: Option<String>,
    pub thresholds: Thresholds,
}

pub fn help_text() -> String {
    let mut out = String::from("斜杠命令\n");
    for spec in COMMANDS {
        let usage = if spec.args.is_empty() {
            spec.name.to_string()
        } else {
            format!("{} {}", spec.name, spec.args)
        };
        out.push_str(&format!("  {:<24} {}\n", usage, spec.desc));
    }
    out.push_str("\n快捷键\n  Enter 提交 · Ctrl+J 换行 · ↑↓ 历史/选择 · Tab 补全 · Esc 中断 · Ctrl+C 退出\n");
    out
}

pub fn help_lines() -> Out {
    help_text()
        .lines()
        .map(|l| (Tone::Plain, l.to_string()))
        .collect()
}

/// 解析一行输入。非斜杠输入返回 `None`，表示这是普通作答。
pub fn parse(input: &str) -> Option<Parsed> {
    let line = input.trim();
    if !line.starts_with('/') {
        return None;
    }
    let mut parts = line.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();

    let parsed = match cmd {
        "/help" | "/?" => Command::Help,
        "/quit" | "/exit" | "/q" => Command::Quit,
        "/topic" => {
            if rest.is_empty() {
                return Some(Parsed::Error("用法: /topic <话题>".to_string()));
            }
            Command::Topic(rest.to_string())
        }
        "/sessions" => match parse_limit(rest, DEFAULT_LIMIT) {
            Ok(limit) => Command::Sessions(limit),
            Err(msg) => return Some(Parsed::Error(msg)),
        },
        "/restore" => {
            if rest.is_empty() {
                return Some(Parsed::Error("用法: /restore <会话 id>".to_string()));
            }
            Command::Restore(rest.to_string())
        }
        "/resume" => Command::Resume,
        "/theme" => Command::Theme(if rest.is_empty() {
            None
        } else {
            Some(rest.to_string())
        }),
        "/low" => {
            let mut it = rest.split_whitespace();
            let below = match it.next() {
                None => None,
                Some(v) => match v.parse::<u8>() {
                    Ok(n) => Some(n),
                    Err(_) => {
                        return Some(Parsed::Error(
                            "用法: /low [低于分数] [条数]".to_string(),
                        ))
                    }
                },
            };
            let limit = match it.next() {
                None => DEFAULT_LIMIT,
                Some(v) => match v.parse::<usize>() {
                    Ok(n) if n > 0 => n,
                    _ => {
                        return Some(Parsed::Error(
                            "用法: /low [低于分数] [条数]".to_string(),
                        ))
                    }
                },
            };
            Command::LowScore { below, limit }
        }
        "/reset" => Command::Reset,
        "/retry" => Command::Retry,
        "/status" => Command::Status,
        "/config" => Command::Config,
        "/configure" => Command::Configure,
        "/init" => Command::Init,
        other => {
            return Some(Parsed::Error(format!(
                "未知命令: {other}（输入 /help 查看全部命令）"
            )))
        }
    };
    Some(Parsed::Command(parsed))
}

fn parse_limit(rest: &str, default: usize) -> Result<usize, String> {
    if rest.is_empty() {
        return Ok(default);
    }
    match rest.parse::<usize>() {
        Ok(n) if n > 0 => Ok(n),
        _ => Err("用法: /sessions [条数]".to_string()),
    }
}

/// 执行命令。返回展示文本与需要 UI 继续处理的动作。
pub async fn execute(
    cmd: Command,
    state: &mut CommandState,
    service: &CoachService,
    config: &Config,
    config_path: &Path,
    snapshot: &MachineSnapshot,
) -> (CommandAction, Out) {
    let mut out: Out = Vec::new();
    let mut action = CommandAction::None;

    match cmd {
        Command::Help => out.extend(help_lines()),
        Command::Quit => action = CommandAction::Quit,
        Command::Topic(new_topic) => match service.start_session(config, new_topic.clone()).await {
            Ok(session) => {
                state.topic = new_topic;
                state.last_answer = None;
                out.push((
                    Tone::Plain,
                    format!("会话 {} 已开始 · 话题「{}」", session.id, session.topic),
                ));
            }
            Err(e) => out.push((Tone::Error, format!("开始会话失败: {e}"))),
        },
        Command::Sessions(limit) => match service.list_sessions(limit).await {
            Ok(list) => out.extend(session_lines(&list)),
            Err(e) => out.push((Tone::Error, format!("查询失败: {e}"))),
        },
        Command::Restore(id) => match service.restore(id.clone()).await {
            Ok(restored) => {
                if let Ok(list) = service.list_sessions(1000).await {
                    if let Some(s) = list.into_iter().find(|s| s.id == id) {
                        state.topic = s.topic;
                    }
                }
                state.last_answer = None;
                out.push((
                    Tone::Plain,
                    format!(
                        "已恢复会话 {} · 状态 {} · 话题「{}」",
                        id,
                        restored.state.as_str(),
                        state.topic
                    ),
                ));
            }
            Err(e) => out.push((Tone::Error, format!("恢复失败: {e}"))),
        },
        Command::LowScore { below, limit } => {
            let below = below.unwrap_or(state.thresholds.confirm_score);
            match service.low_score_turns(below, limit).await {
                Ok(list) => {
                    out.push((Tone::Plain, format!("错题本（低于 {} 分）", below)));
                    out.extend(low_turn_lines(&list));
                }
                Err(e) => out.push((Tone::Error, format!("查询失败: {e}"))),
            }
        }
        Command::Reset => match service.reset().await {
            Ok(reset) => {
                state.last_answer = None;
                out.push((Tone::Plain, format!("已重置 · 状态 {}", reset.state.as_str())));
            }
            Err(e) => out.push((Tone::Error, format!("重置失败: {e}"))),
        },
        Command::Retry => {
            if let Some(answer) = state.last_answer.clone() {
                if snapshot.state == opensay_core::PracticeState::AwaitingScore {
                    action = CommandAction::NewTurn {
                        answer,
                        submit_first: false,
                    };
                } else {
                    out.push((Tone::Dim, "当前状态无需重试".to_string()));
                }
            } else {
                out.push((Tone::Dim, "没有可重试的打分".to_string()));
            }
        }
        Command::Status => out.extend(status_lines(snapshot, &state.thresholds)),
        Command::Config => {
            for line in crate::configure::summary(config, config_path).lines() {
                out.push((Tone::Plain, line.to_string()));
            }
        }
        Command::Resume => action = CommandAction::PickSession,
        Command::Theme(name) => match name.as_deref().map(str::trim) {
            None | Some("") => action = CommandAction::PickTheme,
            Some(text) => match Theme::parse(text) {
                Some(theme) => {
                    terminal::set_theme(theme);
                    let saved = terminal::save_theme(config_path, theme);
                    out.push((
                        Tone::Plain,
                        format!("主题已切换为 {}", theme.as_str()),
                    ));
                    if let Err(e) = saved {
                        out.push((Tone::Dim, format!("主题保存失败: {e}")));
                    }
                }
                None => out.push((
                    Tone::Error,
                    "用法: /theme [dark|light|plain]".to_string(),
                )),
            },
        },
        Command::Configure | Command::Init => action = CommandAction::Configure,
    }

    (action, out)
}

pub fn session_lines(list: &[Session]) -> Out {
    if list.is_empty() {
        return vec![(Tone::Dim, "（暂无会话）".to_string())];
    }
    list.iter()
        .map(|s| {
            (
                Tone::Plain,
                format!("  {}  {}  {}", s.id, s.topic, s.started_at),
            )
        })
        .collect()
}

pub fn low_turn_lines(list: &[TurnRecord]) -> Out {
    if list.is_empty() {
        return vec![(Tone::Dim, "（暂无低分记录）".to_string())];
    }
    list.iter()
        .map(|t| {
            (
                Tone::Plain,
                format!(
                    "  {}  #{}  {}  {}",
                    t.id,
                    t.ordinal,
                    t.state.as_str(),
                    t.prompt
                ),
            )
        })
        .collect()
}

pub fn status_lines(snapshot: &MachineSnapshot, thresholds: &Thresholds) -> Out {
    let mut out = vec![(
        Tone::Plain,
        format!(
            "状态 {} · 尝试 {}/{} · 剩余 {} 次",
            snapshot.state.as_str(),
            snapshot.attempts,
            snapshot.max_attempts,
            snapshot.attempts_remaining
        ),
    )];
    match &snapshot.last_report {
        Some(report) => out.extend(report_lines(report, thresholds)),
        None => out.push((Tone::Dim, "最近分数 —".to_string())),
    }
    out
}

pub fn report_lines(report: &ScoreReport, thresholds: &Thresholds) -> Out {
    let mut out = vec![(
        Tone::Plain,
        format!(
            "打分结果 · 总分 {} · {}",
            report.total,
            verdict_text(report.verdict(thresholds))
        ),
    )];
    for d in &report.dimensions {
        out.push((
            Tone::Plain,
            format!("  {:<12} {:>3}  (权重 {:.2})", d.name, d.score, d.weight),
        ));
        if let Some(c) = &d.comment {
            out.push((Tone::Dim, format!("              {c}")));
        }
    }
    for c in &report.comments {
        out.push((Tone::Dim, format!("  · {c}")));
    }
    out
}

pub fn verdict_text(v: Verdict) -> &'static str {
    match v {
        Verdict::NeedsCorrection => "需修改",
        Verdict::Confirmed => "通过",
        Verdict::AutoPassed => "自动放行",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_answer_is_not_a_command() {
        assert!(parse("hello world").is_none());
    }

    #[test]
    fn parses_commands_with_arguments() {
        assert!(matches!(
            parse("/topic Describe your weekend"),
            Some(Parsed::Command(Command::Topic(t))) if t == "Describe your weekend"
        ));
        assert!(matches!(
            parse("/sessions 5"),
            Some(Parsed::Command(Command::Sessions(5)))
        ));
        assert!(matches!(
            parse("/low 80 10"),
            Some(Parsed::Command(Command::LowScore {
                below: Some(80),
                limit: 10
            }))
        ));
        assert!(matches!(
            parse("/low"),
            Some(Parsed::Command(Command::LowScore {
                below: None,
                limit: DEFAULT_LIMIT
            }))
        ));
        assert!(matches!(
            parse("/resume"),
            Some(Parsed::Command(Command::Resume))
        ));
        assert!(matches!(
            parse("/theme"),
            Some(Parsed::Command(Command::Theme(None)))
        ));
        assert!(matches!(
            parse("/theme light"),
            Some(Parsed::Command(Command::Theme(Some(t)))) if t == "light"
        ));
    }

    #[test]
    fn aliases_and_errors() {
        assert!(matches!(
            parse("/q"),
            Some(Parsed::Command(Command::Quit))
        ));
        assert!(matches!(
            parse("/?"),
            Some(Parsed::Command(Command::Help))
        ));
        assert!(matches!(parse("/topic"), Some(Parsed::Error(_))));
        assert!(matches!(parse("/bogus"), Some(Parsed::Error(_))));
        assert!(matches!(parse("/sessions 0"), Some(Parsed::Error(_))));
    }
}
