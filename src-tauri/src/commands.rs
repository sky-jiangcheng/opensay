//! Tauri 接入层：只做「取配置 → 调 opensay-app 编排 → 把结果交给前端」。
//! 业务规则与模型调用都在 `CoachService`，这里不重复实现。
//! 所有命令统一返回 [`ErrorPayload`]：`{ code, message, retryable }`。

use opensay_app::{CoachService, StreamEvent};
use opensay_core::{
    build_provider_config, ensure_master_key, expand_tilde, AsrEngine, AsrError, AsrResult,
    AsrTranscriber, BoostReply, ChatOverride, CoachError, CoachTurn, Config, ErrorPayload,
    Language, LevelAssessment, MachineSnapshot, MistakeItem, Persona, ProgressOverview,
    ProviderConfigRequest, ProviderId, ProviderInfo, RoleId, RoleInfo, ScoreReport, Session,
    SessionExport, SessionFilter, SessionHistory, SessionMode, SessionReview, SessionSort,
    Thresholds, TranslateReply, TtsEngine, TtsRequest, TtsSynthesizer, TurnRecord, UiLanguage,
    WordEntry,
};
use opensay_model::{ChatMessage, HttpAsrEngine, HttpTtsEngine, OpenAiClient};
use tauri::State;

use crate::AppState;

fn lock_err(e: impl std::fmt::Display) -> CoachError {
    CoachError::Internal(format!("配置锁异常: {e}"))
}

// ---------------------------------------------------------------------------
// 配置
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> Result<Config, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?;
    Ok(config.clone())
}

/// 启动降级（例如数据库只落在内存）必须可见，不能只在日志里出现。
#[tauri::command]
pub fn startup_warnings(state: State<'_, AppState>) -> Vec<String> {
    state.startup_warnings.clone()
}

/// 对话角色注册表：桌面端用它渲染角色选择器与场景话题。
///
/// 话题跟随目标语言，所以从 state 里取当前配置，而不是让前端再传一份。
#[tauri::command]
pub fn list_roles(state: State<'_, AppState>) -> Vec<RoleInfo> {
    let language = state
        .config
        .lock()
        .map(|cfg| cfg.app.language)
        .unwrap_or_default();
    opensay_core::role_infos(language)
}

/// 换陪练对象：写入配置并同步当前会话的角色记录。
#[tauri::command]
pub async fn set_role(
    state: State<'_, AppState>,
    role: Option<RoleId>,
) -> Result<Config, ErrorPayload> {
    let mut config = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };
    config.app.role = role;
    opensay_core::save_config_file(&config).map_err(CoachError::from)?;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    state.service.set_role(role).await?;
    Ok(config)
}

/// 界面与提示语言：界面切语言时即时落盘，提示词与 CLI 立刻跟上。
///
/// 不放在 `save_settings` 里：界面语言是「点一下就该生效」的开关，
/// 走整份设置保存会把模型、阈值一起重写一遍。
#[tauri::command]
pub async fn save_ui_language(
    state: State<'_, AppState>,
    ui_language: UiLanguage,
) -> Result<Config, ErrorPayload> {
    let mut config = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };
    config.app.ui_language = ui_language;
    config.validate()?;
    opensay_core::save_config_file(&config).map_err(CoachError::from)?;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    Ok(config)
}

/// 切目标语言：会话与当前设置不一致时，一键把练习语言对齐到会话的语言。
///
/// 与 `save_ui_language` 分开：目标语言会连带换掉预设 rubric 与音色 locale，
/// 所以走 `Config::set_target_language`，而不是只改一个字段。
#[tauri::command]
pub async fn save_target_language(
    state: State<'_, AppState>,
    target_language: Language,
) -> Result<Config, ErrorPayload> {
    let mut config = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };
    config.set_target_language(target_language);
    config.validate()?;
    opensay_core::save_config_file(&config).map_err(CoachError::from)?;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    Ok(config)
}

/// 供应商注册表：桌面端用它渲染下拉、展示名与注意事项。
///
/// 注册表在后端是唯一事实来源，前端不再自带一份会过期的副本。
#[tauri::command]
pub fn list_providers() -> Vec<ProviderInfo> {
    opensay_core::providers::provider_infos()
}

/// 拉取供应商可用的模型列表，供设置页「选择模型」下拉使用。
///
/// 服务端不支持 `/models` 时返回错误，调用方回退到手动输入模型 ID——
/// 配置流程不能因为这一条可选能力而卡住。
#[tauri::command]
pub async fn list_models(
    base_url: String,
    api_key: Option<String>,
) -> Result<Vec<String>, ErrorPayload> {
    let client = OpenAiClient::new().map_err(|e| ErrorPayload::from(CoachError::from(e)))?;
    client
        .list_models(&base_url, api_key.as_deref())
        .await
        .map_err(|e| ErrorPayload::from(CoachError::from(e)))
}

