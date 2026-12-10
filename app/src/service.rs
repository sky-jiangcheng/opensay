//! 练习用例编排：把「配置 + 模型长 IO + Actor 状态」串成完整链路。
//!
//! 与 UI 无关，CLI 与 Tauri 共用同一份实现。Config 由调用方传入（Tauri 从锁里取，
//! CLI 直接读本地文件），避免本层持有锁；模型调用在 Actor 之外完成，长 IO 不占状态通道。
//! 流式输出统一走 token 回调，由调用方决定渲染方式（终端 stdout / Tauri 事件）。

use opensay_core::{
    boost_paired_system_prompt, boost_paired_user_message, chat_system_prompt,
    coach_feedback_fallback, coach_feedback_prompt, coach_turn_system_prompt,
    coach_turn_user_message, define_word_prompt, define_word_user_message, deviates_from_target,
    hint_system_prompt, hint_user_message, language_retry_hint, level_assessment_prompt,
    level_assessment_user_message, parse_boost_reply, parse_coach_turn, parse_level_assessment,
    parse_report, parse_session_review, parse_translate_reply, parse_word_entry,
    passage_translation_prompt, passage_translation_user_message, score_system_prompt,
    score_user_message, session_review_prompt, session_review_user_message,
    translate_chat_system_prompt, translate_paired_system_prompt, translate_paired_user_message,
    translation_prompt, translation_user_message, writing_polish_system_prompt,
    writing_polish_user_message, BoostReply, CoachError, CoachTurn, Config, LevelAssessment,
    MachineSnapshot, MistakeItem, ModelEndpoint, ProgressOverview, ProgressScore, ScoreReport,
    Secret, Session, SessionExport, SessionFilter, SessionHistory, SessionMode, SessionSort,
    Thresholds, TranslateReply, TurnRecord, WordEntry,
};
use opensay_model::{
    json_with_retry, json_with_retry_messages, score_with_retry, ChatMessage, OpenAiClient,
    RetryPolicy,
};
use std::collections::HashMap;

use crate::{CoachHandle, PersistMeta};

