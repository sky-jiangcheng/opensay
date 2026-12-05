//! 练习用例编排：把「配置 + 模型长 IO + Actor 状态」串成完整链路。
//!
//! 与 UI 无关，CLI 与 Tauri 共用同一份实现。Config 由调用方传入（Tauri 从锁里取，
//! CLI 直接读本地文件），避免本层持有锁；模型调用在 Actor 之外完成，长 IO 不占状态通道。
//! 流式输出统一走 token 回调，由调用方决定渲染方式（终端 stdout / Tauri 事件）。

use opensay_core::{
    chat_system_prompt, parse_report, score_system_prompt, score_user_message, CoachError, Config,
    MachineSnapshot, MistakeItem, ModelEndpoint, ProgressOverview, ProgressScore, ScoreReport,
    Secret, Session, SessionExport, SessionFilter, SessionHistory, SessionSort, Thresholds,
    TurnRecord,
};
use opensay_model::{score_with_retry, ChatMessage, OpenAiClient, RetryPolicy};
use std::collections::HashMap;

use crate::{CoachHandle, PersistMeta};

pub struct CoachService {
    model: OpenAiClient,
    coach: CoachHandle,
}

impl CoachService {
    pub fn new(model: OpenAiClient, coach: CoachHandle) -> Self {
        CoachService { model, coach }
    }

    /// 用本地主密钥解密一个密文字段。开发期过渡，生产应换系统钥匙串。
    ///
    /// 主密钥以 `master.key` 文件为真相源（环境变量仅作兜底），
    /// 否则密钥与密文对不上时请求会不带 Authorization 头，服务端返回 401。
    fn decrypt(secret: &Secret) -> Option<String> {
        let master = opensay_core::load_master_key()?;
        secret.expose(&master).ok()
    }

    /// 解析端点密钥；TTS 等非练习链路复用同一份解密逻辑。
    pub fn api_key(endpoint: &ModelEndpoint) -> Option<String> {
        endpoint.api_key.as_ref().and_then(Self::decrypt)
    }

    fn meta(topic: &str, answer: &str, model_id: &str, version: &str) -> PersistMeta {
        PersistMeta {
            topic: if topic.trim().is_empty() {
                "未命名话题".to_string()
            } else {
                topic.to_string()
            },
            answer: answer.to_string(),
            model_id: model_id.to_string(),
            config_version: version.to_string(),
        }
    }

    fn persona(config: &Config) -> opensay_core::Persona {
        config.correction.persona.unwrap_or(config.app.persona)
    }

    // -----------------------------------------------------------------------
    // 会话与状态（纯 Actor 转发）
    // -----------------------------------------------------------------------

    pub async fn start_session(
        &self,
        config: &Config,
        topic: String,
    ) -> Result<Session, CoachError> {
        self.coach
            .start_session(topic, config.version.clone())
            .await
    }

    pub async fn restore(&self, session_id: String) -> Result<MachineSnapshot, CoachError> {
        self.coach.restore(session_id).await
    }

    pub async fn list_sessions(
        &self,
        limit: usize,
        sort: SessionSort,
        filter: SessionFilter,
    ) -> Result<Vec<Session>, CoachError> {
        self.coach.list_sessions(limit, sort, filter).await
    }

    pub async fn search_sessions(
        &self,
        query: String,
        limit: usize,
        sort: SessionSort,
        filter: SessionFilter,
    ) -> Result<Vec<Session>, CoachError> {
        self.coach.search_sessions(query, limit, sort, filter).await
    }

    pub async fn set_session_pinned(
        &self,
        session_id: String,
        pinned: bool,
    ) -> Result<Session, CoachError> {
        self.coach.set_session_pinned(session_id, pinned).await
    }

    pub async fn rename_session(
        &self,
        session_id: String,
        topic: String,
    ) -> Result<Session, CoachError> {
        self.coach.rename_session(session_id, topic).await
    }

    pub async fn delete_session(&self, session_id: String) -> Result<(), CoachError> {
        self.coach.delete_session(session_id).await
    }

    pub async fn export_session(
        &self,
        session_id: String,
        format: String,
    ) -> Result<SessionExport, CoachError> {
        self.coach.export_session(session_id, format).await
    }

    pub async fn low_score_turns(
        &self,
        below: u8,
        limit: usize,
    ) -> Result<Vec<TurnRecord>, CoachError> {
        self.coach.low_score_turns(below, limit).await
    }

    /// 错题本：为低分轮次补上最近一次打分与所属话题。
    /// 同一个会话只查一次历史，避免逐轮 N+1。
    pub async fn list_mistakes(
        &self,
        below: u8,
        limit: usize,
    ) -> Result<Vec<MistakeItem>, CoachError> {
        let turns = self.low_score_turns(below, limit).await?;
        let mut cache: HashMap<String, (String, SessionHistory)> = HashMap::new();
        let mut items = Vec::with_capacity(turns.len());

        for turn in turns {
            if !cache.contains_key(&turn.session_id) {
                let session = self.get_session(turn.session_id.clone()).await?;
                let history = self.session_history(turn.session_id.clone()).await?;
                cache.insert(turn.session_id.clone(), (session.topic, history));
            }
            let (topic, history) = cache.get(&turn.session_id).expect("会话历史刚刚写入缓存");
            let score = history
                .scores
                .iter()
                .filter(|score| score.turn_id == turn.id)
                .max_by_key(|score| score.created_at)
                .cloned();
            items.push(MistakeItem {
                turn,
                score,
                topic: topic.clone(),
            });
        }

        Ok(items)
    }

