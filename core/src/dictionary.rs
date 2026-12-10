//! 查词：把模型返回的词典条目解析成结构。
//!
//! 查词走的是和打分同一套模型接口，但要求完全不同——打分要「严」，查词要「快且准」：
//! 用户在对话里卡住了，要的是「这个词什么意思、怎么用」，不是一整套评分维度。

use crate::json::extract_json;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 一个词的释义条目。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WordEntry {
    /// 单词本身（可能被模型改写成原形，这里以请求的词为准更稳）。
    pub word: String,
    /// 音标，如 `/ˈpɪŋkən/`。
    #[serde(default)]
    pub phonetic: String,
    /// 词性，如 `n.` / `v.`。
    #[serde(default)]
    pub part_of_speech: String,
    /// 中文释义（可含多条，用 `；` 分隔）。
    #[serde(default)]
    pub meaning: String,
    /// 英文例句。
    #[serde(default)]
    pub example: String,
    /// 例句的中文翻译。
    #[serde(default)]
    pub example_zh: String,
    /// 词形变化，如 `过去式 crunched` / `复数 pickles`。
    #[serde(default)]
    pub forms: Vec<String>,
    /// 近义词（目标语言原文）。
    #[serde(default)]
    pub synonyms: Vec<String>,
    /// 反义词（目标语言原文）。
    #[serde(default)]
    pub antonyms: Vec<String>,
    /// 用法提示：近义词、常见搭配、易错点。
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, thiserror::Error)]
pub enum DictionaryError {
    #[error("词典解析失败: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("没有查到这个词的释义")]
    Empty,
}

/// 解析模型返回的词典条目。
///
/// 容忍这些形态：
/// - `{ "word": "...", "meaning": "..." }`
/// - `{ "definitions": [{"meaning": "...", "example": "..."}] }`
/// - 正文里夹着自然语言（"这个词的意思是：{...}"）
pub fn parse_word_entry(raw: &str, requested: &str) -> Result<WordEntry, DictionaryError> {
    let value: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(first_err) => {
            let Some(found) = extract_json(raw) else {
                return Err(first_err.into());
            };
            serde_json::from_str(found)?
        }
    };

    let obj = value.as_object().ok_or(DictionaryError::Empty)?;

    let mut entry = WordEntry {
        word: pick_str(&value, &["word", "term", "headword"])
            .unwrap_or_else(|| requested.trim().to_string()),
        phonetic: pick_str(&value, &["phonetic", "ipa", "pronunciation"]).unwrap_or_default(),
        part_of_speech: pick_str(&value, &["part_of_speech", "pos", "partOfSpeech"])
            .unwrap_or_default(),
        meaning: pick_str(
            &value,
            &[
                "meaning",
                "definition",
                "meanings",
                "translation",
                "中文释义",
            ],
        )
        .unwrap_or_default(),
        example: pick_str(&value, &["example", "example_sentence", "sentence"]).unwrap_or_default(),
        example_zh: pick_str(
            &value,
            &["example_zh", "example_translation", "example_zh_cn"],
        )
        .unwrap_or_default(),
        forms: pick_list(&value, &["forms", "inflections", "word_forms"]),
        synonyms: pick_list(&value, &["synonyms", "synonym", "similar"]),
        antonyms: pick_list(&value, &["antonyms", "antonym", "opposite"]),
        note: pick_str(&value, &["note", "tip", "usage", "tips", "reminder"]).unwrap_or_default(),
    };

    // definitions 数组形态：取第一条，中文释义优先。
    if entry.meaning.trim().is_empty() {
        if let Some(items) = obj
            .get("definitions")
            .or_else(|| obj.get("senses"))
            .and_then(Value::as_array)
        {
            if let Some(first) = items.first() {
                entry.meaning =
                    pick_str(first, &["meaning", "definition", "translation"]).unwrap_or_default();
                if entry.example.trim().is_empty() {
                    entry.example = pick_str(first, &["example", "sentence"]).unwrap_or_default();
                }
            }
        }
    }

    if entry.meaning.trim().is_empty() {
        return Err(DictionaryError::Empty);
    }

    Ok(entry)
}

