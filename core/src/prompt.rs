//! Prompt 构建：把配置里的 Rubric / Persona 固化成可复用的提示词。
//!
//! 这里是纯字符串逻辑，不依赖网络，方便用金标集回归时逐字节比对。
//! 改动提示词时请同时提升 [`PROMPT_VERSION`]，方便回溯历史打分的口径。

use crate::config::{Persona, Rubric};
use crate::roles::RoleId;
use crate::ScoreReport;

/// 提示词版本。打分口径变化时递增。
pub const PROMPT_VERSION: &str = "v6";

/// 对话时的语言硬约束：对方角色只讲英语。
///
/// 陪练的意义在于「用英语说话」——对方角色一说中文，
/// 这一轮就变成了看中文聊天，练习全废。
pub const ENGLISH_ONLY_RULE: &str = "Always reply in English. Never use Chinese characters or any \
     other language, even if the learner writes in Chinese.";

/// 模型说成中文时，重试时补的一句。
pub const ENGLISH_RETRY_HINT: &str =
    "Your previous reply was in Chinese. Please answer again, in English only.";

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
         5. 先在心里完成判断，最后**只输出一个 JSON 对象**：不要输出 Markdown 代码块、\
         不要写开场白、不要输出思考过程或额外说明。\n\n\
         另外给出「升级表达」：\n\
         6. upgrade：把用户这一句改写成更地道、更自然的英语——保留原意，但用更准确的词汇\
         与更自然的句式，语法必须完全正确，能直接照着用；\n\
         7. alternatives：再给 1-2 个不同风格的备选说法（如更口语 / 更正式 / 更高级），\
         同样是能直接用的完整句子。\n\n\
         输出格式（条目数必须与维度数一致）：\n\
         {{\"dimensions\":[{example}],\"upgrade\":\"<更地道的一句话>\",\"alternatives\":[\"<备选1>\",\"<备选2>\"]}}"
    )
}

/// 查词用的 system prompt。
///
/// 要求的是「词典条目」而不是「打分」：中文释义、音标、词性、例句、用法提示，
/// 一条 JSON 返回，模型少写字段也不至于让整次查词失败（缺字段在前端留空即可）。
pub fn define_word_prompt() -> String {
    "你是面向中文母语者的英汉词典。用户会给出一个英文单词或短语，请给出它的词典条目。\n\
     要求：\n\
     1. meaning 用中文写释义；有多个常见义项时用「；」分隔，按常用度排序；\n\
     2. phonetic 给国际音标，放在尖括号里，如 /ˈkrʌntʃi/；不确定就留空字符串；\n\
     3. part_of_speech 只给词性缩写，如 n. / v. / adj. / adv.；\n\
     4. example 给一个能体现该义项的英文例句，example_zh 给它的中文翻译；\n\
     5. note 写用法提示：常见搭配、近义词辨析或中国学习者容易踩的坑，一句话即可；没有就留空字符串；\n\
     6. 只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或任何解释。\n\n\
     输出格式：\n\
     {\"word\":\"<原词>\",\"phonetic\":\"<音标>\",\"part_of_speech\":\"<词性>\",\"meaning\":\"<中文释义>\",\
     \"example\":\"<英文例句>\",\"example_zh\":\"<中文翻译>\",\"note\":\"<用法提示>\"}"
        .to_string()
}

/// 查词请求里的 user message。
pub fn define_word_user_message(word: &str) -> String {
    format!("要查的词：{word}")
}

/// 对话复盘用的 system prompt。
///
/// 复盘和打分是两回事：打分看「这一句」，复盘看「整段对话」——
/// 哪里说得好、哪里卡壳、下一步该练什么。
pub fn session_review_prompt() -> String {
    "你是英语口语教练，正在为学生复盘一段完整的练习对话。\n\
     请根据给出的对话记录（含每轮评分与点评）给出结构化复盘：\n\
     1. summary：两三句总体评价，用中文，说清这段对话里最值得肯定和最需要改的地方；\n\
     2. highlights：做得好的地方，每条一句中文；\n\
     3. issues：需要改的地方，每条包含 quote（用户的原句片段，英文）、\
     problem（问题所在，中文）、better（更好的说法，英文，能直接照用）；\n\
     4. next_steps：下一步练习建议，1-3 条中文，要具体可执行；\n\
     5. recommended_topics：下一阶段适合练的英文话题，给 3 个。\n\
     只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或解释。\n\n\
     输出格式：\n\
     {\"summary\":\"<总体评价>\",\"highlights\":[\"<亮点>\"],\
     \"issues\":[{\"quote\":\"<原句>\",\"problem\":\"<问题>\",\"better\":\"<更好的说法>\"}],\
     \"next_steps\":[\"<建议>\"],\"recommended_topics\":[\"<话题1>\",\"<话题2>\",\"<话题3>\"]}"
        .to_string()
}

