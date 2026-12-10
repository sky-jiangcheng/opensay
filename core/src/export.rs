//! 会话导出：把一份历史渲染成 Markdown 或 JSON。
//!
//! 纯函数、不碰文件系统：调用方拿到 [`SessionExport`] 后自行决定写盘或下载。

use crate::scoring::Verdict;
use crate::session::{MessageRecord, ScoreRecord, Session, SessionHistory, SessionMode};
use serde::{Deserialize, Serialize};

/// 导出的结果：推荐文件名 + 完整内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionExport {
    pub filename: String,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    Json,
}

impl ExportFormat {
    /// 解析前端传入的格式串，兼容 `md` 简写。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "markdown" | "md" => Some(ExportFormat::Markdown),
            "json" => Some(ExportFormat::Json),
            _ => None,
        }
    }
}

/// 按格式导出会话。格式非法时返回错误文案，便于透传到前端。
pub fn export_session(
    session: &Session,
    history: &SessionHistory,
    format: ExportFormat,
) -> Result<SessionExport, String> {
    match format {
        ExportFormat::Markdown => Ok(SessionExport {
            filename: format!("{}.md", safe_name(&session.topic)),
            content: session_markdown(session, history),
        }),
        ExportFormat::Json => Ok(SessionExport {
            filename: format!("{}.json", safe_name(&session.topic)),
            content: session_json(session, history)?,
        }),
    }
}

/// 渲染 Markdown：会话信息 → 每轮打分 → 每轮对话。
pub fn session_markdown(session: &Session, history: &SessionHistory) -> String {
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", session.topic));
    if session.mode == SessionMode::Writing {
        let mut paragraphs: Vec<&MessageRecord> = history
            .messages
            .iter()
            .filter(|m| m.role == "polished")
            .collect();
        paragraphs.sort_by_key(|m| m.created_at);
        if paragraphs.is_empty() {
            out.push_str("_No adopted paragraph yet._\n");
            return out;
        }
        for paragraph in paragraphs {
            out.push_str(paragraph.content.trim());
            out.push_str("\n\n");
        }
        return out;
    }
    out.push_str(&format!("- 会话 ID：`{}`\n", session.id));
    out.push_str(&format!("- 开始时间：{}\n", fmt_time(session.started_at)));
    out.push_str(&format!("- 轮次：{}\n", history.turns.len()));
    out.push_str(&format!("- 打分次数：{}\n\n", history.scores.len()));

    if history.turns.is_empty() {
        out.push_str("_这个会话还没有练习记录。_\n");
        return out;
    }

    for turn in &history.turns {
        out.push_str(&format!("---\n\n## 第 {} 轮\n\n", turn.ordinal));
        if !turn.prompt.trim().is_empty() {
            out.push_str(&format!("题目：{}\n\n", turn.prompt));
        }

        let mut scores: Vec<&ScoreRecord> = history
            .scores
            .iter()
            .filter(|s| s.turn_id == turn.id)
            .collect();
        scores.sort_by_key(|s| s.attempt);
        for score in scores {
            out.push_str(&format!(
                "### 第 {} 次 · {} 分 · {}\n\n",
                score.attempt,
                score.total,
                verdict_label(score.verdict)
            ));
            for dim in &score.dimensions {
                out.push_str(&format!(
                    "- {}：{} 分（权重 {}）",
                    dim.name, dim.score, dim.weight
                ));
                if let Some(comment) = &dim.comment {
                    if !comment.trim().is_empty() {
                        out.push_str(&format!(" — {}", comment));
                    }
                }
                out.push('\n');
            }
            out.push('\n');
        }

        let mut messages: Vec<&MessageRecord> = history
            .messages
            .iter()
            .filter(|m| m.turn_id == turn.id)
            .collect();
        messages.sort_by_key(|m| m.created_at);
        for message in messages {
            out.push_str(&format!(
                "**{}**：{}\n\n",
                role_label(&message.role),
                message.content
            ));
        }
    }

    out
}

/// 渲染 JSON：结构与 [`Session`] / [`SessionHistory`] 的 serde 表示一致。
pub fn session_json(session: &Session, history: &SessionHistory) -> Result<String, String> {
    let payload = serde_json::json!({
        "session": session,
        "turns": history.turns,
        "messages": history.messages,
        "scores": history.scores,
    });
    serde_json::to_string_pretty(&payload).map_err(|e| format!("会话导出失败: {e}"))
}

fn verdict_label(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::NeedsCorrection => "需要修改",
        Verdict::Confirmed => "达标确认",
        Verdict::AutoPassed => "自动放行",
    }
}

fn role_label(role: &str) -> &str {
    match role {
        "user" => "你",
        "assistant" => "老师",
        // 中文提示助手小译：陪练里额外出现的那个说中文的角色。
        crate::roles::HINT_ROLE => "小译",
        // 翻译模式下贴在用户气泡下的译文：它是「你那句话」的另一种语言版本，
        // 不是对方说的话，导出时必须分开标注。
        "translation" => "你的译文",
        other => other,
    }
}

/// 文件名只保留字母、数字、连字符与下划线，避免路径穿越。
fn safe_name(topic: &str) -> String {
    let cleaned: String = topic
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    let base = if trimmed.is_empty() {
        "session"
    } else {
        trimmed
    };
    base.chars().take(48).collect()
}

