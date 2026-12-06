//! 语言检测：判断一段话是不是「说成了中文」。
//!
//! 陪练的对方角色必须讲英语，但模型偶尔会滑回中文——
//! 一次英文陪练被中文回复顶掉，等于白练。
//! 这里给出「检测到中文就重来一次」的判定口径：
//! **阈值只写一份**，CLI 与桌面端共用，谁也不许自己另定一套。

/// 中日韩字符占非空白字符的比例超过这个值，就认为模型把话说成了中文。
///
/// 取 20% 而不是「出现即判定」：对方偶尔引用用户原话里的中文词
/// （例如 `You said "我想去公园"`）不该被当成「说成中文」而白白重试一次。
pub const CHINESE_RATIO_THRESHOLD: f32 = 0.2;

/// 判定「说成中文」至少要出现的汉字个数。
///
/// 一个汉字不足以定性（很可能只是引用），两个以上才有说服力。
pub const CHINESE_MIN_CHARS: usize = 2;

/// 这个字符是不是中日韩表意文字（含中日韩标点、假名、谚文、全角形式）。
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x303F    // 中日韩符号和标点
        | 0x3040..=0x30FF  // 平假名 / 片假名
        | 0x3400..=0x4DBF  // 扩展 A
        | 0x4E00..=0x9FFF  // 基本区
        | 0xF900..=0xFAFF  // 兼容汉字
        | 0xAC00..=0xD7AF  // 谚文音节
        | 0xFF00..=0xFFEF  // 全角形式
        | 0x20000..=0x2A6DF // 扩展 B
    )
}

/// 文本里中日韩字符的个数。
pub fn cjk_count(text: &str) -> usize {
    text.chars().filter(|c| is_cjk(*c)).count()
}

/// 中日韩字符占非空白字符的比例；没有非空白字符时返回 0。
pub fn cjk_ratio(text: &str) -> f32 {
    let total = text.chars().filter(|c| !c.is_whitespace()).count();
    if total == 0 {
        return 0.0;
    }
    cjk_count(text) as f32 / total as f32
}

/// 这段话是不是「说成了中文」。
///
/// 判定口径：汉字至少 [`CHINESE_MIN_CHARS`] 个，且占比超过
/// [`CHINESE_RATIO_THRESHOLD`]。
pub fn looks_chinese(text: &str) -> bool {
    let count = cjk_count(text);
    count >= CHINESE_MIN_CHARS && cjk_ratio(text) > CHINESE_RATIO_THRESHOLD
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_english_is_not_chinese() {
        assert!(!looks_chinese("Great job! What did you do last weekend?"));
        assert!(!looks_chinese(""));
    }

    #[test]
    fn pure_chinese_is_chinese() {
        assert!(looks_chinese("这句话写得很好，今天过得怎么样？"));
        assert!(looks_chinese("好的"));
    }

    #[test]
    fn single_quoted_character_does_not_trigger() {
        // 引用用户原话里的一个中文词，不该被判成「说成中文」。
        assert!(!looks_chinese(r#"You said "我想去公园" yesterday, right?"#));
    }

    #[test]
    fn mixed_but_english_dominant_is_not_chinese() {
        assert!(!looks_chinese(
            "Sure! 我想去公园 means you want to go to the park."
        ));
    }

    #[test]
    fn mostly_chinese_with_english_words_triggers() {
        assert!(looks_chinese(
            "这个表达 good，但是时态有问题，应该用 went。"
        ));
    }

    #[test]
    fn ratio_and_count_are_consistent() {
        assert!((cjk_ratio("abc") - 0.0).abs() < f32::EPSILON);
        assert!((cjk_ratio("中文") - 1.0).abs() < f32::EPSILON);
        assert_eq!(cjk_count("你好abc世界"), 4);
    }
}
