//! Prompt 构建：把配置里的 Rubric / Persona 固化成可复用的提示词。
//!
//! 这里是纯字符串逻辑，不依赖网络，方便用金标集回归时逐字节比对。
//! 改动提示词时请同时提升 [`PROMPT_VERSION`]，方便回溯历史打分的口径。

use crate::config::{Persona, Rubric};

/// 提示词版本。打分口径变化时递增。
pub const PROMPT_VERSION: &str = "v1";

/// 打分用的 system prompt。
pub fn score_system_prompt(rubric: &Rubric, persona: Persona) -> String {
    let dims = rubric
        .dimensions
        .iter()
        .map(|d| format!("- {}（权重 {:.0}%）", d.name, d.weight * 100.0))
        .collect::<Vec<_>>()
        .join("\n");

    let style = match persona {
        Persona::Encouraging => {
            "你是鼓励型外教：先肯定用户表达中做对的地方，再指出最影响理解的一处问题。"
        }
        Persona::Strict => {
            "你是严谨的纠错老师：直接指出语法与用词问题，并给出可替换的更地道表达。"
        }
    };

    format!(
        "你是英语口语教练。{style}\n\n\
         请只对用户这一句英语表达，按以下维度打分（0-100 的整数）：\n{dims}\n\n\
         打分要求：\n\
         1. 分数必须反映真实水平，不要一律给高分；\n\
         2. 每个维度给一句不超过 20 字的中文点评；\n\
         3. 只输出 JSON，不要输出 Markdown 代码块或任何解释。\n\n\
         输出格式：\n\
         {{\"dimensions\":[{{\"name\":\"<维度名>\",\"score\":<0-100>,\"comment\":\"<点评>\"}}]}}"
    )
}

/// 对话回复用的 system prompt。
pub fn chat_system_prompt(persona: Persona) -> String {
    match persona {
        Persona::Encouraging => {
            "你是 OpenSay 的鼓励型外教。用简单、自然的英语和用户对话，\
             每次回复不超过两句，并在结尾问一个能继续聊下去的问题。\
             不要纠正语法，纠错交给打分环节。"
                .to_string()
        }
        Persona::Strict => {
            "你是 OpenSay 的严谨教练。用清晰、地道的英语回应，\
             回复控制在两句以内，可以顺带示范一个更好的说法。"
                .to_string()
        }
    }
}

/// 打分请求里的 user message。
pub fn score_user_message(topic: &str, answer: &str) -> String {
    format!("话题：{topic}\n用户表达：{answer}")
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
}