/// 只探端点 TCP 连不连得上：不开模型请求、不花额度。
///
/// 用来在用户开口之前就告诉他「模型根本没连上」——本地优先的产品里，
/// 模型不可达等于整个练习不可用，不能等打完一句再报错。
/// 不判断供应商是否支持 `/models`，所以不会把「自定义端点」误判成故障。
#[tauri::command]
pub async fn probe_endpoint(base_url: String) -> Result<bool, ErrorPayload> {
    use std::time::Duration;
    use tokio::net::TcpStream;

    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    // 从 URL 里抠出 host:port，缺端口时按协议补默认值。
    let without_scheme = trimmed.split("://").nth(1).unwrap_or(trimmed);
    let host_port = without_scheme.split('/').next().unwrap_or(without_scheme);
    let host_port = if host_port.contains(':') {
        host_port.to_string()
    } else if trimmed.starts_with("https://") {
        format!("{host_port}:443")
    } else {
        format!("{host_port}:80")
    };
    match tokio::time::timeout(Duration::from_millis(1200), TcpStream::connect(&host_port)).await {
        Ok(Ok(_)) => Ok(true),
        _ => Ok(false),
    }
}

/// 保存配置前先校验；阈值变化会同步给 Actor。
#[tauri::command]
pub async fn save_config(state: State<'_, AppState>, config: Config) -> Result<(), ErrorPayload> {
    config.validate()?;
    let thresholds = config.correction.thresholds;
    // 与 `save_preferences` 保持一致：配置必须落盘，否则重启后设置全部丢失。
    opensay_core::save_config_file(&config).map_err(CoachError::from)?;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config;
    }
    state.service.set_thresholds(thresholds).await?;
    Ok(())
}

/// 桌面设置里的练习策略与语音选项；只改这些字段，模型配置保持不动。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn save_preferences(
    state: State<'_, AppState>,
    persona: Persona,
    confirm_score: u8,
    auto_pass_score: u8,
    max_attempts: u32,
    tts_enabled: bool,
    tts_engine: TtsEngine,
    asr_enabled: bool,
    asr_engine: AsrEngine,
    asr_language: Option<String>,
) -> Result<Config, ErrorPayload> {
    let mut config = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };
    config.app.persona = persona;
    config.correction.persona = Some(persona);
    config.correction.thresholds = Thresholds {
        confirm_score,
        auto_pass_score,
        max_attempts,
    };
    config.tts.enabled = tts_enabled;
    config.tts.engine = tts_engine;
    config.asr.enabled = asr_enabled;
    config.asr.engine = asr_engine;
    config.asr.language = asr_language
        .map(|lang| lang.trim().to_string())
        .filter(|lang| !lang.is_empty());
    config.validate()?;

    opensay_core::save_config_file(&config).map_err(CoachError::from)?;
    let thresholds = config.correction.thresholds;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    state.service.set_thresholds(thresholds).await?;
    Ok(config)
}

/// 长期进步数据：跨会话汇总打分，供桌面端趋势视图使用。
#[tauri::command]
pub async fn progress_overview(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<ProgressOverview, ErrorPayload> {
    Ok(state
        .service
        .progress_overview(limit.unwrap_or(200))
        .await?)
}

#[tauri::command]
pub fn validate_config(config: Config) -> Result<(), ErrorPayload> {
    config.validate()?;
    Ok(())
}

#[tauri::command]
pub fn save_config_file(state: State<'_, AppState>, path: String) -> Result<(), ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?;
    let text = config.to_pretty_json().map_err(CoachError::from)?;
    let path = expand_tilde(&path);
    if let Some(parent) = std::path::Path::new(&path).parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CoachError::Internal(format!("创建配置目录失败: {e}")))?;
    }
    std::fs::write(path, text).map_err(|e| CoachError::Internal(format!("写入配置失败: {e}")))?;
    Ok(())
}

#[tauri::command]
pub async fn load_config_file(
    state: State<'_, AppState>,
    path: String,
) -> Result<Config, ErrorPayload> {
    let config = Config::load(expand_tilde(&path)).map_err(CoachError::from)?;
    let thresholds = config.correction.thresholds;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    state.service.set_thresholds(thresholds).await?;
    Ok(config)
}