/// 对话流推给调用方的事件。
///
/// 除了增量文本，还有「作废」：模型偶尔把话说成中文，这时会重来一次，
/// 先前推给界面的那半句必须清掉，否则气泡里会留下中文残句。
#[derive(Debug, Clone, Copy)]
pub enum StreamEvent<'a> {
    /// 一段增量文本。
    Token(&'a str),
    /// 先前推送的内容作废，界面应清空当前气泡。
    Reset,
}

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

    fn meta(
        topic: &str,
        answer: &str,
        model_id: &str,
        mode: SessionMode,
        config: &Config,
    ) -> PersistMeta {
        PersistMeta {
            topic: if topic.trim().is_empty() {
                "未命名话题".to_string()
            } else {
                topic.to_string()
            },
            answer: answer.to_string(),
            model_id: model_id.to_string(),
            config_version: config.version.clone(),
            role: config.app.role,
            mode,
            target_language: config.app.language,
            ui_language: config.app.ui_language,
        }
    }

    fn persona(config: &Config) -> opensay_core::Persona {
        config.correction.persona.unwrap_or(config.app.persona)
    }

    /// 当前陪练角色：配置里选了谁就用谁，没选则是默认的老师。
    fn role(config: &Config) -> Option<opensay_core::RoleId> {
        config.app.role
    }

    /// 复盘与水平评估用的端点：走对话端点，但给更大的输出预算。
    ///
    /// 复盘要塞下一整段对话的拆解，默认 1024 token 很容易写到一半被截断。
    fn insight_endpoint(config: &Config) -> ModelEndpoint {
        let mut endpoint = config.model.chat_endpoint();
        endpoint.max_tokens = endpoint.max_tokens.max(2048);
        endpoint
    }

    // -----------------------------------------------------------------------
    // 会话与状态（纯 Actor 转发）
    // -----------------------------------------------------------------------

    pub async fn start_session(
        &self,
        config: &Config,
        topic: String,
        role: Option<opensay_core::RoleId>,
        mode: SessionMode,
    ) -> Result<Session, CoachError> {
        self.coach
            .start_session(
                topic,
                config.version.clone(),
                role,
                mode,
                config.app.language,
                config.app.ui_language,
            )
            .await
    }

    /// 换陪练对象：同步当前会话的角色记录。
    pub async fn set_role(&self, role: Option<opensay_core::RoleId>) -> Result<(), CoachError> {
        self.coach.set_role(role).await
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
                    verdict: score.verdict,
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
        mode: SessionMode,
    ) -> Result<MachineSnapshot, CoachError> {
        let meta = Self::meta(
            topic.as_deref().unwrap_or(""),
            answer.as_deref().unwrap_or(""),
            &config.model.model_id,
            mode,
            config,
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
        mode: SessionMode,
    ) -> Result<MachineSnapshot, CoachError> {
        let report = parse_report(raw, &config.correction.rubric)?;
        self.apply_score(config, report, topic, answer, mode).await
    }

    /// 陪练模式的一次交互：**同一次调用**里拿到打分与对方角色接话。
    ///
    /// 原本是两次往返：先 `score_answer` 打分，再把分数交给对话模型
    /// （`coach_feedback_prompt` + `chat_stream`）生成老师反馈。两次网络 +
    /// 两次推理，用户体感就是「说完话要等半天」。合并成一次 JSON 调用后，
    /// 分数、评语、升级表达与接话同时返回，界面一次填充。
    ///
    /// 返回的 `CoachTurn.report` 由调用方走原有的 `apply_score` 落库，
    /// 状态机与历史记录与旧链路完全一致，只少了一次往返。
    pub async fn coach_turn(
        &self,
        config: &Config,
        topic: &str,
        answer: &str,
        recent: &str,
    ) -> Result<CoachTurn, CoachError> {
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        let rubric = &config.correction.rubric;
        let system = coach_turn_system_prompt(
            rubric,
            Self::persona(config),
            Self::role(config),
            config.app.language,
            config.app.ui_language,
        );
        let user = coach_turn_user_message(topic, answer, recent);

        tracing::info!(topic = %topic, model = %endpoint.model_id, "开始打分+接话（单次交互）");

        let turn = json_with_retry(
            &self.model,
            &endpoint,
            api_key.as_deref(),
            &system,
            &user,
            RetryPolicy::default(),
            |raw| {
                parse_coach_turn(raw, rubric).map_err(|e| opensay_model::ModelError::Truncated {
                    detail: format!("打分+接话结果解析失败：{e}"),
                    hint_max_tokens: None,
                })
            },
        )
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "打分+接话失败");
            CoachError::from(e)
        })?;

        Ok(turn)
    }

    /// 完整评分链路：组装 Prompt → 带重试调模型 → 投递 Actor 落库。
    pub async fn score_answer(
        &self,
        config: &Config,
        topic: String,
        answer: String,
        mode: SessionMode,
    ) -> Result<MachineSnapshot, CoachError> {
        let endpoint = config.model.scoring_endpoint();
        let api_key = Self::api_key(&endpoint);
        let rubric = &config.correction.rubric;
        let system = score_system_prompt(
            rubric,
            Self::persona(config),
            config.app.language,
            config.app.ui_language,
        );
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

        let meta = Self::meta(&topic, &answer, &endpoint.model_id, mode, config);
        self.coach.apply_score(report, meta).await
    }

    /// 查词：问一次模型，拿回一条词典条目。
    ///
    /// 走**对话**端点而不是打分端点：查词要的是「快」，不需要低温度的严苛口径，
    /// 也不该占用打分那条链路。模型返回的 JSON 由 core 负责容错解析。
    pub async fn define_word(&self, config: &Config, word: &str) -> Result<WordEntry, CoachError> {
        let word = word.trim();
        if word.is_empty() {
            return Err(CoachError::Internal("要查的词不能为空".to_string()));
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        let raw = json_with_retry(
            &self.model,
            &endpoint,
            api_key.as_deref(),
            &define_word_prompt(config.app.language, config.app.ui_language),
            &define_word_user_message(word),
            RetryPolicy::default(),
            |text| {
                parse_word_entry(text, word).map_err(|e| match e {
                    // JSON 写到一半断掉 = 输出被截断：按截断处理，好让重试把预算加大。
                    opensay_core::DictionaryError::Parse(detail) => {
                        opensay_model::ModelError::Truncated {
                            detail: format!("模型返回的 JSON 不完整：{detail}"),
                            hint_max_tokens: None,
                        }
                    }
                    other => opensay_model::ModelError::Truncated {
                        detail: other.to_string(),
                        hint_max_tokens: None,
                    },
                })
            },
        )
        .await
        .map_err(CoachError::from)?;
        Ok(raw)
    }

    /// 流式对话：逐 token 回调，返回完整文本。调用方决定 token 的渲染方式。
    ///
    /// **语言兜底**：模型偶尔会滑回别的语言——那这一轮陪练就白费了。
    /// 判定口径由 core 按目标语言给（见 `deviates_from_target`）：偏离就作废这一段、
    /// 明确要求重来一次；只重试一次，再不行就照实返回，不无限打转。
    ///
    /// `mode` 决定「用户能不能说母语」：翻译模式里用户就该讲母语，
    /// 此时不能把中文当成跑偏，所以换一套 system prompt 且**跳过语言兜底**。
    pub async fn chat_stream<F>(
        &self,
        config: &Config,
        history: Vec<ChatMessage>,
        mode: SessionMode,
        mut on_event: F,
    ) -> Result<String, CoachError>
    where
        F: FnMut(StreamEvent),
    {
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);

        let mut messages = Vec::with_capacity(history.len() + 1);
        messages.push(ChatMessage::system(Self::chat_system(config, mode)));
        messages.extend(history);

        let first = self
            .model
            .chat_stream(&endpoint, api_key.as_deref(), messages.clone(), |delta| {
                on_event(StreamEvent::Token(delta))
            })
            .await
            .map_err(CoachError::from)?;

        // reasoning 模型可能把 max_tokens 全花在思考上，content 一段没吐。
        // 流式空回复对用户就是「对方没说话」——用非流式重发一次兜底。
        if first.trim().is_empty() {
            tracing::warn!("流式对话返回空文本，改用非流式重试一次");
            on_event(StreamEvent::Reset);
            let fallback = self
                .model
                .chat_messages(&endpoint, api_key.as_deref(), messages)
                .await
                .map_err(CoachError::from)?;
            if !fallback.is_empty() {
                on_event(StreamEvent::Token(&fallback));
            }
            return Ok(fallback);
        }

        // 翻译模式：用户写母语是设计意图，不是跑偏，别再要求模型重来。
        if mode.needs_translation() || !deviates_from_target(config.app.language, &first) {
            return Ok(first);
        }

        tracing::warn!(
            language = config.app.language.as_str(),
            "对话回复偏离目标语言，作废并重试一次"
        );
        on_event(StreamEvent::Reset);
        let mut retry = messages;
        retry.push(ChatMessage::user(language_retry_hint(config.app.language)));
        let second = self
            .model
            .chat_stream(&endpoint, api_key.as_deref(), retry.clone(), |delta| {
                on_event(StreamEvent::Token(delta))
            })
            .await
            .map_err(CoachError::from)?;
        if second.trim().is_empty() {
            tracing::warn!("语言重试仍返回空文本，改用非流式兜底");
            let fallback = self
                .model
                .chat_messages(&endpoint, api_key.as_deref(), retry)
                .await
                .map_err(CoachError::from)?;
            if !fallback.is_empty() {
                on_event(StreamEvent::Token(&fallback));
            }
            return Ok(fallback);
        }
        if deviates_from_target(config.app.language, &second) {
            tracing::warn!("重试后回复仍偏离目标语言，返回最后一次结果");
        }
        Ok(second)
    }

    /// 对话 system prompt：陪练/自由用「只说目标语言」，翻译用「用户说母语、你说目标语言」。
    fn chat_system(config: &Config, mode: SessionMode) -> String {
        if mode.needs_translation() {
            translate_chat_system_prompt(
                Self::persona(config),
                Self::role(config),
                config.app.language,
                config.app.ui_language,
            )
        } else {
            chat_system_prompt(
                Self::persona(config),
                Self::role(config),
                config.app.language,
            )
        }
    }

    /// 把一句母语翻成目标语言（翻译模式里贴在用户气泡下的那一行）。
    ///
    /// 走**对话**端点而不是打分端点：这是「随手一句口译」，要快、要自然，
    /// 不该占用低温度的打分链路。输出由 core 负责收拾（去引号、去原文复述）。
    pub async fn translate_text(
        &self,
        config: &Config,
        text: &str,
        mode: SessionMode,
    ) -> Result<String, CoachError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(CoachError::Internal("要翻译的内容不能为空".to_string()));
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        tracing::info!(chars = text.chars().count(), "开始翻译用户输入");

        let translated = self
            .model
            .chat(
                &endpoint,
                api_key.as_deref(),
                &translation_prompt(config.app.language, config.app.ui_language),
                &translation_user_message(text),
            )
            .await
            .map_err(CoachError::from)?;

        // 模型偶尔会把原文一起复述出来，或者包上引号；界面只放一行干净译文。
        Ok(normalize_translation(text, &translated, mode))
    }

    /// 整句 / 整段翻译：词典面板的「翻译」页用它。
    ///
    /// 和上面 `translate_text` 的分工：那个只管「用户说的这一句口语」，
    /// 输出一句话；这个要接住任意长度的正文，得保留分段与语域。
    /// 方向由调用方判定后传入，本层不猜。
    pub async fn translate_passage(
        &self,
        config: &Config,
        text: &str,
        into_native: bool,
    ) -> Result<String, CoachError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(CoachError::Internal("要翻译的内容不能为空".to_string()));
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        tracing::info!(chars = text.chars().count(), into_native, "翻译整段文本");

        let translated = self
            .model
            .chat(
                &endpoint,
                api_key.as_deref(),
                &passage_translation_prompt(
                    config.app.language,
                    config.app.ui_language,
                    into_native,
                ),
                &passage_translation_user_message(text),
            )
            .await
            .map_err(CoachError::from)?;

        Ok(tidy_passage(&translated))
    }

    /// 翻译模式的一次调用：**同时**返回译文与角色续聊的回复。
    ///
    /// 译文与对话原本是两条独立请求，界面要等两次往返，容易出现
    /// 「对话内容先出来、译文反而更晚」的卡顿。合并成一次 JSON 调用后，
    /// 译文与回复同源同时返回，界面一次填充，对话更顺。
    ///
    /// 走**对话**端点：这是「随手一句口译 + 接话」，要快、要自然，
    /// 不该占用低温度的打分链路。历史上下文一并带上，译文才符合语境。
    pub async fn translate_chat(
        &self,
        config: &Config,
        history: Vec<ChatMessage>,
        text: &str,
        mode: SessionMode,
    ) -> Result<TranslateReply, CoachError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(CoachError::Internal("要翻译的内容不能为空".to_string()));
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        tracing::info!(chars = text.chars().count(), "开始翻译并续聊");

        let mut messages = Vec::with_capacity(history.len() + 2);
        messages.push(ChatMessage::system(translate_paired_system_prompt(
            Self::persona(config),
            Self::role(config),
            config.app.language,
            config.app.ui_language,
        )));
        messages.extend(history);
        messages.push(ChatMessage::user(translate_paired_user_message(text)));

        let reply = json_with_retry_messages(
            &self.model,
            &endpoint,
            api_key.as_deref(),
            messages,
            RetryPolicy::default(),
            |raw| {
                parse_translate_reply(raw).map_err(|e| opensay_model::ModelError::Truncated {
                    detail: format!("翻译+续聊结果解析失败：{e}"),
                    hint_max_tokens: None,
                })
            },
        )
        .await
        .map_err(CoachError::from)?;

        // 译文仍按翻译模式的老规矩收拾：去引号、去前缀、去原文复述。
        let translation = normalize_translation(text, &reply.translation, mode);
        Ok(TranslateReply {
            translation,
            reply: reply.reply.trim().to_string(),
        })
    }

    /// 助力模式的一次调用：**同时**返回气泡下的更优表达与角色续聊的回复。
    ///
    /// 用户每发一句，模型一次给出「更高级、更地道的表达」并直接接话，
    /// 两件事同源同时返回，界面一次填充；回复里会按语境提出问题引导对话。
    pub async fn boost_chat(
        &self,
        config: &Config,
        history: Vec<ChatMessage>,
        text: &str,
        mode: SessionMode,
    ) -> Result<BoostReply, CoachError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(CoachError::Internal("要助力的内容不能为空".to_string()));
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        tracing::info!(
            mode = mode.as_str(),
            chars = text.chars().count(),
            "开始生成更优表达并续聊"
        );

        let mut messages = Vec::with_capacity(history.len() + 2);
        messages.push(ChatMessage::system(boost_paired_system_prompt(
            Self::persona(config),
            Self::role(config),
            config.app.language,
        )));
        messages.extend(history);
        messages.push(ChatMessage::user(boost_paired_user_message(text)));

        let reply = json_with_retry_messages(
            &self.model,
            &endpoint,
            api_key.as_deref(),
            messages,
            RetryPolicy::default(),
            |raw| {
                parse_boost_reply(raw).map_err(|e| opensay_model::ModelError::Truncated {
                    detail: format!("更优表达+续聊结果解析失败：{e}"),
                    hint_max_tokens: None,
                })
            },
        )
        .await
        .map_err(CoachError::from)?;

        Ok(BoostReply {
            upgrade: reply.upgrade.trim().to_string(),
            reply: reply.reply.trim().to_string(),
        })
    }

    /// Polish one article paragraph into idiomatic English.
    pub async fn polish_paragraph(
        &self,
        config: &Config,
        topic: &str,
        draft: &str,
        previous: Vec<String>,
    ) -> Result<String, CoachError> {
        let draft = draft.trim();
        if draft.is_empty() {
            return Err(CoachError::Internal("The paragraph is empty.".to_string()));
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        let context = Self::recent_paragraphs(previous);
        tracing::info!(chars = draft.chars().count(), "开始润色文章段落");
        let polished = self
            .model
            .chat(
                &endpoint,
                api_key.as_deref(),
                &writing_polish_system_prompt(),
                &writing_polish_user_message(topic, &context, draft),
            )
            .await
            .map_err(CoachError::from)?;
        Ok(polished.trim().to_string())
    }

    /// Keep the article context bounded to the newest paragraphs.
    fn recent_paragraphs(paragraphs: Vec<String>) -> Vec<String> {
        const BUDGET: usize = 4000;
        let mut kept = Vec::new();
        let mut used = 0usize;
        for paragraph in paragraphs.into_iter().rev() {
            let len = paragraph.chars().count();
            if used + len > BUDGET {
                break;
            }
            used += len;
            kept.push(paragraph);
        }
        kept.reverse();
        kept
    }

    /// 生成一条中文提示：陪练里那个说中文的角色（小译）的话。
    ///
    /// 素材来自刚落库的那一轮打分——**不**由调用方转手传进来，
    /// 免得界面上的分数和提示说的不是同一件事。
    pub async fn coach_hint(
        &self,
        config: &Config,
        topic: &str,
        answer: &str,
    ) -> Result<String, CoachError> {
        let Some(report) = self.coach.current_report().await? else {
            return Err(CoachError::Internal(
                "这一轮还没有打分，暂时给不出中文提示".to_string(),
            ));
        };
        let endpoint = config.model.chat_endpoint();
        let api_key = Self::api_key(&endpoint);
        tracing::info!(topic = %topic, "开始生成中文提示");
        let hint = self
            .model
            .chat(
                &endpoint,
                api_key.as_deref(),
                &hint_system_prompt(config.app.language, config.app.ui_language),
                &hint_user_message(topic, answer, &report),
            )
            .await
            .map_err(CoachError::from)?;
        Ok(hint.trim().to_string())
    }

    /// 给老师的反馈消息（英语）。
    ///
    /// 措辞由 core 统一（前端不再自己拼一份），素材取刚落库的那一轮打分，
    /// 免得老师说的和界面上的分数对不上。
    pub async fn coach_feedback_message(
        &self,
        config: &Config,
        topic: &str,
        answer: &str,
    ) -> Result<String, CoachError> {
        match self.coach.current_report().await? {
            Some(report) => Ok(coach_feedback_prompt(
                topic,
                answer,
                &report,
                config.app.language,
                config.app.ui_language,
            )),
            None => Ok(coach_feedback_fallback(topic, answer, config.app.language)),
        }
    }

    // -----------------------------------------------------------------------
    // 复盘与水平评估（长 IO 在 Actor 之外）
    // -----------------------------------------------------------------------

    /// 复盘一段历史对话：把整段拆开看，给出亮点、问题与下一步。
    ///
    /// 打分看的是「这一句」，复盘看的是「整段对话」——所以这里喂给模型的是
    /// 完整记录（每句话 + 那一轮的分数），而不是单句。
    pub async fn analyze_session(
        &self,
        config: &Config,
        session_id: String,
    ) -> Result<opensay_core::SessionReview, CoachError> {
        let session = self.get_session(session_id.clone()).await?;
        let history = self.session_history(session_id).await?;
        if history.messages.is_empty() {
            return Err(CoachError::Internal(
                "这段对话还没有内容，先聊几句再来复盘".to_string(),
            ));
        }

        let transcript = build_transcript(&history);
        let endpoint = Self::insight_endpoint(config);
        let api_key = Self::api_key(&endpoint);
        tracing::info!(topic = %session.topic, "开始复盘对话");

        let review = json_with_retry(
            &self.model,
            &endpoint,
            api_key.as_deref(),
            &session_review_prompt(config.app.language, config.app.ui_language),
            &session_review_user_message(&session.topic, &transcript),
            RetryPolicy::default(),
            |text| {
                parse_session_review(text).map_err(|e| opensay_model::ModelError::Truncated {
                    detail: format!("复盘结果解析失败：{e}"),
                    hint_max_tokens: None,
                })
            },
        )
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "复盘失败");
            CoachError::from(e)
        })?;
        Ok(review)
    }

    /// 评估当前水平，并给出该跟谁练、练什么的建议。
    ///
    /// 素材来自最近的真实练习记录：模型没见过的句子不算数。
    pub async fn assess_level(&self, config: &Config) -> Result<LevelAssessment, CoachError> {
        let samples = self.collect_level_samples(12).await?;
        if samples.is_empty() {
            return Err(CoachError::Internal(
                "还没有可评估的练习记录，先练一轮再来评估".to_string(),
            ));
        }

        let endpoint = Self::insight_endpoint(config);
        let api_key = Self::api_key(&endpoint);
        tracing::info!(samples = samples.len(), "开始评估水平");

        let assessment = json_with_retry(
            &self.model,
            &endpoint,
            api_key.as_deref(),
            &level_assessment_prompt(config.app.language, config.app.ui_language),
            &level_assessment_user_message(&samples),
            RetryPolicy::default(),
            |text| {
                parse_level_assessment(text).map_err(|e| opensay_model::ModelError::Truncated {
                    detail: format!("评估结果解析失败：{e}"),
                    hint_max_tokens: None,
                })
            },
        )
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "水平评估失败");
            CoachError::from(e)
        })?;
        Ok(assessment)
    }

    /// 收集最近的表达与分数，作为水平评估的素材。
    ///
    /// 只取用户说的话与那一轮的总分：老师的回复对「用户什么水平」没有信息量。
    async fn collect_level_samples(&self, limit_sessions: usize) -> Result<String, CoachError> {
        let sessions = self
            .coach
            .list_sessions(
                limit_sessions.max(1),
                SessionSort::Recent,
                SessionFilter::All,
            )
            .await?;
        let mut blocks: Vec<String> = Vec::new();

        for session in sessions {
            let history = self.session_history(session.id.clone()).await?;
            if history.messages.is_empty() {
                continue;
            }
            let mut lines: Vec<String> = Vec::new();
            for message in &history.messages {
                if message.role != "user" {
                    continue;
                }
                let score = history
                    .scores
                    .iter()
                    .filter(|score| score.turn_id == message.turn_id)
                    .max_by_key(|score| score.created_at)
                    .map(|score| score.total);
                let text = message.content.trim();
                if text.is_empty() {
                    continue;
                }
                lines.push(match score {
                    Some(total) => format!("我：{text}（该轮得分 {total}）"),
                    None => format!("我：{text}"),
                });
            }
            if lines.is_empty() {
                continue;
            }
            blocks.push(format!("【会话：{}】\n{}", session.topic, lines.join("\n")));
        }
        Ok(blocks.join("\n\n"))
    }
}

