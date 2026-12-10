//! Prompt 构建：把配置里的 Rubric / Persona 固化成可复用的提示词。
//!
//! 这里是纯字符串逻辑，不依赖网络，方便用金标集回归时逐字节比对。
//! 改动提示词时请同时提升 [`PROMPT_VERSION`]，方便回溯历史打分的口径。

use crate::config::{Language, Persona, Rubric, UiLanguage};
use crate::roles::RoleId;
use crate::ScoreReport;

/// 提示词版本。打分口径变化时递增。
pub const PROMPT_VERSION: &str = "v8";

/// 英语练习的语言硬约束（[`language_rule`] 的英语分支）。
///
/// 陪练的意义在于「用目标语言说话」——对方角色一说别的语言，
/// 这一轮就变成了看别的语言聊天，练习全废。英语这一句保留原文，
/// 保证参数化之后英语提示词逐字不变。
pub const ENGLISH_ONLY_RULE: &str = "Always reply in English. Never use Chinese characters or any \
     other language, even if the learner writes in Chinese.";

/// 英语练习里模型说成中文时，重试补的一句（[`language_retry_hint`] 的英语分支）。
pub const ENGLISH_RETRY_HINT: &str =
    "Your previous reply was in Chinese. Please answer again, in English only.";

/// 打分时语言特异的两处措辞：90 分档的描述，以及「90 分以上必须体现」的收尾要求。
///
/// 四档分数段跨语言一致，只有「什么算好」按目标语言换：
/// 英语看地道与变化，日语看助词与敬语，德语看格与动词位置，西语看变位与虚拟式。
/// 两处分开写是为了让英语保持 v6 的原文，不因参数化改动措辞。
fn language_bands(language: Language) -> (&'static str, &'static str) {
    const DE: &str = "格与性正确、动词位置正确、语域一致";
    const ES: &str = "变位正确、虚拟式得当、ser/estar 准确";
    match language.base() {
        Language::Ja => (
            "助词准确、文体一致、敬语得当、省略自然",
            "助词与敬语准确、文体一致、省略自然",
        ),
        Language::De => (DE, DE),
        Language::Es => (ES, ES),
        _ => (
            "用词准确、句式有变化、表达连贯",
            "用词地道、句式变化与连贯性",
        ),
    }
}

/// 打分用的 system prompt。
///
/// `language` 决定「教练是谁、按什么语言打分」，`comment_language`
/// 决定点评用哪种话写——两者独立：可以练日语、用中文点评。
pub fn score_system_prompt(
    rubric: &Rubric,
    persona: Persona,
    language: Language,
    comment_language: UiLanguage,
) -> String {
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

    let coach = language.label_zh();
    let comment = comment_language.label_zh();
    let (band, bar) = language_bands(language);

    format!(
        "你是{coach}口语教练。{tone}\n\n\
         请只对用户这一句{coach}表达，按以下维度打分（0-100 的整数）：\n{dims}\n\n\
         统一标尺（适用于每个维度）：\n\
         - 0-69：语法或用词错误明显影响理解；\n\
         - 70-84：能理解，但有明确语法或用词问题，需要修改；\n\
         - 85-89：仅有轻微瑕疵，表达准确自然，可以确认；\n\
         - 90-100：{band}，且没有明显瑕疵。\n\
         简短但只是正确的回答通常不超过 84 分；90 分以上必须体现{bar}。\n\n\
         打分要求：\n\
         1. 只依据用户这句话，不要补全未说出的信息；\n\
         2. 分数必须反映真实水平，不要一律给高分；\n\
         3. 每个维度给一句不超过 20 字的{comment}点评；\n\
         4. 必须为上面列出的每一个维度（{dim_names}）各输出一个条目，维度名与上面完全一致，\
         不得省略、合并或新增维度——少一个维度，该维度就按 0 分计入总分；\n\
         5. 先在心里完成判断，最后**只输出一个 JSON 对象**：不要输出 Markdown 代码块、\
         不要写开场白、不要输出思考过程或额外说明。\n\n\
         另外给出「升级表达」：\n\
         6. upgrade：把用户这一句改写成更地道、更自然的{coach}——保留原意，但用更准确的词汇\
         与更自然的句式，语法必须完全正确，能直接照着用；\n\
         7. alternatives：再给 1-2 个不同风格的备选说法（如更口语 / 更正式 / 更高级），\
         同样是能直接用的完整句子。\n\n\
         输出格式（条目数必须与维度数一致）：\n\
         {{\"dimensions\":[{example}],\"upgrade\":\"<更地道的一句话>\",\"alternatives\":[\"<备选1>\",\"<备选2>\"]}}"
    )
}