/// 桌面端配置向导入口：参数与 CLI 向导等价，复用同一套构造与校验。
///
/// 参数个数由前端 `invoke` 的入参决定（与 `save_preferences` 同理），
/// 因此这里放行 clippy 的参数数量检查。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn configure_provider(
    state: State<'_, AppState>,
    provider: ProviderId,
    model_id: String,
    api_key: Option<String>,
    base_url: Option<String>,
    temperature: Option<f32>,
    chat_model_id: Option<String>,
    chat_temperature: Option<f32>,
) -> Result<Config, ErrorPayload> {
    let master = ensure_master_key();
    let base = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };
    let chat = build_chat_override(
        base.model.chat.as_ref(),
        chat_model_id.as_deref(),
        chat_temperature,
    );
    let config = build_provider_config(
        &base,
        ProviderConfigRequest {
            provider,
            model_id: &model_id,
            api_key: api_key.as_deref(),
            base_url,
            temperature: temperature.unwrap_or(base.model.temperature),
            chat,
        },
        &master,
    )
    .map_err(CoachError::from)?;

    // 落盘：CLI 与桌面端共用同一份配置，重启后仍然生效。
    opensay_core::save_config_file(&config).map_err(CoachError::from)?;

    let thresholds = config.correction.thresholds;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    state.service.set_thresholds(thresholds).await?;
    Ok(config)
}

/// 桌面设置一次保存：模型、练习策略、语音合并成一次校验、一次落盘。
///
/// 分成 `configure_provider` + `save_preferences` 两条命令时，前一条成功、后一条失败
/// 会留下「模型已写盘、阈值没写」的半截状态，界面却只显示一行错误。
/// 设置面板是一次性提交的表单，所以这里必须原子。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn save_settings(
    state: State<'_, AppState>,
    provider: ProviderId,
    model_id: String,
    api_key: Option<String>,
    base_url: Option<String>,
    temperature: Option<f32>,
    chat_model_id: Option<String>,
    chat_temperature: Option<f32>,
    persona: Persona,
    language: Option<Language>,
    confirm_score: u8,
    auto_pass_score: u8,
    max_attempts: u32,
    tts_enabled: bool,
    tts_engine: TtsEngine,
    asr_enabled: bool,
    asr_engine: AsrEngine,
    asr_language: Option<String>,
    role: Option<RoleId>,
) -> Result<Config, ErrorPayload> {
    let master = ensure_master_key();
    let base = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };
    let chat = build_chat_override(
        base.model.chat.as_ref(),
        chat_model_id.as_deref(),
        chat_temperature,
    );
    let mut config = build_provider_config(
        &base,
        ProviderConfigRequest {
            provider,
            model_id: &model_id,
            api_key: api_key.as_deref(),
            base_url,
            temperature: temperature.unwrap_or(base.model.temperature),
            chat,
        },
        &master,
    )
    .map_err(CoachError::from)?;

    config.app.persona = persona;
    config.correction.persona = Some(persona);
    config.correction.thresholds = Thresholds {
        confirm_score,
        auto_pass_score,
        max_attempts,
    };
    if let Some(language) = language {
        // 语言、音色 locale、预设 rubric 一起切；用户自定义的 rubric 不受影响。
        config.set_target_language(language);
    }
    config.app.role = role;
    config.tts.enabled = tts_enabled;
    config.tts.engine = tts_engine;
    config.asr.enabled = asr_enabled;
    config.asr.engine = asr_engine;
    config.asr.language = asr_language
        .map(|lang| lang.trim().to_string())
        .filter(|lang| !lang.is_empty());

    // 一次校验：任何一项不合法都不落盘。
    config.validate()?;
    opensay_core::save_config_file(&config).map_err(CoachError::from)?;

    let thresholds = config.correction.thresholds;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    state.service.set_thresholds(thresholds).await?;
    Ok(config)
}