/// Unix 毫秒 → `YYYY-MM-DD HH:MM UTC`，避免引入额外日期依赖。
fn fmt_time(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Howard Hinnant 的 days → civil 算法。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::DimensionScore;
    use crate::session::TurnRecord;
    use crate::state::PracticeState;

    fn session() -> Session {
        Session {
            id: "ses_1".to_string(),
            topic: "Describe your hometown".to_string(),
            config_version: "1.0.0".to_string(),
            started_at: 1_735_732_800_000,
            pinned: false,
            role: None,
            mode: crate::session::SessionMode::Coach,
            target_language: crate::Language::En,
            ui_language: crate::UiLanguage::ZhCn,
            last_score: None,
        }
    }

    fn turn() -> TurnRecord {
        TurnRecord {
            id: "trn_1".to_string(),
            session_id: "ses_1".to_string(),
            ordinal: 1,
            prompt: "Part 1".to_string(),
            state: PracticeState::TurnComplete,
            attempts: 1,
            created_at: 1_735_732_801_000,
        }
    }

    fn history() -> SessionHistory {
        SessionHistory {
            turns: vec![turn()],
            messages: vec![
                MessageRecord {
                    id: "msg_1".to_string(),
                    turn_id: "trn_1".to_string(),
                    role: "user".to_string(),
                    content: "My hometown is a small city.".to_string(),
                    created_at: 1_735_732_802_000,
                },
                MessageRecord {
                    id: "msg_2".to_string(),
                    turn_id: "trn_1".to_string(),
                    role: "assistant".to_string(),
                    content: "Nice, tell me more.".to_string(),
                    created_at: 1_735_732_803_000,
                },
            ],
            scores: vec![ScoreRecord {
                id: "scr_1".to_string(),
                turn_id: "trn_1".to_string(),
                attempt: 1,
                total: 60,
                verdict: Verdict::NeedsCorrection,
                dimensions: vec![DimensionScore {
                    name: "语法".to_string(),
                    score: 60,
                    weight: 0.3,
                    comment: Some("注意时态".to_string()),
                }],
                model_id: "qwen2.5:7b".to_string(),
                created_at: 1_735_732_802_500,
                upgrade: None,
                alternatives: vec![],
            }],
        }
    }

    #[test]
    fn markdown_contains_topic_messages_and_scores() {
        let md = session_markdown(&session(), &history());
        assert!(md.contains("# Describe your hometown"));
        assert!(md.contains("## 第 1 轮"));
        assert!(md.contains("My hometown is a small city."));
        assert!(md.contains("Nice, tell me more."));
        assert!(md.contains("60 分 · 需要修改"));
        assert!(md.contains("语法：60 分"));
        assert!(md.contains("注意时态"));
        assert!(md.contains("2025-01-01"));
    }

    #[test]
    fn empty_history_is_still_valid_markdown() {
        let md = session_markdown(
            &session(),
            &SessionHistory {
                turns: vec![],
                messages: vec![],
                scores: vec![],
            },
        );
        assert!(md.contains("Describe your hometown"));
        assert!(md.contains("还没有练习记录"));
    }

    #[test]
    fn writing_export_only_keeps_adopted_paragraphs() {
        let mut article = session();
        article.mode = SessionMode::Writing;
        let mut article_history = history();
        article_history.messages[0].role = "user".to_string();
        article_history.messages[1].role = "polished".to_string();
        article_history.messages[1].content =
            "My hometown is a quiet city by the river.".to_string();

        let md = session_markdown(&article, &article_history);
        assert!(md.contains("# Describe your hometown"));
        assert!(md.contains("My hometown is a quiet city by the river."));
        assert!(!md.contains("会话 ID"));
        assert!(!md.contains("Nice, tell me more."));
        assert!(!md.contains("60 分"));
    }

    #[test]
    fn json_round_trips_into_value() {
        let text = session_json(&session(), &history()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["session"]["id"], "ses_1");
        assert_eq!(value["turns"][0]["ordinal"], 1);
        assert_eq!(value["messages"].as_array().unwrap().len(), 2);
        assert_eq!(value["scores"][0]["total"], 60);
    }

    #[test]
    fn translation_lines_are_labelled_separately() {
        // 翻译模式下一条用户消息后面跟着它的译文：导出时要能看出
        // 「这句是我说的」和「这是我的译文」，而不是两轮对话。
        let mut h = history();
        h.messages.push(MessageRecord {
            id: "msg_3".to_string(),
            turn_id: "trn_1".to_string(),
            role: "translation".to_string(),
            content: "My hometown is a small city.".to_string(),
            created_at: 1_735_732_804_000,
        });
        let md = session_markdown(&session(), &h);
        assert!(md.contains("**你的译文**：My hometown is a small city."));
        assert!(md.contains("**你**：My hometown is a small city."));
    }

    #[test]
    fn filenames_are_safe_and_have_extension() {
        let md = export_session(&session(), &history(), ExportFormat::Markdown).unwrap();
        assert_eq!(md.filename, "Describe_your_hometown.md");
        let json = export_session(&session(), &history(), ExportFormat::Json).unwrap();
        assert_eq!(json.filename, "Describe_your_hometown.json");
        assert_eq!(ExportFormat::parse("md"), Some(ExportFormat::Markdown));
        assert_eq!(ExportFormat::parse("JSON"), Some(ExportFormat::Json));
        assert_eq!(ExportFormat::parse("pdf"), None);
    }
}
