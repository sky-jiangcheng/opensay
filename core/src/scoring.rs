//! 打分：解析模型返回的评分结果，并映射为「通过 / 修改 / 放行」判定。
//!
//! 模型输出不可完全信赖，因此这里做三件事：
//! 1. 容忍 markdown 代码块与常见字段差异；
//! 2. 把分数裁剪进 [0, 100]；
//! 3. 用配置里的 rubric 权重重新计算总分，避免模型自己算错。

use crate::config::{Rubric, Thresholds};
use crate::json::extract_json;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, thiserror::Error)]
pub enum ScoringError {
    #[error("打分 JSON 解析失败: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("打分结果中没有任何评分维度")]
    Empty,
    /// 模型返回的维度与 rubric 完全对不上（连一个已知维度都没命中）。
    ///
    /// 这属于「输出不合规」而非「用户答得很差」，应当交给重试机制重新提问，
    /// 而不是算成 0 分让用户永远卡在「需修改」。
    #[error("打分结果与评分维度不匹配：{names}")]
    RubricMismatch { names: String },
}

/// 单个维度的得分。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimensionScore {
    pub name: String,
    /// 已裁剪到 [0, 100]。
    pub score: u8,
    /// 取自 rubric 的权重；模型自带的权重会被忽略。
    pub weight: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// 一次打分的完整结果。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScoreReport {
    pub dimensions: Vec<DimensionScore>,
    /// 按 rubric 权重重算的总分，[0, 100]。
    pub total: u8,
    #[serde(default)]
    pub comments: Vec<String>,
    /// 模型给的「更地道的一句话」：把用户这句改写成更自然的表达。
    ///
    /// 用户写不出更好的句子时，照着这句抄也能拿到高分——
    /// 练习的意义在于见过好句子，不是每句都得原创。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<String>,
    /// 另外几种风格的升级说法（更正式 / 更口语 / 更高级）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
}

/// 陪练模式一次交互的完整结果：打分 + 对方角色接话的回复。
///
/// 原本「打分」与「对话者接话」是两次 provider 往返（先打分拿到分，
/// 再把分交给对话模型生成反馈），用户要等两次网络和两次推理。
/// 合并成一次调用后，分数与接话同时返回，界面一次填充，体感明显更快。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CoachTurn {
    /// 这一次表达的打分。
    pub report: ScoreReport,
    /// 对话者（老师 / 妈妈 / 同学…）用目标语言接话的回复。
    #[serde(default)]
    pub reply: String,
}

/// 判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// 未达确认线，需要用户修改重发。
    NeedsCorrection,
    /// 达到确认线但未到自动放行线。
    Confirmed,
    /// 达到自动放行线，跳过等待修改。
    AutoPassed,
}

impl Verdict {
    pub fn is_pass(self) -> bool {
        matches!(self, Verdict::Confirmed | Verdict::AutoPassed)
    }

    /// 稳定字符串，用于落库。
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::NeedsCorrection => "needs_correction",
            Verdict::Confirmed => "confirmed",
            Verdict::AutoPassed => "auto_passed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "needs_correction" => Some(Verdict::NeedsCorrection),
            "confirmed" => Some(Verdict::Confirmed),
            "auto_passed" => Some(Verdict::AutoPassed),
            _ => None,
        }
    }
}

impl ScoreReport {
    /// 按配置阈值给出判定。
    pub fn verdict(&self, thresholds: &Thresholds) -> Verdict {
        if self.total >= thresholds.auto_pass_score {
            Verdict::AutoPassed
        } else if self.total >= thresholds.confirm_score {
            Verdict::Confirmed
        } else {
            Verdict::NeedsCorrection
        }
    }
}