/// 合并对话模型覆盖：只改明确给出的字段，其余保持原样。
///
/// 旧实现把整个覆盖对象整体替换掉，于是「打开设置 → 只改达标线 → 保存」
/// 也会把已配置的对话模型与对话温度一并清空——用户没碰过的字段不该被静默改写。
///
/// 语义（设置面板的表单是状态来源，每次保存都描述目标状态）：
/// - `model_id = None`：不动现有模型名；`Some("")`：清除（回落跟随打分模型）；
/// - `temperature = None`：清除（回落跟随打分模型的温度）；`Some(t)`：设置。
///
/// 覆盖里没有任何实质字段时整体置空，配置文件不堆语义为空的残留。
fn build_chat_override(
    existing: Option<&ChatOverride>,
    model_id: Option<&str>,
    temperature: Option<f32>,
) -> Option<ChatOverride> {
    let mut chat = existing.cloned().unwrap_or_default();
    if let Some(id) = model_id {
        let trimmed = id.trim();
        chat.model_id = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    chat.temperature = temperature;
    if chat.is_effectively_empty() {
        None
    } else {
        Some(chat)
    }
}

// ---------------------------------------------------------------------------
// 状态机
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_snapshot(state: State<'_, AppState>) -> Result<MachineSnapshot, ErrorPayload> {
    Ok(state.service.snapshot().await?)
}

#[tauri::command]
pub async fn submit_answer(state: State<'_, AppState>) -> Result<MachineSnapshot, ErrorPayload> {
    Ok(state.service.submit().await?)
}

/// 评分链路失败时撤销提交，让用户可以直接重试。
#[tauri::command]
pub async fn cancel_submit(state: State<'_, AppState>) -> Result<MachineSnapshot, ErrorPayload> {
    Ok(state.service.cancel_submit().await?)
}

/// 记录一条对话消息（用户在助力模式的发言或老师回复），供恢复会话使用。
#[tauri::command]
pub async fn record_message(
    state: State<'_, AppState>,
    role: String,
    content: String,
) -> Result<(), ErrorPayload> {
    Ok(state.service.record_message(role, content).await?)
}

#[tauri::command]
pub async fn next_turn(
    state: State<'_, AppState>,
    prompt: Option<String>,
) -> Result<MachineSnapshot, ErrorPayload> {
    Ok(state.service.next_turn(prompt).await?)
}

#[tauri::command]
pub async fn reset_practice(state: State<'_, AppState>) -> Result<MachineSnapshot, ErrorPayload> {
    Ok(state.service.reset().await?)
}

/// 直接应用结构化打分。`topic` / `answer` 可选：给出则落库，用于金标回放。
#[tauri::command]
pub async fn apply_score(
    state: State<'_, AppState>,
    report: ScoreReport,
    topic: Option<String>,
    answer: Option<String>,
    mode: Option<String>,
) -> Result<MachineSnapshot, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .apply_score(&config, report, topic, answer, parse_mode(mode))
        .await?)
}

/// 传入模型原始输出，内部按 rubric 解析后应用。
#[tauri::command]
pub async fn apply_raw_score(
    state: State<'_, AppState>,
    raw: String,
    topic: Option<String>,
    answer: Option<String>,
    mode: Option<String>,
) -> Result<MachineSnapshot, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .apply_raw_score(&config, &raw, topic, answer, parse_mode(mode))
        .await?)
}

/// 解析会话模式；缺省或认不出来时回退到陪练模式。
fn parse_mode(mode: Option<String>) -> SessionMode {
    mode.as_deref()
        .and_then(SessionMode::parse)
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// 模型链路（编排在 CoachService）
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn score_answer(
    state: State<'_, AppState>,
    topic: String,
    answer: String,
    mode: Option<String>,
) -> Result<MachineSnapshot, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .score_answer(&config, topic, answer, parse_mode(mode))
        .await?)
}

/// 复盘一段历史对话：整段拆开看，给出亮点、问题与下一步建议。
#[tauri::command]
pub async fn analyze_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<SessionReview, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state.service.analyze_session(&config, session_id).await?)
}

/// 评估当前水平，并给出该跟谁练、练什么的建议。
#[tauri::command]
pub async fn assess_level(state: State<'_, AppState>) -> Result<LevelAssessment, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state.service.assess_level(&config).await?)
}

/// 查词：问一次模型，拿回一条词典条目。
#[tauri::command]
pub async fn define_word(
    state: State<'_, AppState>,
    word: String,
) -> Result<WordEntry, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state.service.define_word(&config, &word).await?)
}

/// 流式对话：逐 token 通过 `opensay://token` 事件推给前端，返回完整文本。
///
/// 模型说成中文时会重来一次，这时推 `opensay://chat-reset` 让前端清掉
/// 已经显示出来的那半句中文。`mode` 缺省按陪练处理；翻译模式不判语言偏离，
/// 因为那里用户本来就该写母语。
#[tauri::command]
pub async fn chat_stream(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    history: Vec<ChatMessage>,
    mode: Option<String>,
) -> Result<String, ErrorPayload> {
    use tauri::Emitter;

    let config = state.config.lock().map_err(lock_err)?.clone();
    let full = state
        .service
        .chat_stream(&config, history, parse_mode(mode), |event| match event {
            StreamEvent::Token(delta) => {
                // 推送失败不能让整段回复静默丢失：记一条日志，便于排查「模型不回话」。
                if let Err(e) = app.emit("opensay://token", delta) {
                    tracing::warn!(error = %e, "推送流式 token 失败，前端可能收不到这段增量");
                }
            }
            StreamEvent::Reset => {
                if let Err(e) = app.emit("opensay://chat-reset", ()) {
                    tracing::warn!(error = %e, "推送重置事件失败，前端可能留着半句中文");
                }
            }
        })
        .await?;
    Ok(full)
}