/// 陪练模式的「一次交互」system prompt：打分 + 接话一起要。
///
/// 原本是两次往返——先打分，再把分数交给对话模型生成老师反馈。用户要等
/// 两轮网络 + 两轮推理，体感很慢。这里把两件事合进同一个 JSON：
/// 一次请求同时拿到分数、评语、升级表达和对方角色的接话。
///
/// 角色人设同时进提示词：判分是「教练」，接话是「那个角色」，
/// 两件事在同一次推理里完成，语气不会互相打架。
pub fn coach_turn_system_prompt(
    rubric: &Rubric,
    persona: Persona,
    role: Option<RoleId>,
    language: Language,
    comment_language: UiLanguage,
) -> String {
    let role = role.unwrap_or_else(crate::roles::default_role);
    let voice = crate::roles::persona_for(language, role);

    let dims = rubric
        .dimensions
        .iter()
        .map(|d| format!("- {}（权重 {:.0}%）", d.name, d.weight * 100.0))
        .collect::<Vec<_>>()
        .join("\n");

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

    let coach = language.label_zh();
    let comment = comment_language.label_zh();
    let (band, bar) = language_bands(language);

    format!(
        "你要一次完成两件事：先给学习者的这句{coach}打分，再以你的角色身份用{coach}接话。\n\n\
         你的角色：\n{voice}\n{tone}\n\n\
         第一件事——打分。只对用户这一句{coach}表达，按以下维度打分（0-100 的整数）：\n{dims}\n\n\
         统一标尺（适用于每个维度）：\n\
         - 0-69：语法或用词错误明显影响理解；\n\
         - 70-84：能理解，但有明确语法或用词问题；\n\
         - 85-89：仅有轻微瑕疵，表达准确自然；\n\
         - 90-100：{band}，且没有明显瑕疵。\n\
         简短但只是正确的回答通常不超过 84 分；90 分以上必须体现{bar}。\n\
         1. 只依据用户这句话，不要补全未说出的信息；\n\
         2. 分数必须反映真实水平，不要一律给高分；\n\
         3. 每个维度给一句不超过 20 字的{comment}点评；\n\
         4. 必须为上面列出的每一个维度（{dim_names}）各输出一个条目，维度名与上面完全一致，\
         不得省略、合并或新增——少一个维度，该维度就按 0 分计入总分；\n\
         5. upgrade：把用户这一句改写成更地道、更自然的{coach}，保留原意，能直接照着用；\n\
         6. alternatives：再给 1-2 个不同风格的备选说法（更口语 / 更正式 / 更高级）。\n\n\
         第二件事——接话。以你的角色身份，用{coach}对这一句直接回应：\n\
         - 像正常对话一样往下聊，不要复述分数、不要念维度名、不要提 upgrade；\n\
         - 顺着语境自然提出一个问题，引导学习者继续说下去；\n\
         - 你自己只讲{coach}，绝不说别的语言。\n\n\
         只输出一个 JSON 对象：不要 Markdown 代码块、不要开场白、不要解释。\n\
         输出格式：\n\
         {{\"dimensions\":[{example}],\"upgrade\":\"<更地道的一句话>\",\
         \"alternatives\":[\"<备选1>\",\"<备选2>\"],\"reply\":\"<角色接话的回复>\"}}"
    )
}

/// 陪练一次性调用的 user message：带上当前问题、学习者的回答与最近对话。
pub fn coach_turn_user_message(prompt: &str, answer: &str, recent: &str) -> String {
    let mut message = format!("当前问题：{prompt}\n学习者这一句：{answer}");
    let recent = recent.trim();
    if !recent.is_empty() {
        message.push_str(&format!("\n\n最近的对话（帮你顺着语境接话）：\n{recent}"));
    }
    message
}

/// 查词用的 system prompt。
///
/// 要求的是「词典条目」而不是「打分」：中文释义、音标、词性、例句、用法提示，
/// 一条 JSON 返回，模型少写字段也不至于让整次查词失败（缺字段在前端留空即可）。
/// 词条是**目标语言**的词，解释仍用中文——学习者查的是外语词，读的是母语释义。
pub fn define_word_prompt(language: Language, note_language: UiLanguage) -> String {
    let coach = language.label_zh();
    let note = note_language.label_zh();
    format!(
        "你是面向{note}母语者的{coach}词典。用户会给出一个{coach}单词或短语，请给出它的词典条目。\n\
         要求：\n\
         1. meaning 用{note}写释义；有多个常见义项时用「；」分隔，按常用度排序；\n\
         2. phonetic 给国际音标，放在尖括号里，如 /ˈkrʌntʃi/；不确定就留空字符串；\n\
         3. part_of_speech 只给词性缩写，如 n. / v. / adj. / adv.；\n\
         4. example 给一个能体现该义项的{coach}例句，example_zh 给它的{note}翻译；\n\
         5. forms 给常见词形变化，每条写成「名称 形式」，如「过去式 crunched」「复数 crunchies」；词形没有变化（形容词、副词、介词等）就给空数组；\n\
         6. synonyms / antonyms 各给 2-4 个{coach}近义词与反义词，只写词本身，不要解释；没有就给空数组；\n\
         7. note 写用法提示：常见搭配、近义词辨析或{note}母语学习者容易踩的坑，一句话即可；没有就留空字符串；\n\
         8. 只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或任何解释。\n\n\
         输出格式：\n\
         {{\"word\":\"<原词>\",\"phonetic\":\"<音标>\",\"part_of_speech\":\"<词性>\",\"meaning\":\"<中文释义>\",\
         \"example\":\"<{coach}例句>\",\"example_zh\":\"<{note}翻译>\",\"forms\":[\"<词形>\"],\
         \"synonyms\":[\"<近义词>\"],\"antonyms\":[\"<反义词>\"],\"note\":\"<用法提示>\"}}"
    )
}

/// 查词请求里的 user message。
pub fn define_word_user_message(word: &str) -> String {
    format!("要查的词：{word}")
}

