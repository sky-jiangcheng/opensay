//! 金标集的数据模型。
//!
//! 一份金标集 = 若干「典型回答 + 期望分数/判定」。
//! 回归时对每条用例重复打分，比较均值与方差，判断模型是否漂移。

use opensay_core::Verdict;
use serde::Deserialize;

fn default_tolerance() -> i32 {
    5
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoldSet {
    pub version: String,
    pub cases: Vec<GoldCase>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GoldCase {
    pub id: String,
    pub topic: String,
    pub answer: String,
    /// 期望总分；不给则只做稳定性检查。
    #[serde(default)]
    pub expect_total: Option<u8>,
    /// 允许的偏差，默认 ±5。
    #[serde(default = "default_tolerance")]
    pub tolerance: i32,
    /// 期望判定：confirmed / auto_passed / needs_correction。
    #[serde(default)]
    pub expect_verdict: Option<String>,
}

impl GoldCase {
    pub fn expected_verdict(&self) -> Option<Verdict> {
        self.expect_verdict.as_deref().and_then(Verdict::parse)
    }
}

impl GoldSet {
    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }

    pub fn load(path: &str) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("读取金标集失败: {e}"))?;
        Self::from_json(&raw).map_err(|e| format!("解析金标集失败: {e}"))
    }
}
