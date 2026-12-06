//! 模型接入层的错误域。
//!
//! 区分「可重试」与「不可重试」是这一层的主要价值：
//! - `Network` / `Timeout` / `Http(5xx)` / `Stream`：可退避重试；
//! - `Scoring`：模型输出不合规，可尝试修复提示后重试一次；
//! - `Http(4xx)`：多半是 key 或参数错误，重试无意义。

use opensay_core::{CoachError, Retryable, ScoringError};

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("网络请求失败: {0}")]
    Network(String),
    #[error("请求超时")]
    Timeout,
    #[error("HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("响应不是合法 JSON: {0}")]
    Parse(String),
    #[error("响应缺少 choices[0].message.content")]
    EmptyCompletion,
    #[error("打分解析失败: {0}")]
    Scoring(#[from] ScoringError),
    #[error("流式读取失败: {0}")]
    Stream(String),
}

impl ModelError {
    /// 是否值得重试。UI 层可以据此决定是否显示「重试」按钮。
    pub fn is_retryable(&self) -> bool {
        match self {
            ModelError::Network(_) | ModelError::Timeout | ModelError::Stream(_) => true,
            ModelError::Http { status, .. } => *status >= 500 || *status == 429,
            ModelError::Scoring(_) => true,
            ModelError::Parse(_) | ModelError::EmptyCompletion => false,
        }
    }

    /// 4xx（429 除外）是请求本身有问题：key 错了、参数错了，重试没有意义。
    ///
    /// 这类错误必须与网络故障区分开——UI 上「换一个 API Key」和「稍后重试」
    /// 是完全不同的引导。
    fn is_client_error(status: u16) -> bool {
        (400..500).contains(&status) && status != 429
    }
}

impl Retryable for ModelError {
    fn is_retryable(&self) -> bool {
        ModelError::is_retryable(self)
    }
}

/// 把适配层错误翻译成统一的 `CoachError`，保留「可重试」语义。
impl From<ModelError> for CoachError {
    fn from(e: ModelError) -> Self {
        match e {
            ModelError::Network(message) => CoachError::Network {
                message,
                retryable: true,
            },
            ModelError::Timeout => CoachError::Network {
                message: "请求超时".to_string(),
                retryable: true,
            },
            ModelError::Stream(message) => CoachError::Network {
                message,
                retryable: true,
            },
            ModelError::Http { status, body } => {
                let message = format!("HTTP {status}: {body}");
                if ModelError::is_client_error(status) {
                    // 4xx：请求本身不对，不重试，也不该伪装成网络故障。
                    CoachError::Model {
                        message,
                        retryable: false,
                    }
                } else {
                    CoachError::Network {
                        message,
                        retryable: status >= 500 || status == 429,
                    }
                }
            }
            ModelError::Parse(message) => CoachError::Model {
                message,
                retryable: false,
            },
            ModelError::EmptyCompletion => CoachError::Model {
                message: "响应缺少 choices[0].message.content".to_string(),
                retryable: false,
            },
            ModelError::Scoring(e) => CoachError::Scoring(e),
        }
    }
}