/// 解析模型返回的评分 JSON。
///
/// 支持的输入形态：
/// - `{ "dimensions": [{"name":"语法","score":80,"comment":"..."}] }`
/// - `{ "scores": [...] }`
/// - 顶层直接是数组 `[ ... ]`
/// - `{ "语法": 80, "用词地道性": 75 }`（省掉结构的简写）
///
/// 输出里夹着自然语言（"好的，这是评分："）或 Markdown 代码块也能解析。
///
/// 权重一律以 `rubric` 为准，模型给什么权重都不采信。
pub fn parse_report(raw: &str, rubric: &Rubric) -> Result<ScoreReport, ScoringError> {
    let cleaned = strip_code_fence(raw);
    // 先按整段解析；失败再从正文里抠出第一个完整的 JSON 片段。
    let value: Value = match serde_json::from_str(cleaned) {
        Ok(value) => value,
        Err(first_err) => {
            let Some(found) = extract_json(cleaned) else {
                return Err(first_err.into());
            };
            serde_json::from_str(found)?
        }
    };

    let items = match &value {
        Value::Array(arr) => arr.clone(),
        Value::Object(obj) => obj
            .get("dimensions")
            .or_else(|| obj.get("scores"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    };

    if items.is_empty() {
        // 简写形态：{"语法": 80, "用词地道性": 75}。
        if let Some(dimensions) = flat_dimension_map(&value, rubric) {
            let total = weighted_total(&dimensions, rubric);
            return Ok(ScoreReport {
                dimensions,
                total,
                comments: Vec::new(),
                upgrade: None,
                alternatives: Vec::new(),
            });
        }
        return Err(ScoringError::Empty);
    }

    let mut dimensions = Vec::with_capacity(items.len());
    for item in &items {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("未命名维度")
            .trim()
            .to_string();
        let score = clamp_score(item.get("score").and_then(score_value).unwrap_or(0.0));
        let comment = item
            .get("comment")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        dimensions.push(DimensionScore {
            name: name.clone(),
            score,
            weight: rubric.weight_for(&name),
            comment,
        });
    }

    // 维度名一个都没命中 rubric：输出不合规，交给重试机制重新提问。
    if !dimensions.iter().any(|d| rubric.has_dimension(&d.name)) {
        return Err(ScoringError::RubricMismatch {
            names: dimensions
                .iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        });
    }

    let total = weighted_total(&dimensions, rubric);
    Ok(ScoreReport {
        dimensions,
        total,
        comments: Vec::new(),
        upgrade: pick_upgrade(&value),
        alternatives: pick_alternatives(&value),
    })
}

/// 解析「打分 + 接话」的一次性返回。
///
/// 结构与 `parse_report` 相同，只是多了一个 `reply` 字段：
/// - 有 `dimensions` 就正常打分；
/// - 没有 `dimensions` 但直接给了 `reply`，说明模型把两件事分开写了，
///   按解析失败处理，交给重试——宁可重问一次，也不能凭空造一个分数。
pub fn parse_coach_turn(raw: &str, rubric: &Rubric) -> Result<CoachTurn, ScoringError> {
    let report = parse_report(raw, rubric)?;
    let value: Value = {
        let cleaned = strip_code_fence(raw);
        match serde_json::from_str(cleaned) {
            Ok(v) => v,
            Err(_) => match extract_json(cleaned) {
                Some(found) => serde_json::from_str(found)?,
                None => {
                    return Ok(CoachTurn {
                        report,
                        reply: String::new(),
                    })
                }
            },
        }
    };
    let reply = value
        .as_object()
        .and_then(|obj| {
            ["reply", "response", "answer", "coach_reply", "say"]
                .iter()
                .find_map(|k| obj.get(*k).and_then(Value::as_str))
        })
        .map(str::trim)
        .unwrap_or_default()
        .to_string();
    Ok(CoachTurn { report, reply })
}

/// 取「升级表达」。字段名各家模型写法不一，都认。
fn pick_upgrade(value: &Value) -> Option<String> {
    let obj = value.as_object()?;
    for key in [
        "upgrade",
        "upgrade_sentence",
        "better_version",
        "better_sentence",
        "polished",
        "advanced",
    ] {
        if let Some(text) = obj.get(key).and_then(Value::as_str) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// 取备选说法。可能是字符串数组，也可能是一句话（按分号/换行拆开）。
fn pick_alternatives(value: &Value) -> Vec<String> {
    let Some(obj) = value.as_object() else {
        return Vec::new();
    };
    for key in [
        "alternatives",
        "alternative_sentences",
        "upgrades",
        "variants",
    ] {
        let Some(raw) = obj.get(key) else { continue };
        let items: Vec<String> = match raw {
            Value::Array(arr) => arr
                .iter()
                .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
                .map(str::to_string)
                .collect(),
            Value::String(s) => s
                .split(['\n', ';', '；'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        };
        if !items.is_empty() {
            return items;
        }
    }
    Vec::new()
}

/// 分数既可能是数字，也可能是字符串（"88" 或 "88分"）。
fn score_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let cleaned: String = s
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect();
            cleaned.parse::<f64>().ok()
        }
        _ => None,
    }
}

/// 简写形态 `{"语法": 80, ...}`：键必须命中 rubric 维度名。
///
/// 输出顺序按 rubric 排，而不是 JSON 对象的键序——`serde_json` 默认按字典序存键，
/// 直接返回会让界面上的维度顺序变成「用词地道性、语法、句式多样性」。
fn flat_dimension_map(value: &Value, rubric: &Rubric) -> Option<Vec<DimensionScore>> {
    let obj = value.as_object()?;
    let mut dimensions = Vec::new();
    for (name, raw) in obj {
        if !rubric.has_dimension(name) {
            return None;
        }
        let score = clamp_score(score_value(raw)?);
        dimensions.push(DimensionScore {
            name: name.clone(),
            score,
            weight: rubric.weight_for(name),
            comment: None,
        });
    }
    if dimensions.is_empty() {
        return None;
    }
    dimensions.sort_by_key(|d| {
        rubric
            .dimensions
            .iter()
            .position(|dim| dim.name == d.name)
            .unwrap_or(usize::MAX)
    });
    Some(dimensions)
}

fn strip_code_fence(raw: &str) -> &str {
    let s = raw.trim();
    let s = s.strip_prefix("```").map(str::trim_start).unwrap_or(s);
    let s = s.strip_prefix("json").map(str::trim_start).unwrap_or(s);
    s.strip_suffix("```").map(str::trim).unwrap_or(s)
}

fn clamp_score(v: f64) -> u8 {
    v.round().clamp(0.0, 100.0) as u8
}

/// 按 rubric 的**全量权重**计算总分。
///
/// 分母固定为 rubric 的权重总和，模型没回的维度按 0 分计入。
///
/// 这里刻意**不做**「按已返回维度重新归一化」：那样一来模型只回一个高分维度，
/// 总分就会被抬到满分（`0.3 × 100 / 0.3 = 100`），达标线形同虚设。
fn weighted_total(dimensions: &[DimensionScore], rubric: &Rubric) -> u8 {
    let denominator: f32 = rubric.dimensions.iter().map(|d| d.weight).sum();
    if denominator <= 0.0 {
        return 0;
    }
    let acc: f32 = rubric
        .dimensions
        .iter()
        .map(|dim| {
            let score = dimensions
                .iter()
                .find(|d| d.name == dim.name)
                .map(|d| d.score as f32)
                .unwrap_or(0.0);
            dim.weight * score
        })
        .sum();
    (acc / denominator).round().clamp(0.0, 100.0) as u8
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
                    name: "句式多样性".into(),
                    weight: 0.2,
                },
                RubricDimension {
                    name: "连贯性".into(),
                    weight: 0.2,
                },
            ],
        }
    }

    #[test]
    fn parses_standard_object() {
        let raw = r#"{"dimensions":[
            {"name":"语法","score":88},
            {"name":"用词地道性","score":90},
            {"name":"句式多样性","score":85},
            {"name":"连贯性","score":92}
        ]}"#;
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions.len(), 4);
        assert_eq!(report.total, 89);
    }

    #[test]
    fn parses_bare_array() {
        let raw = r#"[{"name":"语法","score":90},{"name":"用词地道性","score":90}]"#;
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions.len(), 2);
        // 缺失的「句式多样性」「连贯性」按 0 分计入：0.3×90 + 0.3×90 = 54。
        assert_eq!(report.total, 54);
    }

    #[test]
    fn missing_dimension_cannot_reach_full_score() {
        // 只回一个满分维度时，总分必须按 rubric 全量权重折算，不得被抬成满分。
        let raw = r#"[{"name":"语法","score":100}]"#;
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.total, 30);
        assert!(report.total < 85, "单维度满分不应达标");
    }

    #[test]
    fn unmatched_dimension_is_rejected() {
        // 维度名全不命中 rubric：输出不合规，交给重试机制，而不是算 0 分。
        let raw = r#"[{"name":"英文语法","score":100}]"#;
        assert!(matches!(
            parse_report(raw, &rubric()).unwrap_err(),
            ScoringError::RubricMismatch { .. }
        ));
    }

    #[test]
    fn parses_code_fence() {
        let raw = "```json\n{\"dimensions\":[{\"name\":\"语法\",\"score\":70}]}\n```";
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions[0].score, 70);
    }

    #[test]
    fn clamps_out_of_range() {
        let raw = r#"[{"name":"语法","score":150},{"name":"用词地道性","score":-20}]"#;
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions[0].score, 100);
        assert_eq!(report.dimensions[1].score, 0);
    }

    #[test]
    fn ignores_model_supplied_weights() {
        let raw = r#"[{"name":"语法","score":80,"weight":99}]"#;
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions[0].weight, 0.3);
    }

    #[test]
    fn empty_is_error() {
        assert!(matches!(
            parse_report("{}", &rubric()).unwrap_err(),
            ScoringError::Empty
        ));
    }

    #[test]
    fn parses_json_embedded_in_prose() {
        // 免费模型常带一句开场白：不能因此解析失败。
        let raw =
            "好的，这是评分：\n{\"dimensions\":[{\"name\":\"语法\",\"score\":80}]}\n希望有帮助";
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions[0].score, 80);
    }

    #[test]
    fn parses_flat_dimension_map() {
        // 省略结构的简写形态：键是维度名，值是分数。
        let raw = r#"{"语法":80,"用词地道性":75}"#;
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions.len(), 2);
        assert_eq!(report.dimensions[0].name, "语法");
        assert_eq!(report.dimensions[0].score, 80);
    }

    #[test]
    fn parses_string_scores() {
        let raw = r#"[{"name":"语法","score":"82"}]"#;
        let report = parse_report(raw, &rubric()).unwrap();
        assert_eq!(report.dimensions[0].score, 82);
    }

    #[test]
    fn flat_map_with_unknown_key_is_rejected() {
        let raw = r#"{"语法":80,"宇宙观":75}"#;
        assert!(matches!(
            parse_report(raw, &rubric()).unwrap_err(),
            ScoringError::Empty
        ));
    }

    #[test]
    fn verdict_thresholds() {
        let t = Thresholds::default(); // 85 / 90
        let mk = |total| ScoreReport {
            dimensions: vec![],
            total,
            comments: vec![],
            ..Default::default()
        };
        assert_eq!(mk(84).verdict(&t), Verdict::NeedsCorrection);
        assert_eq!(mk(85).verdict(&t), Verdict::Confirmed);
        assert_eq!(mk(89).verdict(&t), Verdict::Confirmed);
        assert_eq!(mk(90).verdict(&t), Verdict::AutoPassed);
    }

    #[test]
    fn coach_turn_parses_score_and_reply_together() {
        // 一次交互同时返回打分与接话：这是陪练提速的核心契约。
        let raw = r#"{"dimensions":[{"name":"语法","score":80,"comment":"时态"},
            {"name":"用词地道性","score":75,"comment":"可更自然"},
            {"name":"句式多样性","score":70,"comment":"稍单调"},
            {"name":"连贯性","score":85,"comment":"连贯"}],
            "upgrade":"I went to the park last weekend.",
            "alternatives":["Last weekend I visited the park."],
            "reply":"Sounds lovely! What did you enjoy most there?"}"#;
        let turn = parse_coach_turn(raw, &rubric()).unwrap();
        assert_eq!(turn.report.dimensions.len(), 4);
        assert_eq!(turn.report.total, 78);
        assert_eq!(
            turn.report.upgrade.as_deref(),
            Some("I went to the park last weekend.")
        );
        assert_eq!(turn.report.alternatives.len(), 1);
        assert_eq!(turn.reply, "Sounds lovely! What did you enjoy most there?");
    }

    #[test]
    fn coach_turn_accepts_alternate_reply_keys() {
        let raw = r#"{"dimensions":[{"name":"语法","score":90}],
            "response":"That sounds fun."}"#;
        let turn = parse_coach_turn(raw, &rubric()).unwrap();
        // 缺的维度按 0 分计入，总分因此远低于 90；这里只断言「分数被解析出来」。
        assert_eq!(turn.report.dimensions[0].score, 90);
        assert!(turn.report.total > 0);
        assert_eq!(turn.reply, "That sounds fun.");
    }

    #[test]
    fn coach_turn_without_reply_leaves_it_empty() {
        // 模型只回了分数：分数照用，接话留空由界面兜底，不算失败。
        let raw = r#"{"dimensions":[{"name":"语法","score":88,"comment":"不错"}]}"#;
        let turn = parse_coach_turn(raw, &rubric()).unwrap();
        assert_eq!(turn.report.dimensions[0].score, 88);
        assert!(turn.reply.is_empty());
    }

    #[test]
    fn coach_turn_without_dimensions_is_an_error() {
        // 只有 reply、没有维度 = 输出不合规：宁可重问，也不能造一个分数。
        let raw = r#"{"reply":"Nice to meet you."}"#;
        assert!(parse_coach_turn(raw, &rubric()).is_err());
    }
}