/// 按候选键名取第一个非空字符串。
fn pick_str(value: &Value, keys: &[&str]) -> Option<String> {
    let obj = value.as_object()?;
    for key in keys {
        if let Some(text) = obj.get(*key).and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// 取一组短字符串：模型可能给数组，也可能用一个字符串列出来。
///
/// 后一种更常见（`"synonyms":"happy；glad；cheerful"`），所以字符串形态
/// 按中英文逗号、分号、顿号拆开——不拆的话界面上会挤成一整行。
fn pick_list(value: &Value, keys: &[&str]) -> Vec<String> {
    let Some(obj) = value.as_object() else {
        return Vec::new();
    };
    for key in keys {
        let Some(field) = obj.get(*key) else { continue };
        let items: Vec<String> = match field {
            Value::Array(list) => list
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect(),
            Value::String(text) => text
                .split(['；', ';', '，', ',', '、'])
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect(),
            _ => continue,
        };
        if !items.is_empty() {
            return items;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_entry() {
        let raw = r#"{"word":"crunchy","phonetic":"/ˈkrʌntʃi/","part_of_speech":"adj.",
            "meaning":"脆的；酥脆的","example":"The apple is crunchy.","example_zh":"这个苹果很脆。",
            "note":"常用于形容饼干、薯片等"}"#;
        let entry = parse_word_entry(raw, "crunchy").unwrap();
        assert_eq!(entry.word, "crunchy");
        assert_eq!(entry.phonetic, "/ˈkrʌntʃi/");
        assert_eq!(entry.part_of_speech, "adj.");
        assert_eq!(entry.meaning, "脆的；酥脆的");
        assert_eq!(entry.example_zh, "这个苹果很脆。");
        assert_eq!(entry.note, "常用于形容饼干、薯片等");
    }

    #[test]
    fn parses_definitions_array() {
        let raw = r#"{"word":"pickle","definitions":[{"meaning":"腌菜；泡菜","example":"I love pickles."}]}"#;
        let entry = parse_word_entry(raw, "pickle").unwrap();
        assert_eq!(entry.meaning, "腌菜；泡菜");
        assert_eq!(entry.example, "I love pickles.");
    }

    #[test]
    fn parses_forms_and_relations() {
        let raw = r#"{"word":"crunch","meaning":"嘎吱作响",
            "forms":["过去式 crunched","现在分词 crunching"],
            "synonyms":"munch; chomp",
            "antonyms":[""]}"#;
        let entry = parse_word_entry(raw, "crunch").unwrap();
        assert_eq!(entry.forms, ["过去式 crunched", "现在分词 crunching"]);
        // 字符串形态按分号拆，界面才不会把一组近义词挤成一行。
        assert_eq!(entry.synonyms, ["munch", "chomp"]);
        // 全是空串的数组等于没给，不能渲染出一堆空标签。
        assert!(entry.antonyms.is_empty());
    }

    #[test]
    fn absent_relations_are_empty() {
        let entry = parse_word_entry(r#"{"meaning":"苹果"}"#, "apple").unwrap();
        assert!(entry.forms.is_empty());
        assert!(entry.synonyms.is_empty());
        assert!(entry.antonyms.is_empty());
    }

    #[test]
    fn parses_entry_wrapped_in_prose() {
        let raw = "这个词的意思是：\n{\"meaning\":\"苹果\",\"part_of_speech\":\"n.\"}";
        let entry = parse_word_entry(raw, "apple").unwrap();
        assert_eq!(entry.meaning, "苹果");
        // 模型没给 word 时用请求的词兜底。
        assert_eq!(entry.word, "apple");
    }

    #[test]
    fn missing_meaning_is_error() {
        assert!(matches!(
            parse_word_entry(r#"{"word":"x"}"#, "x").unwrap_err(),
            DictionaryError::Empty
        ));
    }

    #[test]
    fn non_json_is_parse_error() {
        assert!(matches!(
            parse_word_entry("我不知道这个词", "x").unwrap_err(),
            DictionaryError::Parse(_)
        ));
    }
}