/// 翻译模式：把用户这句母语翻成目标语言，贴在气泡下方。
///
/// 保留为单点翻译能力；翻译模式的对话主链路走 [`translate_chat`]，
/// 译文与回复合并成一次调用，避免两者先后不齐。
#[tauri::command]
pub async fn translate_text(
    state: State<'_, AppState>,
    text: String,
    mode: Option<String>,
) -> Result<String, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .translate_text(&config, &text, parse_mode(mode))
        .await?)
}

/// 整句 / 整段翻译：词典面板「翻译」页用，方向由前端按原文判定后传入。
#[tauri::command]
pub async fn translate_passage(
    state: State<'_, AppState>,
    text: String,
    into_native: bool,
) -> Result<String, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .translate_passage(&config, &text, into_native)
        .await?)
}

/// 陪练模式的一次交互：同一次调用里拿到打分与对方角色接话。
///
/// 原本打分与接话是两次往返（先打分、再把分数交给对话模型），
/// 合并后用户只等一次推理，界面一次拿到分数、评语与老师回复。
#[tauri::command]
pub async fn coach_turn(
    state: State<'_, AppState>,
    topic: String,
    answer: String,
    recent: Option<String>,
) -> Result<CoachTurn, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .coach_turn(&config, &topic, &answer, recent.as_deref().unwrap_or(""))
        .await?)
}

/// 翻译模式的一次调用：同时返回译文与角色续聊的回复。
///
/// 译文与对话合并成一次推理，二者同时返回，不再出现「对话内容先出、
/// 译文反而更晚」的卡顿。
#[tauri::command]
pub async fn translate_chat(
    state: State<'_, AppState>,
    history: Vec<ChatMessage>,
    text: String,
    mode: Option<String>,
) -> Result<TranslateReply, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .translate_chat(&config, history, &text, parse_mode(mode))
        .await?)
}

/// 助力模式的一次调用：同时返回气泡下的更优表达与角色续聊的回复。
///
/// 用户每发一句，模型一次给出更高级、更地道的表达并直接接话。
#[tauri::command]
pub async fn boost_chat(
    state: State<'_, AppState>,
    history: Vec<ChatMessage>,
    text: String,
    mode: Option<String>,
) -> Result<BoostReply, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .boost_chat(&config, history, &text, parse_mode(mode))
        .await?)
}

/// Polish one article paragraph into idiomatic English.
#[tauri::command]
pub async fn polish_paragraph(
    state: State<'_, AppState>,
    topic: String,
    draft: String,
    previous: Option<Vec<String>>,
) -> Result<String, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .polish_paragraph(&config, &topic, &draft, previous.unwrap_or_default())
        .await?)
}

/// 中文提示：陪练里那个说中文的角色（小译）给这一轮的中文提示。
#[tauri::command]
pub async fn coach_hint(
    state: State<'_, AppState>,
    topic: String,
    answer: String,
) -> Result<String, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state.service.coach_hint(&config, &topic, &answer).await?)
}

/// 给老师的反馈消息（目标语言）：带上这一轮的评分。
///
/// 措辞由 core 统一生成，前端不再自己拼一份——两份文案迟早会漂。
#[tauri::command]
pub async fn coach_feedback_message(
    state: State<'_, AppState>,
    topic: String,
    answer: String,
) -> Result<String, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .coach_feedback_message(&config, &topic, &answer)
        .await?)
}

/// 角色开口的第一句话（目标语言），带上话题。
#[tauri::command]
pub async fn chat_opening(
    state: State<'_, AppState>,
    topic: String,
) -> Result<String, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(opensay_core::opening_line(
        config.app.role,
        config.app.language,
        &topic,
    ))
}

// ---------------------------------------------------------------------------
// 会话
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn start_session(
    state: State<'_, AppState>,
    topic: String,
    role: Option<RoleId>,
    mode: Option<String>,
) -> Result<Session, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    // 角色没显式给就用配置里当前选的人。
    let role = role.or(config.app.role);
    Ok(state
        .service
        .start_session(&config, topic, role, parse_mode(mode))
        .await?)
}

