//! 斜杠命令：全屏 TUI 与轻量行模式共用同一套解析、帮助与展示格式。
//!
//! 这里只做「文本 → 命令」与「数据 → 文本」，不调用服务、不碰输入输出，
//! 保证两个界面看到相同的命令语义。

use opensay_core::{MachineSnapshot, Session, Thresholds, TurnRecord};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Quit,
    /// 新建会话并切换话题。
    Topic(String),
    /// 最近会话列表。
    Sessions(usize),
    /// 恢复某个会话的最新一轮。
    Restore(String),
    /// 错题本；`below` 省略时用当前确认线。
    LowScore {
        below: Option<u8>,
        limit: usize,
    },
    /// 重置当前一轮。
    Reset,
    /// 重新执行上次失败的打分。
    Retry,
    /// 查看状态机快照。
    Status,
    /// 查看当前配置概览。
    Config,
    /// 进入交互式配置向导。
    Configure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    Command(Command),
    /// 是斜杠输入但参数不合法，携带给用户看的提示。
    Error(String),
}

pub const DEFAULT_LIMIT: usize = 20;

pub const COMMAND_HELP: &str = "\
斜杠命令:
  /topic <话题>       新建会话并切换话题
  /sessions [条数]    最近会话（默认 20）
  /restore <会话 id>  恢复会话并继续最新一轮
  /low [分数] [条数]  错题本：低于分数的轮次（默认确认线）
  /retry              重新执行上次失败的打分
  /reset              重置当前一轮
  /status             查看状态机快照
  /config             查看当前配置概览
  /configure          重新配置模型供应商
  /help, /?           显示本帮助
  /quit, /exit, /q    退出
";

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
        "/low" => {
            let mut it = rest.split_whitespace();
            let below = match it.next() {
                None => None,
                Some(v) => match v.parse::<u8>() {
                    Ok(n) => Some(n),
                    Err(_) => {
                        return Some(Parsed::Error("用法: /low [低于分数] [条数]".to_string()))
                    }
                },
            };
            let limit = match it.next() {
                None => DEFAULT_LIMIT,
                Some(v) => match v.parse::<usize>() {
                    Ok(n) if n > 0 => n,
                    _ => return Some(Parsed::Error("用法: /low [低于分数] [条数]".to_string())),
                },
            };
            Command::LowScore { below, limit }
        }
        "/reset" => Command::Reset,
        "/retry" => Command::Retry,
        "/status" => Command::Status,
        "/config" => Command::Config,
        "/configure" => Command::Configure,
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

pub fn session_lines(list: &[Session]) -> Vec<String> {
    if list.is_empty() {
        return vec!["（暂无会话）".to_string()];
    }
    list.iter()
        .map(|s| format!("  {}  {}  {}", s.id, s.topic, s.started_at))
        .collect()
}

pub fn low_turn_lines(list: &[TurnRecord]) -> Vec<String> {
    if list.is_empty() {
        return vec!["（暂无低分记录）".to_string()];
    }
    list.iter()
        .map(|t| {
            format!(
                "  {}  #{}  {}  {}",
                t.id,
                t.ordinal,
                t.state.as_str(),
                t.prompt
            )
        })
        .collect()
}

pub fn status_lines(snapshot: &MachineSnapshot, thresholds: &Thresholds) -> Vec<String> {
    let mut lines = vec![format!(
        "状态 {} · 尝试 {}/{} · 剩余 {} 次",
        snapshot.state.as_str(),
        snapshot.attempts,
        snapshot.max_attempts,
        snapshot.attempts_remaining
    )];
    match &snapshot.last_report {
        Some(report) => {
            lines.push(format!(
                "最近分数 {} · 判定 {:?}",
                report.total,
                report.verdict(thresholds)
            ));
            for d in &report.dimensions {
                lines.push(format!(
                    "  {:<12} {:>3}  (权重 {:.2})",
                    d.name, d.score, d.weight
                ));
            }
        }
        None => lines.push("最近分数 —".to_string()),
    }
    lines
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
        assert_eq!(
            parse("/topic Describe your weekend"),
            Some(Parsed::Command(Command::Topic(
                "Describe your weekend".to_string()
            )))
        );
        assert_eq!(
            parse("/sessions 5"),
            Some(Parsed::Command(Command::Sessions(5)))
        );
        assert_eq!(
            parse("/low 80 10"),
            Some(Parsed::Command(Command::LowScore {
                below: Some(80),
                limit: 10
            }))
        );
        assert_eq!(
            parse("/low"),
            Some(Parsed::Command(Command::LowScore {
                below: None,
                limit: DEFAULT_LIMIT
            }))
        );
    }

    #[test]
    fn aliases_and_errors() {
        assert_eq!(parse("/q"), Some(Parsed::Command(Command::Quit)));
        assert_eq!(parse("/?"), Some(Parsed::Command(Command::Help)));
        assert!(matches!(parse("/topic"), Some(Parsed::Error(_))));
        assert!(matches!(parse("/bogus"), Some(Parsed::Error(_))));
        assert!(matches!(parse("/sessions 0"), Some(Parsed::Error(_))));
    }
}