/// 对话复盘用的 system prompt。
///
/// 复盘和打分是两回事：打分看「这一句」，复盘看「整段对话」——
/// 哪里说得好、哪里卡壳、下一步该练什么。
pub fn session_review_prompt(language: Language, note_language: UiLanguage) -> String {
    let coach = language.label_zh();
    let note = note_language.label_zh();
    format!(
        "你是{coach}口语教练，正在为学生复盘一段完整的练习对话。\n\
         请根据给出的对话记录（含每轮评分与点评）给出结构化复盘：\n\
         1. summary：两三句总体评价，用{note}，说清这段对话里最值得肯定和最需要改的地方；\n\
         2. highlights：做得好的地方，每条一句{note}；\n\
         3. issues：需要改的地方，每条包含 quote（用户的原句片段，{coach}）、\
         problem（问题所在，{note}）、better（更好的说法，{coach}，能直接照用）；\n\
         4. next_steps：下一步练习建议，1-3 条{note}，要具体可执行；\n\
         5. recommended_topics：下一阶段适合练的{coach}话题，给 3 个。\n\
         只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或解释。\n\n\
         输出格式：\n\
         {{\"summary\":\"<总体评价>\",\"highlights\":[\"<亮点>\"],\
         \"issues\":[{{\"quote\":\"<原句>\",\"problem\":\"<问题>\",\"better\":\"<更好的说法>\"}}],\
         \"next_steps\":[\"<建议>\"],\"recommended_topics\":[\"<话题1>\",\"<话题2>\",\"<话题3>\"]}}"
    )
}

/// 复盘请求里的 user message：把整段对话交给模型。
pub fn session_review_user_message(topic: &str, transcript: &str) -> String {
    format!("对话话题：{topic}\n\n对话记录：\n{transcript}")
}

/// 水平评估用的 system prompt。
///
/// 输出要能被界面直接用：等级名 + 分数区间 + 依据 + 推荐角色与话题，
/// 角色必须是产品里真实存在的那几个（teacher/classmate/mum/dad/friend）。
/// 等级体系跟着目标语言走：英语看国内学段与雅思，日语看 JLPT，德语/西语看 CEFR。
pub fn level_assessment_prompt(language: Language, note_language: UiLanguage) -> String {
    let coach = language.label_zh();
    let note = note_language.label_zh();
    let scale = level_scale(language);
    format!(
        "你是{coach}水平评估专家。请根据学习者最近的{coach}表达与评分，判断其当前真实水平。\n\
     要求：\n\
     1. level：从{scale}中选一个最贴近的；\n\
     2. score_range：大致的分数区间，如 \"65-75 分\"；\n\
     3. evidence：判断依据，用{note} 2-3 句，要引用对方的具体表现（用词、句式、长度）；\n\
     4. strengths：优势，数组，每条一句{note}；\n\
     5. weaknesses：薄弱项，数组，每条一句{note}；\n\
     6. recommended_role：推荐的对话角色，只能是 teacher / classmate / mum / dad / friend 之一；\n\
     7. recommended_topics：推荐话题，数组，给 3 个{coach}话题。\n\
     只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或解释。\n\n\
     输出格式：\n\
     {{\"level\":\"<等级>\",\"score_range\":\"<分数区间>\",\"evidence\":\"<依据>\",\
     \"strengths\":[\"<优势>\"],\"weaknesses\":[\"<薄弱项>\"],\
     \"recommended_role\":\"teacher\",\"recommended_topics\":[\"<话题1>\",\"<话题2>\",\"<话题3>\"]}}"
    )
}

/// 水平评估的等级体系：英语看国内学段与雅思，日语看 JLPT，德语/西语看 CEFR。
fn level_scale(language: Language) -> &'static str {
    match language.base() {
        Language::Ja => "「N5」「N4」「N3」「N2」「N1」（JLPT）以及「入门」「职场商务」",
        Language::De => "「A1」「A2」「B1」「B2」「C1」（CEFR / Goethe）以及「入门」「职场商务」",
        Language::Es => "「A1」「A2」「B1」「B2」「C1」（CEFR / DELE）以及「入门」「职场商务」",
        _ => "「小学」「初中」「高中」「大学四级 CET-4」「大学六级 CET-6」「雅思 IELTS」以及「入门」「职场商务」",
    }
}

/// 水平评估请求里的 user message。
pub fn level_assessment_user_message(samples: &str) -> String {
    format!("学习者最近的表达与评分：\n{samples}")
}

/// 对话的语言硬约束：对方角色只讲目标语言。
///
/// 陪练的意义在于「用目标语言说话」——对方角色一说别的语言，
/// 这一轮就变成了看别的语言聊天，练习全废。
/// 指令本身用英文写（模型对英文约束更稳），只有语言名随目标语言换。
pub fn language_rule(language: Language) -> String {
    match language.base() {
        Language::En => ENGLISH_ONLY_RULE.to_string(),
        base => format!(
            "Always reply in {}. Never switch to another language, even if the learner writes in one.",
            base.label_en()
        ),
    }
}

/// 翻译模式的对话约束：用户说母语，对方说目标语言。
///
/// 与 [`language_rule`] 的区别在**允许用户说母语**：翻译模式的前提就是
/// 「我讲中文、你讲英文」，所以不能像陪练那样把用户的中文当成跑偏。
/// 译文由 [`translation_prompt`] 单独生成，不混进对话，避免对方角色
/// 把中文和译文一起说出来。
///
/// 母语取界面语言（[`UiLanguage`]）：产品里没有独立的「母语」设置，
/// 界面语言就是学习者读得最顺的那一种，多一处手填只会多一处漂移。
pub fn translate_chat_rule(language: Language, native: UiLanguage) -> String {
    let target = language.base().label_en();
    let native = native.label_en();
    format!(
        "The learner writes in {native}; you always reply in {target} only. \
         Never repeat their {native} words back, never translate your own reply, \
         and never ask which language they want — just keep the {target} conversation going."
    )
}

