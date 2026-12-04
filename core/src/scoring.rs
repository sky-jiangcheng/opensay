//! 打分：解析模型返回的评分结果，并映射为「通过 / 修改 / 放行」判定。
//!
//! 模型输出不可完全信赖，因此这里做三件事：
//! 1. 容忍 markdown 代码块与常见字段差异；
//! 2. 把分数裁剪进 [0, 100]；
//! 3. 用配置里的 rubric 权重重新计算总分，避免模型自己算错。

use crate::config::{Rubric, Thresholds};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, thiserror::Error)]
pub enum ScoringError {
    #[error("打分 JSON 解析失败: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("打分结果中没有任何评分维度")]
    Empty,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreReport {
    pub dimensions: Vec<DimensionScore>,
    /// 按 rubric 权重重算的总分，[0, 100]。
    pub total: u8,
    #[serde(default)]
    pub comments: Vec<String>,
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
///
/// 权重一律以 `rubric` 为准，模型给什么权重都不采信。
pub fn parse_report(raw: &str, rubric: &Rubric) -> Result<ScoreReport, ScoringError> {
    let cleaned = strip_code_fence(raw);
    let value: Value = serde_json::from_str(cleaned)?;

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
        let score = clamp_score(item.get("score").and_then(Value::as_f64).unwrap_or(0.0));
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

    let total = weighted_total(&dimensions);
    Ok(ScoreReport {
        dimensions,
        total,
        comments: Vec::new(),
    })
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

fn weighted_total(dimensions: &[DimensionScore]) -> u8 {
    let weight_sum: f32 = dimensions.iter().map(|d| d.weight).sum();
    if weight_sum > 0.0 {
        let acc: f32 = dimensions
            .iter()
            .map(|d| d.weight * d.score as f32)
            .sum();
        (acc / weight_sum).round().clamp(0.0, 100.0) as u8
    } else {
        // rubric 没有匹配到名字时退化为等权平均，避免总分恒为 0。
        let acc: f32 = dimensions.iter().map(|d| d.score as f32).sum();
        (acc / dimensions.len() as f32).round().clamp(0.0, 100.0) as u8
    }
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
        assert_eq!(report.total, 90);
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
    fn verdict_thresholds() {
        let t = Thresholds::default(); // 85 / 90
        let mk = |total| ScoreReport {
            dimensions: vec![],
            total,
            comments: vec![],
        };
        assert_eq!(mk(84).verdict(&t), Verdict::NeedsCorrection);
        assert_eq!(mk(85).verdict(&t), Verdict::Confirmed);
        assert_eq!(mk(89).verdict(&t), Verdict::Confirmed);
        assert_eq!(mk(90).verdict(&t), Verdict::AutoPassed);
    }
}