#[tauri::command]
pub async fn restore_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<MachineSnapshot, ErrorPayload> {
    Ok(state.service.restore(session_id).await?)
}

/// 恢复会话时读取完整历史（轮次 / 消息 / 打分）。
#[tauri::command]
pub async fn get_session_history(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<SessionHistory, ErrorPayload> {
    Ok(state.service.session_history(session_id).await?)
}

#[tauri::command]
pub async fn list_sessions(
    state: State<'_, AppState>,
    limit: usize,
    sort: Option<String>,
    filter: Option<String>,
) -> Result<Vec<Session>, ErrorPayload> {
    let sort = parse_sort(sort)?;
    let filter = parse_filter(filter, confirm_threshold(&state)?)?;
    Ok(state.service.list_sessions(limit, sort, filter).await?)
}

/// 解析排序参数；缺省或空串回退到最近优先。
fn parse_sort(sort: Option<String>) -> Result<SessionSort, ErrorPayload> {
    let raw = sort.unwrap_or_default();
    SessionSort::parse(&raw)
        .ok_or_else(|| ErrorPayload::from(CoachError::Internal(format!("不支持的排序方式: {raw}"))))
}

/// 当前配置的达标线，作为「有低分」筛选阈值。
fn confirm_threshold(state: &State<'_, AppState>) -> Result<u8, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?;
    Ok(config.correction.thresholds.confirm_score)
}

/// 解析筛选条件；`recent` 固定为最近 7 天。
///
/// `coach` / `boost` / `translate` 是**模式**筛选：三种模式是三段独立的对话，
/// 界面切模式时靠它找出那一段最近的历史。`free` 是助力模式的旧名，一并认。
fn parse_filter(filter: Option<String>, confirm: u8) -> Result<SessionFilter, ErrorPayload> {
    let raw = filter.unwrap_or_default();
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "all" => Ok(SessionFilter::All),
        "pinned" => Ok(SessionFilter::Pinned),
        "low_score" => Ok(SessionFilter::LowScore(confirm)),
        "coach" => Ok(SessionFilter::Mode(SessionMode::Coach)),
        "boost" | "free" => Ok(SessionFilter::Mode(SessionMode::Boost)),
        "translate" => Ok(SessionFilter::Mode(SessionMode::Translate)),
        "writing" => Ok(SessionFilter::Mode(SessionMode::Writing)),
        "recent" => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Ok(SessionFilter::Since(now - 7 * 86_400_000))
        }
        other => Err(ErrorPayload::from(CoachError::Internal(format!(
            "不支持的筛选条件: {other}"
        )))),
    }
}

/// 置顶 / 取消置顶会话。
#[tauri::command]
pub async fn set_session_pinned(
    state: State<'_, AppState>,
    session_id: String,
    pinned: bool,
) -> Result<Session, ErrorPayload> {
    Ok(state.service.set_session_pinned(session_id, pinned).await?)
}

/// 错题本：低于阈值的轮次。
#[tauri::command]
pub async fn low_score_turns(
    state: State<'_, AppState>,
    below: u8,
    limit: usize,
) -> Result<Vec<TurnRecord>, ErrorPayload> {
    Ok(state.service.low_score_turns(below, limit).await?)
}

/// 错题本条目：低分轮次 + 最近一次打分 + 话题。
#[tauri::command]
pub async fn list_mistakes(
    state: State<'_, AppState>,
    below: u8,
    limit: usize,
) -> Result<Vec<MistakeItem>, ErrorPayload> {
    Ok(state.service.list_mistakes(below, limit).await?)
}

#[tauri::command]
pub async fn get_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Session, ErrorPayload> {
    Ok(state.service.get_session(session_id).await?)
}

/// 按话题搜索会话（空串等价于最近列表）。
#[tauri::command]
pub async fn search_sessions(
    state: State<'_, AppState>,
    query: String,
    limit: usize,
    sort: Option<String>,
    filter: Option<String>,
) -> Result<Vec<Session>, ErrorPayload> {
    let sort = parse_sort(sort)?;
    let filter = parse_filter(filter, confirm_threshold(&state)?)?;
    Ok(state
        .service
        .search_sessions(query, limit, sort, filter)
        .await?)
}

#[tauri::command]
pub async fn rename_session(
    state: State<'_, AppState>,
    session_id: String,
    topic: String,
) -> Result<Session, ErrorPayload> {
    Ok(state.service.rename_session(session_id, topic).await?)
}

#[tauri::command]
pub async fn delete_session(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), ErrorPayload> {
    Ok(state.service.delete_session(session_id).await?)
}