/// 翻译模式的对话 system prompt。
///
/// 角色依旧是那套「谁在跟你说话」，只是语言分工换成了「你说你的母语，
/// 他说目标语言」——这是语言交换里最自然的一对，用户不必先会写目标语言。
pub fn translate_chat_system_prompt(
    persona: Persona,
    role: Option<RoleId>,
    language: Language,
    native: UiLanguage,
) -> String {
    let role = role.unwrap_or_else(crate::roles::default_role);
    let voice = crate::roles::persona_for(language, role);

    let strict = match persona {
        Persona::Encouraging => {
            "Keep the tone encouraging and warm; the learner is here to be understood."
        }
        Persona::Strict => "Keep the tone precise and brief.",
    };

    format!(
        "{voice}\n{strict}\nDo not correct grammar inside the conversation—another mode handles that.\n{}",
        translate_chat_rule(language, native)
    )
}

/// 把用户母语的一句话翻成目标语言的 system prompt。
///
/// 产出要能**直接当目标语言说出来**：只输出译文本身，不带解释、不带引号，
/// 界面会把它贴在用户气泡下面当作「这句话用目标语言怎么说」。
pub fn translation_prompt(language: Language, native: UiLanguage) -> String {
    let target = language.base().label_zh();
    let native = native.label_zh();
    format!(
        "你是{native}与{target}之间的口译员。用户会给你一句{native}口语，\
         请把它翻成自然的{target}口语，要求：\n\
         1. 译文要像{target}母语者随口说出来的话，不要逐字直译；\n\
         2. 保留原句的语气（疑问、感叹、犹豫都要还在）；\n\
         3. 只输出一句{target}译文，不要引号、不要解释、不要重复原文；\n\
         4. 原文里已经是{target}的部分原样保留。\n\n\
         输出格式：直接给译文。"
    )
}

/// 翻译请求里的 user message。
pub fn translation_user_message(text: &str) -> String {
    format!("要翻译的原文：{text}")
}

/// 整句 / 整段的笔译 prompt，供词典面板的「翻译」页使用。
///
/// 和对话里那句 `translation_prompt` 的区别：那个只处理「用户说的一句口语」，
/// 要求像母语者随口说的；这个要能接住任意长度的正文，所以多两条硬要求——
/// **保留分段换行**、**保留原文语域**（正式的照正式译，别翻成聊天口气）。
///
/// `into_native` 由调用方按原文语言判断后传进来，提示词里不猜方向：
/// 猜方向会让「中英混写」这类输入翻错半边，而界面上的方向标签也会跟着错。
pub fn passage_translation_prompt(
    language: Language,
    native: UiLanguage,
    into_native: bool,
) -> String {
    let target = language.label_zh();
    let native_label = native.label_zh();
    let (from, to) = if into_native {
        (target, native_label)
    } else {
        (native_label, target)
    };
    format!(
        "你是{from}到{to}的笔译员。用户会给你一段{from}文字，请译成自然的{to}。\n\
         要求：\n\
         1. 保留原文的段落与换行，不要把多段合并成一段；\n\
         2. 保持原文的语域：口语照口语，正式照正式，不要统一改成聊天口气；\n\
         3. 意思优先，不要逐字直译；译完读起来要像{to}写作者本来就这么写的；\n\
         4. 人名、品牌、术语、代码原样保留，不要音译成奇怪的样子；\n\
         5. 只输出译文，不要引号、不要标题、不要解释，也不要重复原文。\n\n\
         输出格式：直接给译文。"
    )
}

/// 整段翻译的 user message。
pub fn passage_translation_user_message(text: &str) -> String {
    format!("要翻译的文本：\n{text}")
}

/// 助力模式的「一次调用」system prompt。
///
/// 用户每发一句，模型**一次**返回两样东西：
/// - `upgrade`：把这句话改写成更高级、更地道的目标语言表达，贴在用户气泡下；
/// - `reply`：以角色身份用目标语言直接续聊，可能顺势提出问题引导对话。
///
/// 合并成一次调用，避免「对话已经说完、升级表达还没回来」的卡顿，
/// 也让气泡下的表达与对话回复来自同一次推理、口径一致。
pub fn boost_paired_system_prompt(
    persona: Persona,
    role: Option<RoleId>,
    language: Language,
) -> String {
    let role = role.unwrap_or_else(crate::roles::default_role);
    let voice = crate::roles::persona_for(language, role);

    let strict = match persona {
        Persona::Encouraging => {
            "Keep the tone encouraging, but never overstate how good the learner is."
        }
        Persona::Strict => "Keep the tone precise; you may point out problems directly.",
    };

    let coach = language.label_zh();
    format!(
        "{voice}\n{strict}\n\
         你在「助力模式」里陪学习者聊天。每收到学习者的一句话，一次返回两样东西：\n\
         1. upgrade：把学习者这句话改写成更高级、更地道的{coach}表达——保留原意，用更准确的词汇\
         与更自然的句式，语法必须完全正确，能直接照着用；若原句已经很地道，就给出一个更丰富或更正式的等价说法；\n\
         2. reply：以你的角色身份用{coach}直接接话续聊，自然地回应对方，并可以根据语境提出一个问题，引导对话继续。\n\
         要求：\n\
         - reply 必须像正常对话，不要复述 upgrade，不要解释你在做什么；\n\
         - 不要纠正学习者的语法，改写交给 upgrade；\n\
         - 只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或任何解释。\n\
         输出格式：\n\
         {{\"upgrade\":\"<更高级更地道的表达>\",\"reply\":\"<角色续聊的回复>\"}}"
    )
}