/// 收拾整段译文：去掉代码块栅栏与整体包裹的引号，段落换行原样保留。
///
/// 和 `normalize_translation` 的区别在「保留什么」：那一行译文要压成一句，
/// 这里必须保住模型给的换行，否则多段正文会被粘成一坨。
fn tidy_passage(raw: &str) -> String {
    let trimmed = raw.trim();
    let body = if trimmed.starts_with("```") {
        trimmed
            .lines()
            .filter(|line| !line.trim_start().starts_with("```"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        trimmed.to_string()
    };
    body.trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '「' | '」'))
        .trim()
        .to_string()
}

/// 收拾模型给的译文：去掉包裹引号、去掉「原文：… / 译文：…」这类前缀与复述。
///
/// 界面把译文放在用户气泡下面，当作「这句话用目标语言怎么说」。
/// 模型爱加一句“Sure, here's the translation”或者把原文抄一遍再翻——
/// 那会让气泡下方多出一段比原文还长的噪声，所以在这里统一削掉。
fn normalize_translation(source: &str, raw: &str, mode: SessionMode) -> String {
    if !mode.needs_translation() {
        return raw.trim().to_string();
    }
    let mut text = raw.trim().to_string();

    // 模型常见的整段包裹：代码块、引号、书名号。
    if text.starts_with("```") {
        text = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("```"))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string();
    }
    text = text
        .trim_matches(|c| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '「' | '」' | '`'))
        .trim()
        .to_string();

    // 「Translation: xxx」「译文：xxx」这类前缀：只留冒号后面的那一句。
    for prefix in [
        "Translation:",
        "translation:",
        "译文：",
        "译文:",
        "翻译：",
        "翻译:",
    ] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.trim().to_string();
        }
    }

    // 把原文原样复述一遍（有时还带「原文」标签）——用户已经看见了，不必再抄一遍。
    let source = source.trim();
    if !source.is_empty() {
        text = text
            .lines()
            .filter(|line| {
                let line = line.trim();
                let stripped = line
                    .trim_start_matches("原文：")
                    .trim_start_matches("原文:")
                    .trim_start_matches("Original:")
                    .trim();
                stripped != source && line != source
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string();
    }

    text
}

/// 把一段会话的记录整理成给模型看的文本。
///
/// 老师说的话标成「老师」，用户说的标成「我」；有分数的轮次附上分数，
/// 模型才知道哪一句说得不好。中文提示（小译）单独标名，
/// 免得复盘把它当成对方说的话。
fn build_transcript(history: &SessionHistory) -> String {
    let mut lines: Vec<String> = Vec::new();
    for message in &history.messages {
        let text = message.content.trim();
        if text.is_empty() {
            continue;
        }
        let who = match message.role.as_str() {
            "user" => "我",
            // 译文是「我说的这句话」的另一种语言版本，不是对方说的话。
            "translation" => "我的译文",
            role if role == opensay_core::roles::HINT_ROLE => "小译",
            _ => "老师",
        };
        let score = history
            .scores
            .iter()
            .filter(|score| score.turn_id == message.turn_id)
            .max_by_key(|score| score.created_at)
            .map(|score| score.total);
        lines.push(match (who, score) {
            ("我", Some(total)) => format!("我：{text}（该轮得分 {total}）"),
            (who, _) => format!("{who}：{text}"),
        });
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{normalize_translation, CoachService};
    use opensay_core::SessionMode;

    #[test]
    fn plain_translation_is_kept_as_is() {
        let out = normalize_translation(
            "我上周末去公园了",
            "I went to the park last weekend.",
            SessionMode::Translate,
        );
        assert_eq!(out, "I went to the park last weekend.");
    }

    #[test]
    fn wrapping_quotes_and_code_fences_are_stripped() {
        for raw in [
            "\"I went to the park last weekend.\"",
            "“I went to the park last weekend.”",
            "`I went to the park last weekend.`",
            "```\nI went to the park last weekend.\n```",
        ] {
            let out = normalize_translation("我上周末去公园了", raw, SessionMode::Translate);
            assert_eq!(out, "I went to the park last weekend.", "原文：{raw}");
        }
    }

    #[test]
    fn translation_prefix_is_dropped() {
        let out = normalize_translation(
            "我上周末去公园了",
            "Translation: I went to the park last weekend.",
            SessionMode::Translate,
        );
        assert_eq!(out, "I went to the park last weekend.");
    }

    #[test]
    fn echoed_source_line_is_removed() {
        // 模型有时先抄一遍原文再翻；界面上原文已经在上面的气泡里了。
        let out = normalize_translation(
            "我上周末去公园了",
            "我上周末去公园了\nI went to the park last weekend.",
            SessionMode::Translate,
        );
        assert_eq!(out, "I went to the park last weekend.");
    }

    #[test]
    fn non_translate_modes_are_left_untouched() {
        // 这条清洗只服务于翻译气泡：别的模式传进来什么就返回什么。
        let raw = "Translation: whatever the model said.";
        assert_eq!(normalize_translation("原文", raw, SessionMode::Coach), raw);
    }

    #[test]
    fn empty_model_output_stays_empty() {
        // 空译文要让调用方判断成失败（显示「没翻出来」），不能凭空造一句。
        assert_eq!(
            normalize_translation("我上周末去公园了", "   ", SessionMode::Translate),
            ""
        );
    }

    #[test]
    fn article_context_keeps_newest_paragraphs() {
        let kept = CoachService::recent_paragraphs(vec![
            "A".repeat(3999),
            "B".to_string(),
            "C".to_string(),
        ]);
        assert_eq!(kept, vec!["B".to_string(), "C".to_string()]);
    }
}