/// 导出会话：`format` 支持 `markdown` / `md` / `json`。
#[tauri::command]
pub async fn export_session(
    state: State<'_, AppState>,
    session_id: String,
    format: String,
) -> Result<SessionExport, ErrorPayload> {
    Ok(state.service.export_session(session_id, format).await?)
}

// ---------------------------------------------------------------------------
// TTS（Phase 2）— 朗读，事件分流
// ---------------------------------------------------------------------------

/// 朗读文本。
/// - `browser`：`opensay://tts` 事件 → Web Speech API；
/// - `openai` / `azure`：Rust 调 `/audio/speech`，`opensay://tts-audio` 事件推 base64；
/// - `edge`：需要 WebSocket，当前未实现。
#[tauri::command]
pub async fn tts_speak(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<(), ErrorPayload> {
    use base64::Engine as _;
    use tauri::Emitter;

    // 先取出需要的配置并**释放锁**：后面的 HTTP 是阻塞的，不能占着锁跑，
    // 否则其它读配置的指令会全程排队。
    let (tts_cfg, voice, lang, endpoint, api_key) = {
        let config = state.config.lock().map_err(lock_err)?;
        if !config.tts.enabled {
            return Err(CoachError::Internal("朗读已在设置中关闭".to_string()).into());
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = CoachService::api_key(&endpoint);
        let language = config.app.language;
        // 音色按目标语言选：拿英语音色读日语会读出外语口音。
        let voice = config.tts.voice_for(language).map(str::to_string);
        let lang = config
            .app
            .voice_locale
            .clone()
            .unwrap_or_else(|| language.voice_locale().to_string());
        (config.tts.clone(), voice, lang, endpoint, api_key)
    };
    let request = TtsRequest {
        text,
        voice,
        lang: Some(lang),
        rate: tts_cfg.rate,
        pitch: tts_cfg.pitch,
    };
    request.validate()?;

    match tts_cfg.engine {
        TtsEngine::Browser => {
            app.emit("opensay://tts", request)
                .map_err(|e| CoachError::Internal(format!("推送 TTS 事件失败: {e}")))?;
            Ok(())
        }
        TtsEngine::Edge => Err(CoachError::Internal(
            "Edge TTS 尚未实现（需要 WebSocket 客户端）".to_string(),
        )
        .into()),
        TtsEngine::Openai | TtsEngine::Azure => {
            let voice = request.voice.clone();
            // 合成走阻塞 HTTP，放到阻塞线程池，避免卡住主线程。
            let audio = tokio::task::spawn_blocking(move || {
                let engine = HttpTtsEngine::new(&endpoint, voice.as_deref(), api_key)?;
                engine.synthesize(&request)
            })
            .await
            .map_err(|e| -> ErrorPayload {
                CoachError::Internal(format!("朗读任务失败: {e}")).into()
            })?
            .map_err(|e| -> ErrorPayload { CoachError::from(e).into() })?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(&audio);
            app.emit("opensay://tts-audio", encoded)
                .map_err(|e| CoachError::Internal(format!("推送 TTS 音频失败: {e}")))?;
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// ASR（Phase 2.5）— 语音转文本
// ---------------------------------------------------------------------------

/// 识别 base64 音频并返回文本。
///
/// 浏览器引擎在 WebView 内完成，不走这里；`http` / `custom` 复用识别端点，
/// 结果只作为文本回给前端，后续仍由用户确认后走原有 `submit_answer` 链路。
#[tauri::command]
pub async fn asr_transcribe(
    state: State<'_, AppState>,
    audio: String,
) -> Result<AsrResult, ErrorPayload> {
    use base64::Engine as _;

    // 同 TTS：先取配置释放锁，再做阻塞的识别请求。
    let (base_url, model_id, api_key, language, timeout_secs) = {
        let config = state.config.lock().map_err(lock_err)?;
        let asr_cfg = config.asr.clone();
        if !asr_cfg.enabled {
            return Err(CoachError::Internal("语音识别已在配置中关闭".to_string()).into());
        }
        if matches!(asr_cfg.engine, AsrEngine::Browser) {
            return Err(
                CoachError::from(AsrError::UnsupportedEngine("browser".to_string())).into(),
            );
        }

        let model_endpoint = config.model.chat_endpoint();
        let base_url = asr_cfg
            .base_url
            .clone()
            .unwrap_or_else(|| model_endpoint.base_url.clone());
        let model_id = asr_cfg
            .model_id
            .clone()
            .unwrap_or_else(|| "whisper-1".to_string());
        let api_key = match asr_cfg.api_key.as_ref() {
            Some(secret) => {
                opensay_core::load_master_key().and_then(|master| secret.expose(&master).ok())
            }
            None => CoachService::api_key(&model_endpoint),
        };
        let language = asr_cfg.language.clone().or_else(|| {
            Some(
                config
                    .app
                    .voice_locale
                    .clone()
                    .unwrap_or_else(|| config.app.language.voice_locale().to_string()),
            )
        });
        (
            base_url,
            model_id,
            api_key,
            language,
            model_endpoint.timeout_secs,
        )
    };

    let bytes = base64::engine::general_purpose::STANDARD
        .decode(audio.trim())
        .map_err(|e| CoachError::from(AsrError::Audio(format!("音频不是合法 base64: {e}"))))?;

    tokio::task::spawn_blocking(move || {
        let engine = HttpAsrEngine::new(&base_url, &model_id, api_key, timeout_secs)?;
        engine.transcribe(&bytes, language.as_deref())
    })
    .await
    .map_err(|e| -> ErrorPayload {
        CoachError::Internal(format!("语音识别任务失败: {e}")).into()
    })?
    .map_err(|e| -> ErrorPayload { CoachError::from(e).into() })
}

// ---------------------------------------------------------------------------
// LAN（Phase 3）— 只读配置同步
// ---------------------------------------------------------------------------

/// 启动局域网只读服务；重复启动幂等。
#[tauri::command]
pub fn lan_start(state: State<'_, AppState>) -> Result<crate::lan_server::LanStatus, ErrorPayload> {
    state
        .lan
        .start(state.config.clone())
        .map_err(|e| CoachError::Internal(e).into())
}

/// 停止局域网只读服务。
#[tauri::command]
pub fn lan_stop(state: State<'_, AppState>) -> Result<crate::lan_server::LanStatus, ErrorPayload> {
    state.lan.stop().map_err(|e| CoachError::Internal(e).into())
}

/// 查询局域网服务状态。
#[tauri::command]
pub fn lan_status(
    state: State<'_, AppState>,
) -> Result<crate::lan_server::LanStatus, ErrorPayload> {
    Ok(state.lan.status())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn override_with_model(id: &str) -> ChatOverride {
        ChatOverride {
            model_id: Some(id.to_string()),
            temperature: Some(0.7),
            ..Default::default()
        }
    }

    #[test]
    fn chat_override_keeps_untouched_fields() {
        // 用户只改了对话温度，模型名必须留着。
        let existing = override_with_model("gpt-4o-mini");
        let chat = build_chat_override(Some(&existing), None, Some(0.4)).unwrap();
        assert_eq!(chat.model_id.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(chat.temperature, Some(0.4));
    }

    #[test]
    fn chat_override_temperature_none_means_follow_scoring_model() {
        // 表单是状态来源：温度留空 = 回落打分模型的温度（清除覆盖）。
        let existing = override_with_model("gpt-4o-mini");
        let chat = build_chat_override(Some(&existing), None, None).unwrap();
        assert_eq!(chat.model_id.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(chat.temperature, None);
    }

    #[test]
    fn chat_override_empty_model_means_follow_scoring_model() {
        // 空串 = 跟随打分模型，但同一次保存里的温度设置要保留。
        let existing = override_with_model("gpt-4o-mini");
        let chat = build_chat_override(Some(&existing), Some(""), Some(0.5)).unwrap();
        assert_eq!(chat.model_id, None);
        assert_eq!(chat.temperature, Some(0.5));
    }

    #[test]
    fn chat_override_is_cleaned_when_nothing_left() {
        // 覆盖里没有实质字段时整体置空，配置文件不堆语义为空的残留。
        let chat = build_chat_override(None, Some(""), None);
        assert!(chat.is_none());
    }

    #[test]
    fn chat_override_absent_stays_absent() {
        assert!(build_chat_override(None, None, None).is_none());
    }

    #[test]
    fn providers_registry_exposes_every_provider() {
        let infos = opensay_core::providers::provider_infos();
        assert_eq!(infos.len(), 8);
        assert!(infos.iter().any(|p| p.id == "custom"));
        // 有默认端点的供应商必须真的带端点。
        let deepseek = infos.iter().find(|p| p.id == "deepseek").unwrap();
        assert_eq!(
            deepseek.base_url.as_deref(),
            Some("https://api.deepseek.com/v1")
        );
        assert!(deepseek.api_key_required);
        // Azure 没有统一端点，必须留空让用户自己填。
        let azure = infos.iter().find(|p| p.id == "azure").unwrap();
        assert!(azure.base_url.is_none());
    }
}