/// 助力模式 paired 请求里的 user message。
pub fn boost_paired_user_message(text: &str) -> String {
    format!("学习者说：{text}")
}

/// System prompt for turning a mixed-language draft into one English paragraph.
pub fn writing_polish_system_prompt() -> String {
    "You are a careful English writing editor. Rewrite the draft as ONE idiomatic English paragraph. \
     The draft may mix Chinese and English; render the whole paragraph in natural, native-like English. \
     Keep the meaning and details, fix grammar and word choice, and smooth the flow. \
     Match the tense, voice and tone of the previous paragraphs. \
     Return only the paragraph: no explanation, no title, no bullets, no Markdown, no Chinese characters."
        .to_string()
}

/// User message carrying the article topic, accepted paragraphs and the new draft.
pub fn writing_polish_user_message(topic: &str, previous: &[String], draft: &str) -> String {
    let context = if previous.is_empty() {
        "(none)".to_string()
    } else {
        previous
            .iter()
            .enumerate()
            .map(|(i, p)| format!("{}. {}", i + 1, p))
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    format!(
        "Article topic: {topic}\n\nPrevious paragraphs:\n{context}\n\nDraft paragraph:\n{draft}"
    )
}

/// 翻译模式的「一次调用」system prompt。
///
/// 用户用母语说话，模型**一次**返回两样东西：
/// - `translation`：把这句话翻成自然、地道的目标语言，贴在用户气泡下；
/// - `reply`：以角色身份用目标语言直接续聊，可能顺势提出问题引导对话。
///
/// 合并成一次调用，译文与对话回复同时回来，不再出现「对话内容先出、
/// 译文反而更晚」的卡顿；也让译文与续聊来自同一次推理，语境一致。
///
/// 当界面语言是中文、目标语言是英语时，用户常会写出中英混杂的句子
/// （如「我昨天去公园了，very nice」）。提示词明确要求把整句统一翻成
/// 地道的英语，而不是逐段直译或保留中文。
pub fn translate_paired_system_prompt(
    persona: Persona,
    role: Option<RoleId>,
    language: Language,
    native: UiLanguage,
) -> String {
    let role = role.unwrap_or_else(crate::roles::default_role);
    let voice = crate::roles::persona_for(language, role);

    let strict = match persona {
        Persona::Encouraging => {
            "Keep the tone encouraging and warm; the learner is here to be understood."
        }
        Persona::Strict => "Keep the tone precise and brief.",
    };

    let target = language.base().label_zh();
    let native = native.label_zh();
    format!(
        "{voice}\n{strict}\n\
         你在「翻译模式」里陪学习者聊天：学习者用{native}说话，你始终用{target}回应。\n\
         每收到学习者的一句话，一次返回两样东西：\n\
         1. translation：把学习者这句话翻成自然、地道的{target}口语——像{target}母语者随口说出来的话，\
         不要逐字直译，保留原句的语气（疑问、感叹、犹豫都要还在）；\n\
         2. reply：以你的角色身份用{target}直接接话续聊，自然地回应对方，并根据语境提出一个问题，引导对话继续。\n\
         要求：\n\
         - 学习者的句子可能{native}与{target}混杂：把整句统一翻成流畅的{target}，\
         不要在译文里留下{native}，也不要逐段拼接；\n\
         - 原文里已经是{target}的部分，融入译文、保持自然，不要原样堆砌；\n\
         - reply 不要复述译文、不要翻译自己的回复，也不要纠正学习者的语法；\n\
         - 只输出一个 JSON 对象，不要输出 Markdown 代码块、开场白或任何解释。\n\
         输出格式：\n\
         {{\"translation\":\"<目标语言译文>\",\"reply\":\"<角色续聊的回复>\"}}"
    )
}

/// 翻译模式 paired 请求里的 user message。
pub fn translate_paired_user_message(text: &str) -> String {
    format!("学习者说：{text}")
}

/// 模型说错语言时，重试时补的一句。
pub fn language_retry_hint(language: Language) -> String {
    match language.base() {
        Language::En => ENGLISH_RETRY_HINT.to_string(),
        base => format!(
            "Your previous reply was not in {}. Please answer again, in {} only.",
            base.label_en(),
            base.label_en()
        ),
    }
}

/// 对话回复用的 system prompt。
///
/// 人格与角色是两层：**人格**决定纠错的严厉程度，**角色**决定「谁在跟你说话」。
/// 两者组合出具体的说话方式——妈妈唠叨、爸爸稳重、老师严谨、同学活泼、鹦鹉天真。
///
/// 角色的 `persona` 是目标语言，收尾的约束句是英文：拼在一起既定了「谁在说」，
/// 也定了「只能用什么语言说」。
pub fn chat_system_prompt(persona: Persona, role: Option<RoleId>, language: Language) -> String {
    let role = role.unwrap_or_else(crate::roles::default_role);
    let voice = crate::roles::persona_for(language, role);

    let strict = match persona {
        Persona::Encouraging => {
            "Keep the tone encouraging, but never overstate how good the learner is."
        }
        Persona::Strict => "Keep the tone precise; you may point out problems directly.",
    };

    format!(
        "{voice}\n{strict}\nDo not correct grammar inside the conversation—scoring handles that.\n{}",
        language_rule(language)
    )
}

/// 打分请求里的 user message。
pub fn score_user_message(topic: &str, answer: &str) -> String {
    format!("话题：{topic}\n用户表达：{answer}")
}

/// 把评分结果交给对话模型，避免老师反馈与分数相互矛盾。
///
/// 维度名与点评是**点评语言**写的（默认中文），所以这里明确告诉模型
/// 「这些只是评分标签」，避免它顺着点评语言回话。
pub fn coach_feedback_prompt(
    prompt: &str,
    answer: &str,
    report: &ScoreReport,
    language: Language,
    comment_language: UiLanguage,
) -> String {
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
    // 陪练单次提交即放行：把「升级表达」直接交给对话模型，
    // 老师这一轮就能把它讲出来，用户不必再改一遍重发。
    let upgrade = report
        .upgrade
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|u| format!("A more natural way to say it: {u}\n"))
        .unwrap_or_default();
    format!(
        "Current question: {prompt}\nMy answer: {answer}\n\nScore for this round: {}/100\n{dimensions}\n{upgrade}\n\n\
         The dimension names and comments above are {} labels written by the scoring step; \
         use them only to judge the score. Respond in {}, keep your tone consistent with the \
         score, and naturally ask one next question.\n{}",
        report.total,
        comment_language.label_en(),
        language.base().label_en(),
        language_rule(language)
    )
}

