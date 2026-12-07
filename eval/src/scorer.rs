//! 打分来源抽象：真实模型 / 固定回放 / 确定性桩。
//!
//! 用同步 trait 是为了让 CLI 保持简单：模型后端内部持有 runtime 并 `block_on`，
//! 其余后端是纯函数式实现，测试无需异步。

use crate::dataset::GoldCase;
use opensay_core::{
    parse_report, score_system_prompt, score_user_message, CoachError, Config, DimensionScore,
    Language, ModelEndpoint, Persona, Rubric, ScoreReport, Thresholds, UiLanguage, Verdict,
};
use opensay_model::{score_with_retry, OpenAiClient, RetryPolicy};
use std::cell::RefCell;
use std::collections::HashMap;

pub trait Scorer {
    fn score(&self, case: &GoldCase) -> Result<ScoreReport, CoachError>;
}

fn single(total: u8) -> ScoreReport {
    ScoreReport {
        dimensions: vec![DimensionScore {
            name: "综合".to_string(),
            score: total,
            weight: 1.0,
            comment: None,
        }],
        total,
        comments: vec![],
        ..Default::default()
    }
}

/// 确定性桩：同一句话永远得到同一个分数。
///
/// 适合在没有模型、没有网络时验证 eval 流程本身（例如 CI 冒烟）。
pub struct StubScorer;

impl Scorer for StubScorer {
    fn score(&self, case: &GoldCase) -> Result<ScoreReport, CoachError> {
        let hash: u32 = case.answer.bytes().map(|b| b as u32).sum();
        Ok(single(55 + (hash % 45) as u8))
    }
}

/// 固定回放：按 case id 提供若干条模型原始输出，循环取用。
///
/// 用来确定性地验证「方差计算」「判定一致性」这些逻辑。
pub struct FixtureScorer {
    rubric: Rubric,
    outputs: HashMap<String, Vec<String>>,
    cursor: RefCell<HashMap<String, usize>>,
}

impl FixtureScorer {
    pub fn from_json(rubric: Rubric, raw: &str) -> Result<Self, String> {
        let outputs: HashMap<String, Vec<String>> =
            serde_json::from_str(raw).map_err(|e| format!("解析 fixture 失败: {e}"))?;
        // 空数组会让取样时除零崩溃；这里提前拒绝并说明是哪个用例。
        if let Some((id, _)) = outputs.iter().find(|(_, list)| list.is_empty()) {
            return Err(format!("fixture 用例 {id} 的输出列表为空"));
        }
        Ok(FixtureScorer {
            rubric,
            outputs,
            cursor: RefCell::new(HashMap::new()),
        })
    }
}

impl Scorer for FixtureScorer {
    fn score(&self, case: &GoldCase) -> Result<ScoreReport, CoachError> {
        let list = self
            .outputs
            .get(&case.id)
            .ok_or_else(|| CoachError::Internal(format!("fixture 缺少用例 {}", case.id)))?;
        let mut cursor = self.cursor.borrow_mut();
        let index = *cursor.get(&case.id).unwrap_or(&0);
        // `from_json` 已拒绝空列表，这里仍兜底，避免 panic。
        let raw = list.get(index % list.len().max(1)).ok_or_else(|| {
            CoachError::Internal(format!("fixture 用例 {} 没有可用输出", case.id))
        })?;
        *cursor.entry(case.id.clone()).or_insert(0) = index + 1;
        parse_report(raw, &self.rubric).map_err(CoachError::from)
    }
}

/// 真实模型打分。
pub struct ModelScorer {
    rt: tokio::runtime::Runtime,
    client: OpenAiClient,
    endpoint: ModelEndpoint,
    api_key: Option<String>,
    rubric: Rubric,
    persona: Persona,
    language: Language,
    ui_language: UiLanguage,
    retry: RetryPolicy,
}

impl ModelScorer {
    pub fn new(config: &Config, api_key: Option<String>) -> Result<Self, String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("创建 runtime 失败: {e}"))?;
        let client = OpenAiClient::new().map_err(|e| e.to_string())?;
        Ok(ModelScorer {
            rt,
            client,
            endpoint: config.model.scoring_endpoint(),
            api_key,
            rubric: config.correction.rubric.clone(),
            persona: config.correction.persona.unwrap_or(config.app.persona),
            language: config.app.language,
            ui_language: config.app.ui_language,
            retry: RetryPolicy::default(),
        })
    }
}

impl Scorer for ModelScorer {
    fn score(&self, case: &GoldCase) -> Result<ScoreReport, CoachError> {
        let system = score_system_prompt(
            &self.rubric,
            self.persona,
            self.language,
            self.ui_language,
        );
        let user = score_user_message(&case.topic, &case.answer);
        self.rt
            .block_on(score_with_retry(
                &self.client,
                &self.endpoint,
                self.api_key.as_deref(),
                &system,
                &user,
                &self.rubric,
                self.retry,
            ))
            .map_err(CoachError::from)
    }
}

/// 把一组总分折算成判定，用于报告里的判定分布。
///
/// 判定规则属于 core：这里直接复用 [`ScoreReport::verdict`]，
/// 不再另写一份公式（两份公式迟早会漂移）。
pub fn verdict_of(total: u8, confirm: u8, auto_pass: u8) -> Verdict {
    ScoreReport {
        dimensions: vec![],
        total,
        comments: vec![],
        ..Default::default()
    }
    .verdict(&Thresholds {
        confirm_score: confirm,
        auto_pass_score: auto_pass,
        max_attempts: 3,
    })
}
