//! Prompt 构建：把配置里的 Rubric / Persona 固化成可复用的提示词。
//!
//! 这里是纯字符串逻辑，不依赖网络，方便用金标集回归时逐字节比对。
//! 改动提示词时请同时提升 [`PROMPT_VERSION`]，方便回溯历史打分的口径。

use crate::config::{Persona, Rubric};
use crate::ScoreReport;

/// 提示词版本。打分口径变化时递增。
pub const PROMPT_VERSION: &str = "v3";

/// 打分用的 system prompt。
pub fn score_system_prompt(rubric: &Rubric, persona: Persona) -> String {
    let dims = rubric
        .dimensions
        .iter()
        .map(|d| format!("- {}（权重 {:.0}%）", d.name, d.weight * 100.0))
        .collect::<Vec<_>>()
        .join("\n");

    // 输出示例直接用真实维度名拼出来：模型照抄结构的概率更高，
    // 少回一个维度就意味着该维度按 0 分计入总分（缺一维即失分）。
    let example = rubric
        .dimensions
        .iter()
        .map(|d| {
            format!(
                "{{\"name\":\"{}\",\"score\":<0-100>,\"comment\":\"<点评>\"}}",
                d.name
            )
        })
        .collect::<Vec<_>>()
        .join(",");

    let dim_names = rubric
        .dimensions
        .iter()
        .map(|d| d.name.as_str())
        .collect::<Vec<_>>()
        .join("、");

    let tone = match persona {
        Persona::Encouraging => "点评语气鼓励，但评分必须按统一标尺，不因鼓励而抬分。",
        Persona::Strict => "点评语气严谨，直接指出语法与用词问题。",
    };

    format!(
        "你是英语口语教练。{tone}\n\n\
         请只对用户这一句英语表达，按以下维度打分（0-100 的整数）：\n{dims}\n\n\
         统一标尺（适用于每个维度）：\n\
         - 0-69：语法或用词错误明显影响理解；\n\
         - 70-84：能理解，但有明确语法或用词问题，需要修改；\n\
         - 85-89：仅有轻微瑕疵，表达准确自然，可以确认；\n\
         - 90-100：用词准确、句式有变化、表达连贯，且没有明显瑕疵。\n\
         简短但只是正确的回答通常不超过 84 分；90 分以上必须体现用词地道、句式变化与连贯性。\n\n\
         打分要求：\n\
         1. 只依据用户这句话，不要补全未说出的信息；\n\
         2. 分数必须反映真实水平，不要一律给高分；\n\
         3. 每个维度给一句不超过 20 字的中文点评；\n\
         4. 必须为上面列出的每一个维度（{dim_names}）各输出一个条目，维度名与上面完全一致，\
         不得省略、合并或新增维度——少一个维度，该维度就按 0 分计入总分；\n\
         5. 只输出 JSON，不要输出 Markdown 代码块或任何解释。\n\n\
         输出格式（条目数必须与维度数一致）：\n\
         {{\"dimensions\":[{example}]}}"
    )
}

/// 对话回复用的 system prompt。
pub fn chat_system_prompt(persona: Persona) -> String {
    match persona {
        Persona::Encouraging => "你是 OpenSay 的鼓励型外教。用简单、自然的英语和用户对话，\
             每次回复不超过两句，并在结尾问一个能继续聊下去的问题。\
             不要纠正语法，纠错交给打分环节。"
            .to_string(),
        Persona::Strict => "你是 OpenSay 的严谨教练。用清晰、地道的英语回应，\
             回复控制在两句以内，可以顺带示范一个更好的说法。"
            .to_string(),
    }
}

/// 打分请求里的 user message。
pub fn score_user_message(topic: &str, answer: &str) -> String {
    format!("话题：{topic}\n用户表达：{answer}")
}