    /// 跨会话的长期进步数据：按最近会话汇总打分，供进度视图做趋势与维度统计。
    ///
    /// 只返回展示必需字段，避免把全部消息/轮次推给前端；`limit_sessions` 限制扫描范围。
    pub async fn progress_overview(
        &self,
        limit_sessions: usize,
    ) -> Result<ProgressOverview, CoachError> {
        let sessions = self
            .coach
            .list_sessions(
                limit_sessions.max(1),
                SessionSort::Recent,
                SessionFilter::All,
            )
            .await?;
        let mut overview = ProgressOverview {
            sessions: sessions.len(),
            turns: 0,
            scores: Vec::new(),
        };
        for session in &sessions {
            let history = self.coach.session_history(session.id.clone()).await?;
            overview.turns += history.turns.len();
            overview
                .scores
                .extend(history.scores.into_iter().map(|score| ProgressScore {
                    at: score.created_at,
                    total: score.total,
                    dimensions: score.dimensions,
                }));
        }
        overview.scores.sort_by_key(|score| score.at);
        Ok(overview)
    }

    pub async fn snapshot(&self) -> Result<MachineSnapshot, CoachError> {
        self.coach.snapshot().await
    }

    pub async fn submit(&self) -> Result<MachineSnapshot, CoachError> {
        self.coach.submit().await
    }

    pub async fn cancel_submit(&self) -> Result<MachineSnapshot, CoachError> {
        self.coach.cancel_submit().await
    }

    pub async fn record_message(&self, role: String, content: String) -> Result<(), CoachError> {
        self.coach.record_message(role, content).await
    }

    pub async fn session_history(&self, session_id: String) -> Result<SessionHistory, CoachError> {
        self.coach.session_history(session_id).await
    }

    pub async fn get_session(&self, session_id: String) -> Result<Session, CoachError> {
        self.coach.get_session(session_id).await
    }

    /// 进入下一轮；`prompt` 是本轮要回答的问题，通常取老师回复中的追问。
    pub async fn next_turn(&self, prompt: Option<String>) -> Result<MachineSnapshot, CoachError> {
        self.coach.next_turn(prompt).await
    }

    pub async fn reset(&self) -> Result<MachineSnapshot, CoachError> {
        self.coach.reset().await
    }

    pub async fn set_thresholds(&self, thresholds: Thresholds) -> Result<(), CoachError> {
        self.coach.set_thresholds(thresholds).await
    }

    // -----------------------------------------------------------------------
    // 打分（长 IO 在 Actor 之外）
    // -----------------------------------------------------------------------

    /// 直接应用结构化打分。`topic` / `answer` 给出则落库，用于回放。
    pub async fn apply_score(
        &self,
        config: &Config,
        report: ScoreReport,
        topic: Option<String>,
        answer: Option<String>,
    ) -> Result<MachineSnapshot, CoachError> {
        let meta = Self::meta(
            topic.as_deref().unwrap_or(""),
            answer.as_deref().unwrap_or(""),
            &config.model.model_id,
            &config.version,
        );
        self.coach.apply_score(report, meta).await
    }

    /// 模型原始输出 → 按 rubric 解析 → 应用。
    pub async fn apply_raw_score(
        &self,
        config: &Config,
        raw: &str,
        topic: Option<String>,
        answer: Option<String>,
    ) -> Result<MachineSnapshot, CoachError> {
        let report = parse_report(raw, &config.correction.rubric)?;
        self.apply_score(config, report, topic, answer).await
    }

    /// 完整评分链路：组装 Prompt → 带重试调模型 → 投递 Actor 落库。
    pub async fn score_answer(
        &self,
        config: &Config,
        topic: String,
        answer: String,
    ) -> Result<MachineSnapshot, CoachError> {
        let endpoint = config.model.scoring_endpoint();
        let api_key = Self::api_key(&endpoint);
        let rubric = &config.correction.rubric;
        let system = score_system_prompt(rubric, Self::persona(config));
        let user = score_user_message(&topic, &answer);

        tracing::info!(topic = %topic, model = %endpoint.model_id, "开始评分");

        let report = score_with_retry(
            &self.model,
            &endpoint,
            api_key.as_deref(),
            &system,
            &user,
            rubric,
            RetryPolicy::default(),
        )
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, retryable = e.is_retryable(), "评分失败");
            CoachError::from(e)
        })?;

        let meta = Self::meta(&topic, &answer, &endpoint.model_id, &config.version);
        self.coach.apply_score(report, meta).await
    }

    /// 流式对话：逐 token 回调，返回完整文本。调用方决定 token 的渲染方式。
    pub async fn chat_stream<F>(
        &self,
        config: &Config,
        history: Vec<ChatMessage>,
        on_token: F,
    ) -> Result<String, CoachError>
    where
        F: FnMut(&str),
    {
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);

        let mut messages = Vec::with_capacity(history.len() + 1);
        messages.push(ChatMessage::system(chat_system_prompt(Self::persona(
            config,
        ))));
        messages.extend(history);

        self.model
            .chat_stream(&endpoint, api_key.as_deref(), messages, on_token)
            .await
            .map_err(CoachError::from)
    }
}