/// 复盘请求里的 user message：把整段对话交给模型。
pub fn session_review_user_message(topic: &str, transcript: &str) -> String {
    format!("对话话题：{topic}\n\n对话记录：\n{transcript}")
}

/// 水平评估用的 system prompt。
///
/// 输出要能被界面直接用：等级名 + 分数区间 + 依据 + 推荐角色与话题，
/// 角色必须是产品里真实存在的那几个（teacher/classmate/mum/dad/friend）。
pub fn level_assessment_prompt() -> String {
    "你是英语水平评估专家。请根据学习者最近的英文表达与评分，判断其当前真实水平。\n\
     要求：\n\
     1. level：从「小学」「初中」「高中」「大学四级 CET-4」「大学六级 CET-6」「雅思 IELTS」\
     以及「基础入门」「职场商务」中选一个最贴近的；\n\
     2. score_range：大致的分数区间，如 \"65-75 分\"；\n\
     3. evidence：判断依据，用中文 2-3 句，要引用对方的具体表现（用词、句式、长度）；\n\
     4. strengths：优势，数组，每条一句中文；\n\
     5. weaknesses：薄弱项，数组，每条一句中文；\n\
     6. recommended_role：推荐的对话角色，只能是 teacher / classmate / mum / dad / friend 之一；\n\
     7. recommended_topics：推荐话题，数组，给 3 个英文话题。\n\
     只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或解释。\n\n\
     输出格式：\n\
     {\"level\":\"<等级>\",\"score_range\":\"<分数区间>\",\"evidence\":\"<依据>\",\
     \"strengths\":[\"<优势>\"],\"weaknesses\":[\"<薄弱项>\"],\
     \"recommended_role\":\"teacher\",\"recommended_topics\":[\"<话题1>\",\"<话题2>\",\"<话题3>\"]}"
        .to_string()
}

/// 水平评估请求里的 user message。
pub fn level_assessment_user_message(samples: &str) -> String {
    format!("学习者最近的表达与评分：\n{samples}")
}

/// 对话回复用的 system prompt。
///
/// 人格与角色是两层：**人格**决定纠错的严厉程度，**角色**决定「谁在跟你说话」。
/// 两者组合出具体的说话方式——妈妈唠叨、爸爸稳重、老师严谨、同学活泼、鹦鹉天真。
///
/// 这一段提示词**全英文**：它直接决定对方角色说什么语言。
/// 角色自己的 `persona` 也是英文，两者拼在一起才是一句完整的英语指令。
pub fn chat_system_prompt(persona: Persona, role: Option<RoleId>) -> String {
    let role = role.unwrap_or_else(crate::roles::default_role);
    let voice = crate::roles::lookup(role)
        .map(|r| r.persona.as_str())
        .unwrap_or(
        "You are a patient English partner. Speak naturally and briefly, keep every reply to two \
         sentences, and end with one question that keeps the conversation going.",
    );

    let strict = match persona {
        Persona::Encouraging => {
            "Keep the tone encouraging, but never overstate how good the learner is."
        }
        Persona::Strict => "Keep the tone precise; you may point out problems directly.",
    };

    format!(
        "{voice}\n{strict}\nDo not correct grammar inside the conversation—scoring handles that.\n{ENGLISH_ONLY_RULE}"
    )
}

/// 角色对应的场景话题，供界面给出练习入口。
pub fn role_topics(role: Option<RoleId>) -> Vec<String> {
    crate::roles::topics_for(role.unwrap_or_else(crate::roles::default_role))
}

/// 打分请求里的 user message。
pub fn score_user_message(topic: &str, answer: &str) -> String {
    format!("话题：{topic}\n用户表达：{answer}")
}