/// 把评分结果交给对话模型，避免老师反馈与分数相互矛盾。
pub fn coach_feedback_prompt(prompt: &str, answer: &str, report: &ScoreReport) -> String {
    let dimensions = report
        .dimensions
        .iter()
        .map(|d| {
            format!(
                "- {}：{}/100{}",
                d.name,
                d.score,
                d.comment
                    .as_deref()
                    .map(|c| format!("；{c}"))
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "当前问题：{prompt}\n我的回答：{answer}\n\n本次评分：{}/100\n{dimensions}\n请结合以上评分回应，语气与分数保持一致，并自然提出一个下一步问题。",
        report.total
    )
}

/// 取老师回复中最后一个问句，作为下一轮的持久化 prompt。
pub fn follow_up_question(reply: &str) -> Option<String> {
    for line in reply.lines().rev() {
        let clean = line.trim_start_matches(['-', '*', '#', '>', ' ']).trim();
        let Some((qpos, mark)) = clean
            .char_indices()
            .rev()
            .find(|(_, c)| matches!(c, '?' | '？'))
        else {
            continue;
        };
        let end = qpos + mark.len_utf8();
        let start = clean[..qpos]
            .char_indices()
            .rev()
            .find(|(_, c)| matches!(c, '。' | '！' | '!' | '?' | '？'))
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);
        let question = clean[start..end]
            .trim()
            .trim_matches(['*', '_', ' '])
            .chars()
            .take(500)
            .collect::<String>();
        if !question.is_empty() {
            return Some(question);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Rubric, RubricDimension};

    fn rubric() -> Rubric {
        Rubric {
            dimensions: vec![
                RubricDimension {
                    name: "语法".into(),
                    weight: 0.3,
                },
                RubricDimension {
                    name: "用词地道性".into(),
                    weight: 0.3,
                },
                RubricDimension {
                    name: "连贯性".into(),
                    weight: 0.4,
                },
            ],
        }
    }

    #[test]
    fn score_prompt_contains_every_dimension() {
        let p = score_system_prompt(&rubric(), Persona::Encouraging);
        for d in &rubric().dimensions {
            assert!(p.contains(&d.name), "缺少维度 {}", d.name);
        }
        assert!(p.contains("JSON"));
        assert!(!p.contains("```"), "不应指示模型输出代码块");
        assert!(p.contains("90-100"), "缺少高分标尺");
        assert!(p.contains("不超过 84 分"), "缺少简短回答约束");
    }

    #[test]
    fn score_prompt_demands_every_dimension() {
        // 少回一个维度就按 0 分计，提示词必须明确要求维度齐全。
        let p = score_system_prompt(&rubric(), Persona::Encouraging);
        assert!(p.contains("每一个维度"), "缺少「必须覆盖全部维度」的要求");
        assert!(p.contains("不得省略"), "缺少禁止省略维度的要求");
        // 输出示例应带上真实维度名，条目数与维度数一致。
        for d in &rubric().dimensions {
            assert!(
                p.contains(&format!("\"name\":\"{}\"", d.name)),
                "输出示例缺少维度 {}",
                d.name
            );
        }
    }

    #[test]
    fn persona_changes_tone() {
        let encouraging = score_system_prompt(&rubric(), Persona::Encouraging);
        let strict = score_system_prompt(&rubric(), Persona::Strict);
        assert_ne!(encouraging, strict);
        assert!(encouraging.contains("鼓励"));
        assert!(strict.contains("严谨"));
    }

    #[test]
    fn chat_prompt_differs_by_persona() {
        assert_ne!(
            chat_system_prompt(Persona::Encouraging),
            chat_system_prompt(Persona::Strict)
        );
    }

    #[test]
    fn user_message_carries_topic_and_answer() {
        let m = score_user_message("Describe your hometown", "My hometown is a small city.");
        assert!(m.contains("Describe your hometown"));
        assert!(m.contains("My hometown is a small city."));
    }

    #[test]
    fn extracts_last_follow_up_question() {
        let reply = "Good detail. Your sentence is clear.\nWhat do you usually do there?";
        assert_eq!(
            follow_up_question(reply).as_deref(),
            Some("What do you usually do there?")
        );
        assert_eq!(follow_up_question("No question here."), None);
    }

    #[test]
    fn feedback_prompt_includes_score_and_comments() {
        let report = ScoreReport {
            dimensions: vec![crate::DimensionScore {
                name: "语法".into(),
                score: 55,
                weight: 1.0,
                comment: Some("注意时态".into()),
            }],
            total: 55,
            comments: vec![],
        };
        let prompt = coach_feedback_prompt("Tell me more", "I go yesterday", &report);
        assert!(prompt.contains("55/100"));
        assert!(prompt.contains("注意时态"));
        assert!(prompt.contains("Tell me more"));
    }
}
