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
pub mod prompt;
pub mod providers;
pub mod scoring;
pub mod session;
pub mod state;
pub mod tts;

pub use asr::{AsrError, AsrResult, AsrTranscriber};
pub use config::{
    decrypt_secret, encrypt_secret, AppConfig, AsrConfig, AsrEngine, ChatOverride, Config,
    ConfigError, CorrectionConfig, Language, ModelConfig, ModelEndpoint, ModelSource, Persona,
    PersistenceConfig, Rubric, RubricDimension, Secret, Thresholds, TtsConfig, TtsEngine,
    CONFIG_VERSION,
};
pub use error::{CoachError, ErrorPayload, Retryable};
pub use providers::{lookup, lookup_str, ProviderOverride, ProviderId, ProviderSpec};
pub use prompt::{
    chat_system_prompt, score_system_prompt, score_user_message, PROMPT_VERSION,
};
pub use scoring::{parse_report, DimensionScore, ScoreReport, ScoringError, Verdict};
pub use tts::{TtsError, TtsRequest, TtsSynthesizer};
pub use session::{Id, MessageRecord, RepoError, ScoreRecord, Session, SessionRepo, TurnRecord};
pub use state::{
    MachineSnapshot, PracticeAction, PracticeMachine, PracticeState, StateError, Transition,
};