/// 没有评分可用时给老师的兜底消息（同样只用目标语言）。
pub fn coach_feedback_fallback(prompt: &str, answer: &str, language: Language) -> String {
    format!(
        "Current question: {prompt}\nMy answer: {answer}\n\nThere is no score for this round, so \
         just keep the conversation going and ask one next question.\n{}",
        language_rule(language)
    )
}

/// 中文提示助手（小译）的 system prompt。
///
/// 陪练里有两个人：对方角色讲英语，小译讲中文。
/// 小译不替对方说话，也不进对话上下文——她只负责把这一轮讲成中文道理，
/// 让用户知道自己错在哪、下次怎么说。
pub fn hint_system_prompt(language: Language, note_language: UiLanguage) -> String {
    let coach = language.label_zh();
    let note = note_language.label_zh();
    format!(
        "你是「小译」，坐在阿叩旁边的{note}提示助手。\n\
     你的同伴（老师 / 同学 / 家人）会一直用{coach}跟阿叩聊天，你负责用{note}帮她看懂这一轮：\n\
     1. 先用{note}说清楚阿叩这句{coach}想表达什么（给一句{note}大意）；\n\
     2. 指出这一轮最值得改的一两处问题（语法、时态、用词、句式都可以）；\n\
     3. 最后给出一句可以直接照着说的更地道的{coach}。\n\
     要求：\n\
     - 除最后那句{coach}示范外，全部用{note}；\n\
     - 总共不超过三句，语气像一个耐心的学习搭子，不要说教、不要打官腔；\n\
     - 不要复述分数，不要输出 JSON、Markdown 标题或列表符号；\n\
     - 不要替同伴说{coach}——跟她对话的是同伴，不是你。"
    )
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

    fn prompt(language: Language, persona: Persona) -> String {
        score_system_prompt(&rubric(), persona, language, UiLanguage::ZhCn)
    }

    #[test]
    fn score_prompt_contains_every_dimension() {
        let p = prompt(Language::En, Persona::Encouraging);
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
        let p = prompt(Language::En, Persona::Encouraging);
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
        let encouraging = prompt(Language::En, Persona::Encouraging);
        let strict = prompt(Language::En, Persona::Strict);
        assert_ne!(encouraging, strict);
        assert!(encouraging.contains("鼓励"));
        assert!(strict.contains("严谨"));
    }

    #[test]
    fn score_prompt_follows_target_language() {
        let ja = prompt(Language::Ja, Persona::Encouraging);
        assert!(ja.contains("日语口语教练"), "教练语言没跟着目标语言换");
        assert!(ja.contains("敬语得当"), "日语高分门槛没进提示词");
        assert!(ja.contains("更自然的日语"), "升级表达没要求目标语言");

        let de = prompt(Language::De, Persona::Encouraging);
        assert!(de.contains("德语口语教练"));
        assert!(de.contains("格与性正确"));

        let es = prompt(Language::Es, Persona::Encouraging);
        assert!(es.contains("西班牙语口语教练"));
        assert!(es.contains("虚拟式得当"));
    }

    #[test]
    fn english_score_prompt_keeps_v6_wording() {
        // 英语是零回归基线：参数化之后，措辞必须与 v6 一致。
        let en = prompt(Language::En, Persona::Encouraging);
        assert!(en.contains("你是英语口语教练"));
        assert!(en.contains("请只对用户这一句英语表达"));
        assert!(en.contains("90-100：用词准确、句式有变化、表达连贯，且没有明显瑕疵。"));
        assert!(en.contains("必须体现用词地道、句式变化与连贯性"));
        assert!(en.contains("更自然的英语"));
    }

    #[test]
    fn comment_language_is_independent_of_target_language() {
        // 练日语、用中文点评是合法组合，两者不能互相绑定。
        let p = score_system_prompt(
            &rubric(),
            Persona::Encouraging,
            Language::Ja,
            UiLanguage::EnUs,
        );
        assert!(p.contains("日语口语教练"));
        assert!(p.contains("不超过 20 字的英文点评"));
    }

    fn chat(language: Language, role: Option<RoleId>) -> String {
        chat_system_prompt(Persona::Encouraging, role, language)
    }

    #[test]
    fn chat_prompt_differs_by_persona() {
        assert_ne!(
            chat_system_prompt(Persona::Encouraging, None, Language::En),
            chat_system_prompt(Persona::Strict, None, Language::En)
        );
    }

    #[test]
    fn chat_prompt_differs_by_role() {
        // 换人就是换一套说话方式：妈妈和老师不该说同一句话。
        let mum = chat(Language::En, Some(RoleId::Mum));
        let teacher = chat(Language::En, Some(RoleId::Teacher));
        assert_ne!(mum, teacher);
        assert!(mum.contains("mum"));
        assert!(teacher.contains("Grey"));
    }

    #[test]
    fn english_chat_prompt_stays_english_only() {
        // 英语练习里出现中文，模型就会顺着中文回话——陪练直接失效。
        let p = chat(Language::En, Some(RoleId::Mum));
        assert_eq!(crate::language::cjk_count(&p), 0, "对话提示词里混进了中文");
        assert!(p.contains("Always reply in English"));
    }

    #[test]
    fn chat_prompt_follows_the_target_language() {
        let ja = chat(Language::Ja, Some(RoleId::Mum));
        assert!(crate::language::kana_count(&ja) > 0, "日语人设里没有假名");
        assert!(ja.contains("Always reply in Japanese"));
        assert!(!ja.contains("Always reply in English"));
        assert!(ja.contains("お母さん"));

        let de = chat(Language::De, Some(RoleId::Mum));
        assert_eq!(crate::language::cjk_count(&de), 0);
        assert!(de.contains("Always reply in German"));
        assert!(de.contains("Mutter"));

        let es = chat(Language::Es, Some(RoleId::Mum));
        assert_eq!(crate::language::cjk_count(&es), 0);
        assert!(es.contains("Always reply in Spanish"));
        assert!(es.contains("madre"));
    }

    #[test]
    fn retry_hint_names_the_target_language() {
        assert_eq!(
            language_retry_hint(Language::En),
            "Your previous reply was in Chinese. Please answer again, in English only."
        );
        assert!(language_retry_hint(Language::Ja).contains("in Japanese only"));
        assert!(language_retry_hint(Language::De).contains("in German only"));
        assert!(language_retry_hint(Language::Es).contains("in Spanish only"));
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
        let prompt = coach_feedback_prompt(
            "Tell me more",
            "I go yesterday",
            &report,
            Language::En,
            UiLanguage::ZhCn,
        );
        // 维度名与点评是中文标签，但指令本身必须是英文。
        assert!(prompt.contains("Current question: Tell me more"));
        assert!(prompt.contains("55/100"));
        assert!(prompt.contains("注意时态"));
        assert!(prompt.contains("Chinese labels written by the scoring step"));
        assert!(prompt.contains("Respond in English"));
        assert!(prompt.contains("Always reply in English"));
    }

    #[test]
    fn feedback_prompt_follows_the_target_language() {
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
        let ja = coach_feedback_prompt("x", "y", &report, Language::Ja, UiLanguage::ZhCn);
        assert!(ja.contains("Respond in Japanese"));
        assert!(ja.contains("Chinese labels"));
        assert!(ja.contains("Always reply in Japanese"));

        let fallback = coach_feedback_fallback("x", "y", Language::De);
        assert!(fallback.contains("Always reply in German"));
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
        let system = hint_system_prompt(Language::En, UiLanguage::ZhCn);
        assert!(
            system.contains("中文"),
            "中文提示的 system prompt 必须要求中文"
        );
        assert!(system.contains("更地道的英语"), "提示里的目标语言没跟上");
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
    fn auxiliary_prompts_follow_the_target_language() {
        // 切到日语后，小译 / 复盘 / 查词 / 评估都不该再说「英语」。
        let hint = hint_system_prompt(Language::Ja, UiLanguage::ZhCn);
        assert!(hint.contains("一直用日语跟阿叩聊天"));
        assert!(hint.contains("更地道的日语"));
        assert!(!hint.contains("英语"));

        let review = session_review_prompt(Language::Ja, UiLanguage::ZhCn);
        assert!(review.contains("你是日语口语教练"));
        assert!(review.contains("适合练的日语话题"));
        assert!(!review.contains("英语"));

        let word = define_word_prompt(Language::De, UiLanguage::ZhCn);
        assert!(word.contains("德语词典"));
        assert!(word.contains("德语例句"));
        assert!(!word.contains("英汉"));

        let level = level_assessment_prompt(Language::Ja, UiLanguage::ZhCn);
        assert!(level.contains("日语水平评估专家"));
        assert!(level.contains("JLPT"), "日语的等级体系应是 JLPT");
        assert!(!level.contains("雅思"));

        let de_level = level_assessment_prompt(Language::De, UiLanguage::ZhCn);
        assert!(de_level.contains("CEFR / Goethe"));
        assert!(!de_level.contains("CET-6"));
    }

    #[test]
    fn note_language_is_independent_of_target_language() {
        // 练日语、用英文写提示：两个语言轴互不干扰。
        let hint = hint_system_prompt(Language::Ja, UiLanguage::EnUs);
        assert!(hint.contains("英文提示助手"));
        assert!(hint.contains("一直用日语跟阿叩聊天"));
        assert!(hint.contains("全部用英文"));

        let review = session_review_prompt(Language::Ja, UiLanguage::EnUs);
        assert!(review.contains("总体评价，用英文"));
        assert!(review.contains("problem（问题所在，英文）"));

        let word = define_word_prompt(Language::De, UiLanguage::EnUs);
        assert!(word.contains("面向英文母语者的德语词典"));
        assert!(word.contains("meaning 用英文写释义"));

        let level = level_assessment_prompt(Language::Es, UiLanguage::EnUs);
        assert!(level.contains("每条一句英文"));
        assert!(level.contains("DELE"));
    }

    #[test]
    fn english_auxiliary_prompts_keep_the_old_wording() {
        assert!(hint_system_prompt(Language::En, UiLanguage::ZhCn).contains("一直用英语跟阿叩聊天"));
        assert!(session_review_prompt(Language::En, UiLanguage::ZhCn).contains("你是英语口语教练"));
        assert!(level_assessment_prompt(Language::En, UiLanguage::ZhCn).contains("雅思 IELTS"));
        assert!(level_assessment_prompt(Language::En, UiLanguage::ZhCn).contains("CET-6"));
    }

    #[test]
    fn chat_prompt_defaults_to_the_teacher() {
        assert_eq!(
            chat_system_prompt(Persona::Encouraging, None, Language::En),
            chat_system_prompt(
                Persona::Encouraging,
                Some(crate::roles::default_role()),
                Language::En
            )
        );
    }

    #[test]
    fn translation_prompt_names_both_languages() {
        let zh_native = translation_prompt(Language::En, UiLanguage::ZhCn);
        assert!(zh_native.contains("中文"), "原文语言应为中文");
        assert!(zh_native.contains("英语"), "目标语言应为英语");
        assert!(zh_native.contains("只输出一句"), "译文必须只有一句");
        assert!(zh_native.contains("不要解释"), "译文不能附带解释");

        // 目标语言换了，提示词里的目标语言名跟着换。
        let ja_target = translation_prompt(Language::Ja, UiLanguage::ZhCn);
        assert!(ja_target.contains("日语"));
        assert!(!ja_target.contains("英语"));
    }

    #[test]
    fn passage_prompt_follows_the_requested_direction() {
        // 英文正文 → 中文：目标语言名出现在「译成」一侧。
        let to_native = passage_translation_prompt(Language::En, UiLanguage::ZhCn, true);
        assert!(to_native.starts_with("你是英语到中文"), "{to_native}");
        assert!(to_native.contains("保留原文的段落与换行"));

        // 中文正文 → 目标语言：方向整个反过来，不是只换一个词。
        let to_target = passage_translation_prompt(Language::De, UiLanguage::ZhCn, false);
        assert!(to_target.starts_with("你是中文到德语"), "{to_target}");
        assert!(!to_target.contains("英语"));
    }

    #[test]
    fn translate_chat_rule_lets_the_learner_use_their_native_language() {
        // 陪练不允许用户说别的语言；翻译模式恰恰相反，用户就该说母语。
        let rule = translate_chat_rule(Language::En, UiLanguage::ZhCn);
        assert!(rule.contains("always reply in English"));
        assert!(rule.contains("Chinese"), "必须明确用户可以写母语");
        assert!(
            !rule.contains("Never use Chinese characters"),
            "翻译模式不能沿用「出现中文即跑偏」的约束"
        );
    }

    #[test]
    fn translate_chat_prompt_keeps_the_role_voice() {
        let mum = translate_chat_system_prompt(
            Persona::Encouraging,
            Some(RoleId::Mum),
            Language::En,
            UiLanguage::ZhCn,
        );
        // 人设还是那套人设：翻译模式不换人，只换语言分工。
        assert!(mum.contains("mum"));
        assert!(mum.contains("always reply in English"));
        assert!(mum.contains("Chinese"));
    }

    #[test]
    fn translation_user_message_carries_the_original() {
        let m = translation_user_message("我上周末去公园野餐了");
        assert!(m.contains("我上周末去公园野餐了"));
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
        let prompt = coach_feedback_prompt(
            "Tell me more",
            "I go yesterday",
            &report,
            Language::En,
            UiLanguage::ZhCn,
        );
        assert!(prompt.contains("55/100"));
        assert!(prompt.contains("注意时态"));
        assert!(prompt.contains("Tell me more"));
    }

    #[test]
    fn writing_prompt_labels_topic_context_and_draft() {
        let message = writing_polish_user_message(
            "My hometown",
            &[
                "I grew up near a river.".to_string(),
                "It was quiet.".to_string(),
            ],
            "那里很安静, and we walked there every day",
        );
        assert!(message.contains("Article topic: My hometown"));
        assert!(message.contains("1. I grew up near a river."));
        assert!(message.contains("2. It was quiet."));
        assert!(message.contains("Draft paragraph:"));
        assert!(message.contains("那里很安静"));
        assert!(writing_polish_system_prompt().contains("ONE idiomatic English paragraph"));
    }
}
