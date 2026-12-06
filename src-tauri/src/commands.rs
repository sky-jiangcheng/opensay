//! Tauri 接入层：只做「取配置 → 调 opensay-app 编排 → 把结果交给前端」。
//! 业务规则与模型调用都在 `CoachService`，这里不重复实现。
//! 所有命令统一返回 [`ErrorPayload`]：`{ code, message, retryable }`。

use opensay_app::CoachService;
use opensay_core::{
    build_provider_config, ensure_master_key, expand_tilde, AsrEngine, AsrError, AsrResult,
    AsrTranscriber, ChatOverride, CoachError, Config, ErrorPayload, Language, MachineSnapshot,
    MistakeItem, Persona, ProgressOverview, ProviderConfigRequest, ProviderId, ScoreReport,
    Session, SessionExport, SessionFilter, SessionHistory, SessionSort, Thresholds, TtsEngine,
    TtsRequest, TtsSynthesizer, TurnRecord,
};
use opensay_model::{ChatMessage, HttpAsrEngine, HttpTtsEngine};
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
    let chat = match (chat_model_id, chat_temperature) {
        (Some(id), temp) => Some(ChatOverride {
            model_id: Some(id),
            temperature: temp,
            ..Default::default()
        }),
        (None, Some(temp)) => Some(ChatOverride {
            temperature: Some(temp),
            ..Default::default()
        }),
        (None, None) => None,
    };
    // 以当前配置为基准，只替换模型部分：阈值、语音、存储路径都保留。
    let base = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };
    let config = build_provider_config(
        &base,
        ProviderConfigRequest {
            provider,
            model_id: &model_id,
            api_key: api_key.as_deref(),
            base_url,
            temperature: temperature.unwrap_or(0.3),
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

/// 记录一条对话消息（用户自由对话或老师回复），供恢复会话使用。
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
) -> Result<MachineSnapshot, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .apply_score(&config, report, topic, answer)
        .await?)
}

/// 传入模型原始输出，内部按 rubric 解析后应用。
#[tauri::command]
pub async fn apply_raw_score(
    state: State<'_, AppState>,
    raw: String,
    topic: Option<String>,
    answer: Option<String>,
) -> Result<MachineSnapshot, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state
        .service
        .apply_raw_score(&config, &raw, topic, answer)
        .await?)
}

// ---------------------------------------------------------------------------
// 模型链路（编排在 CoachService）
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn score_answer(
    state: State<'_, AppState>,
    topic: String,
    answer: String,
) -> Result<MachineSnapshot, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state.service.score_answer(&config, topic, answer).await?)
}

/// 流式对话：逐 token 通过 `opensay://token` 事件推给前端，返回完整文本。
#[tauri::command]
pub async fn chat_stream(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    history: Vec<ChatMessage>,
) -> Result<String, ErrorPayload> {
    use tauri::Emitter;

    let config = state.config.lock().map_err(lock_err)?.clone();
    let full = state
        .service
        .chat_stream(&config, history, |delta| {
            // 推送失败不能让整段回复静默丢失：记一条日志，便于排查「模型不回话」。
            if let Err(e) = app.emit("opensay://token", delta) {
                tracing::warn!(error = %e, "推送流式 token 失败，前端可能收不到这段增量");
            }
        })
        .await?;
    Ok(full)
}

// ---------------------------------------------------------------------------
// 会话
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn start_session(
    state: State<'_, AppState>,
    topic: String,
) -> Result<Session, ErrorPayload> {
    let config = state.config.lock().map_err(lock_err)?.clone();
    Ok(state.service.start_session(&config, topic).await?)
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
fn parse_filter(filter: Option<String>, confirm: u8) -> Result<SessionFilter, ErrorPayload> {
    let raw = filter.unwrap_or_default();
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "all" => Ok(SessionFilter::All),
        "pinned" => Ok(SessionFilter::Pinned),
        "low_score" => Ok(SessionFilter::LowScore(confirm)),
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
    let (tts_cfg, endpoint, api_key) = {
        let config = state.config.lock().map_err(lock_err)?;
        if !config.tts.enabled {
            return Err(CoachError::Internal("朗读已在设置中关闭".to_string()).into());
        }
        let endpoint = config.model.chat_endpoint();
        let api_key = CoachService::api_key(&endpoint);
        (config.tts.clone(), endpoint, api_key)
    };
    let request = TtsRequest {
        text,
        voice: tts_cfg.voice.clone(),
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
                match config.app.language {
                    Language::En => "en",
                    Language::EnUs => "en-US",
                    Language::EnGb => "en-GB",
                }
                .to_string(),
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
