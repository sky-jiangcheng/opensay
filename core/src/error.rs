//! 统一错误域。
//!
//! 每个层各有自己的错误类型（配置 / 存储 / 状态机 / 打分 / 网络），
//! 但对上层与前端只暴露一个 [`CoachError`]，并且必须回答两个问题：
//! 1. **能不能重试**（`is_retryable`）——决定是否退避重试、是否显示「重试」按钮；
//! 2. **是哪一类**（`code`）——前端据此选择提示文案与埋点。
//!
//! 传给前端时转换成 [`ErrorPayload`]，这是一个稳定的线格式，
//! 不会因为内部错误类型变动而破坏契约。

use serde::Serialize;

use crate::asr::AsrError;
use crate::config::ConfigError;
use crate::dictionary::DictionaryError;
use crate::scoring::ScoringError;
use crate::session::RepoError;
use crate::state::StateError;
use crate::tts::TtsError;

#[derive(Debug, thiserror::Error)]
pub enum CoachError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Storage(#[from] RepoError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Scoring(#[from] ScoringError),
    #[error(transparent)]
    Tts(#[from] TtsError),
    #[error(transparent)]
    Asr(#[from] AsrError),
    #[error("网络错误: {message}")]
    Network { message: String, retryable: bool },
    #[error("模型输出错误: {message}")]
    Model { message: String, retryable: bool },
    #[error("{0}")]
    Internal(String),
}

impl CoachError {
    pub fn is_retryable(&self) -> bool {
        match self {
            CoachError::Network { retryable, .. } | CoachError::Model { retryable, .. } => {
                *retryable
            }
            // 打分结果是「模型输出不合规」，重试一次通常能拿到合法 JSON
            CoachError::Scoring(_) => true,
            _ => false,
        }
    }

    /// 稳定的错误码，前端按此分支。
    pub fn code(&self) -> &'static str {
        match self {
            CoachError::Config(_) => "config",
            CoachError::Storage(_) => "storage",
            CoachError::State(_) => "state",
            CoachError::Scoring(_) => "scoring",
            CoachError::Tts(_) => "tts",
            CoachError::Asr(_) => "asr",
            CoachError::Network { .. } => "network",
            CoachError::Model { .. } => "model",
            CoachError::Internal(_) => "internal",
        }
    }
}

/// 把词典解析失败翻译成统一的 `CoachError`。
impl From<DictionaryError> for CoachError {
    fn from(e: DictionaryError) -> Self {
        CoachError::Model {
            message: e.to_string(),
            retryable: false,
        }
    }
}

/// 传给前端的线格式。字段稳定，可安全用于 UI 分支与埋点。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl From<CoachError> for ErrorPayload {
    fn from(e: CoachError) -> Self {
        ErrorPayload {
            code: e.code().to_string(),
            message: e.to_string(),
            retryable: e.is_retryable(),
        }
    }
}

/// 可重试判定。用于泛化的退避重试。
pub trait Retryable {
    fn is_retryable(&self) -> bool;
}

impl Retryable for CoachError {
    fn is_retryable(&self) -> bool {
        CoachError::is_retryable(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        assert_eq!(CoachError::Internal("x".into()).code(), "internal");
        assert_eq!(
            CoachError::Network {
                message: "x".into(),
                retryable: true
            }
            .code(),
            "network"
        );
    }

    #[test]
    fn retry_classification() {
        assert!(CoachError::Network {
            message: "x".into(),
            retryable: true
        }
        .is_retryable());
        assert!(!CoachError::Model {
            message: "x".into(),
            retryable: false
        }
        .is_retryable());
        assert!(!CoachError::Internal("x".into()).is_retryable());
    }

    #[test]
    fn payload_mirrors_error() {
        let payload: ErrorPayload = CoachError::Internal("boom".into()).into();
        assert_eq!(payload.code, "internal");
        assert_eq!(payload.message, "boom");
        assert!(!payload.retryable);
    }
}

macro_rules! payload_from {
    ($($t:ty),* $(,)?) => {
        $(
            impl From<$t> for ErrorPayload {
                fn from(e: $t) -> Self {
                    CoachError::from(e).into()
                }
            }
        )*
    };
}

payload_from!(
    ConfigError,
    RepoError,
    StateError,
    ScoringError,
    TtsError,
    AsrError,
    DictionaryError
);
