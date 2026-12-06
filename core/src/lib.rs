//! opensay-core —— OpenSay 的核心逻辑（无 GUI、无网络依赖，可独立测试）。
//!
//! - [`config`]：配置契约、校验、密钥混淆、端点解析。
//! - [`asr`] / [`tts`]：语音输入与朗读的框架与端口。
//! - [`scoring`]：解析模型打分结果并判定通过与否。
//! - [`state`]：练习状态机。
//! - [`prompt`]：打分与对话的提示词构建。
//!
//! Tauri 层只负责把这几块接到 UI 与命令上，不重复实现业务规则。

pub mod asr;
pub mod config;
pub mod error;
pub mod export;
pub mod keychain;
pub mod prompt;
pub mod providers;
pub mod scoring;
pub mod session;
pub mod state;
pub mod tts;

pub use asr::{AsrError, AsrResult, AsrTranscriber};
pub use config::{
    build_provider_config, config_path, decrypt_secret, encrypt_secret, ensure_master_key,
    expand_tilde, load_master_into_env, load_master_key, master_key_path, pairing_code,
    save_config_file, save_master_key, AppConfig, AsrConfig, AsrEngine, ChatOverride, Config,
    ConfigError, CorrectionConfig, Language, ModelConfig, ModelEndpoint, ModelSource,
    PersistenceConfig, Persona, ProviderConfigRequest, Rubric, RubricDimension, Secret, Thresholds,
    TtsConfig, TtsEngine, CONFIG_VERSION, MASTER_ENV,
};
pub use error::{CoachError, ErrorPayload, Retryable};
pub use export::{export_session, session_json, session_markdown, ExportFormat, SessionExport};
pub use prompt::{
    chat_system_prompt, coach_feedback_prompt, follow_up_question, score_system_prompt,
    score_user_message, PROMPT_VERSION,
};
pub use providers::{lookup, lookup_str, ProviderId, ProviderOverride, ProviderSpec};
pub use scoring::{parse_report, DimensionScore, ScoreReport, ScoringError, Verdict};
pub use session::{
    Id, MessageRecord, MistakeItem, PersistedTurn, ProgressOverview, ProgressScore, RepoError,
    ScoreRecord, ScoreWrite, Session, SessionFilter, SessionHistory, SessionRepo, SessionSort,
    SessionSpec, TurnRecord, TurnSpec, TurnWrite,
};
pub use state::{
    is_released, state_after_score, MachineSnapshot, PracticeAction, PracticeMachine,
    PracticeState, StateError, Transition,
};
pub use tts::{TtsError, TtsRequest, TtsSynthesizer};