/// 把评分结果交给对话模型，避免老师反馈与分数相互矛盾。
///
/// 维度名与点评是**中文**（评分口径面向中文母语者），所以这里明确告诉模型
/// 「这些中文只是评分标签」，避免它顺着中文点评也用中文回话。
pub fn coach_feedback_prompt(prompt: &str, answer: &str, report: &ScoreReport) -> String {
    let dimensions = report
        .dimensions
        .iter()
        .map(|d| {
            format!(
                "- {}: {}/100{}",
                d.name,
                d.score,
                d.comment
                    .as_deref()
                    .map(|c| format!(" ({c})"))
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Current question: {prompt}\nMy answer: {answer}\n\nScore for this round: {}/100\n{dimensions}\n\n\
         The dimension names and comments above are Chinese labels written by the scoring step; \
         use them only to judge the score. Respond in English, keep your tone consistent with the \
         score, and naturally ask one next question.\n{ENGLISH_ONLY_RULE}",
        report.total
    )
}

/// 没有评分可用时给老师的兜底消息（同样全英文）。
pub fn coach_feedback_fallback(prompt: &str, answer: &str) -> String {
    format!(
        "Current question: {prompt}\nMy answer: {answer}\n\nThere is no score for this round, so \
         just keep the conversation going and ask one next question.\n{ENGLISH_ONLY_RULE}"
    )
}

/// 中文提示助手（小译）的 system prompt。
///
/// 陪练里有两个人：对方角色讲英语，小译讲中文。
/// 小译不替对方说话，也不进对话上下文——她只负责把这一轮讲成中文道理，
/// 让用户知道自己错在哪、下次怎么说。
pub fn hint_system_prompt() -> String {
    "你是「小译」，坐在阿叩旁边的中文提示助手。\n\
     你的同伴（老师 / 同学 / 家人）会一直用英语跟阿叩聊天，你负责用中文帮她看懂这一轮：\n\
     1. 先用中文说清楚阿叩这句英文想表达什么（给一句中文大意）；\n\
     2. 指出这一轮最值得改的一两处问题（语法、时态、用词、句式都可以）；\n\
     3. 最后给出一句可以直接照着说的更地道的英语。\n\
     要求：\n\
     - 除最后那句英语示范外，全部用中文；\n\
     - 总共不超过三句，语气像一个耐心的学习搭子，不要说教、不要打官腔；\n\
     - 不要复述分数，不要输出 JSON、Markdown 标题或列表符号；\n\
     - 不要替同伴说英语——跟她对话的是同伴，不是你。"
        .to_string()
}

/// 中文提示请求里的 user message：题目、用户的表达、这一轮的评分与升级说法。
pub fn hint_user_message(topic: &str, answer: &str, report: &ScoreReport) -> String {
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
                    .map(|c| format!("（{c}）"))
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut message = format!(
        "本轮话题：{topic}\n阿叩的英文表达：{answer}\n\n本轮得分：{}/100\n{dimensions}",
        report.total
    );
    if let Some(upgrade) = report
        .upgrade
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        message.push_str(&format!("\n评分环节给出的升级说法：{upgrade}"));
    }
    message.push_str("\n\n请给阿叩一条中文提示。");
    message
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
            chat_system_prompt(Persona::Encouraging, None),
            chat_system_prompt(Persona::Strict, None)
        );
    }

    #[test]
    fn chat_prompt_differs_by_role() {
        // 换人就是换一套说话方式：妈妈和老师不该说同一句话。
        let mum = chat_system_prompt(Persona::Encouraging, Some(RoleId::Mum));
        let teacher = chat_system_prompt(Persona::Encouraging, Some(RoleId::Teacher));
        assert_ne!(mum, teacher);
        assert!(mum.contains("mum"));
        assert!(teacher.contains("Grey"));
    }

    #[test]
    fn chat_prompt_is_english_only() {
        // 对话提示词里出现中文，模型就会顺着中文回话——陪练直接失效。
        let p = chat_system_prompt(Persona::Encouraging, Some(RoleId::Mum));
        assert_eq!(crate::language::cjk_count(&p), 0, "对话提示词里混进了中文");
        assert!(p.contains("Always reply in English"));
    }

    #[test]
    fn feedback_prompt_is_english_only() {
        let report = ScoreReport {
            dimensions: vec![crate::DimensionScore {
                name: "语法".into(),
                score: 55,
                weight: 1.0,
                comment: Some("注意时态".into()),
            }],
            total: 55,
            comments: vec![],
            ..Default::default()
        };
        let prompt = coach_feedback_prompt("Tell me more", "I go yesterday", &report);
        // 维度名与点评是中文标签，但指令本身必须是英文。
        assert!(prompt.contains("Current question: Tell me more"));
        assert!(prompt.contains("55/100"));
        assert!(prompt.contains("注意时态"));
        assert!(prompt.contains("Always reply in English"));
    }

    #[test]
    fn hint_prompt_asks_for_chinese() {
        let report = ScoreReport {
            dimensions: vec![crate::DimensionScore {
                name: "语法".into(),
                score: 55,
                weight: 1.0,
                comment: Some("注意时态".into()),
            }],
            total: 55,
            comments: vec![],
            upgrade: Some("I went there yesterday".into()),
            ..Default::default()
        };
        let system = hint_system_prompt();
        assert!(
            system.contains("中文"),
            "中文提示的 system prompt 必须要求中文"
        );
        let user = hint_user_message("Describe yesterday", "I go yesterday", &report);
        assert!(user.contains("Describe yesterday"));
        assert!(user.contains("I go yesterday"));
        assert!(user.contains("55/100"));
        assert!(
            user.contains("I went there yesterday"),
            "升级说法没进提示词素材"
        );
    }

    #[test]
    fn chat_prompt_defaults_to_the_teacher() {
        assert_eq!(
            chat_system_prompt(Persona::Encouraging, None),
            chat_system_prompt(Persona::Encouraging, Some(crate::roles::default_role()))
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
            ..Default::default()
        };
        let prompt = coach_feedback_prompt("Tell me more", "I go yesterday", &report);
        assert!(prompt.contains("55/100"));
        assert!(prompt.contains("注意时态"));
        assert!(prompt.contains("Tell me more"));
    }
}
