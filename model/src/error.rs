//! 模型接入层的错误域。
//!
//! 区分「可重试」与「不可重试」是这一层的主要价值：
//! - `Network` / `Timeout` / `Http(5xx)` / `Stream`：可退避重试；
//! - `Scoring`：模型输出不合规，可尝试修复提示后重试一次；
//! - `Truncated`：输出被截断（推理型模型把 token 用光），加大预算后值得重试；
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
    /// 响应体没读完：连接在中途断了，或上游直接掐了。
    ///
    /// 免费路由的供应商经常在 chunked 响应没发完时关连接，
    /// reqwest 会报成一句含糊的「error decoding response body」；
    /// 这里翻译成人话，并保持**可重试**（换个模型往往就正常）。
    #[error("响应体不完整（连接中途断开）: {0}")]
    IncompleteBody(String),
    #[error("响应缺少 choices[0].message.content")]
    EmptyCompletion,
    /// 输出被截断：模型没写完就停了。
    ///
    /// 推理型模型（`openrouter/free` 这类路由器很容易路由到）会把 token 全花在
    /// 思考上，正文为空、`finish_reason` 是 `length`。这不是「模型不合规」，
    /// 而是预算不够——加大 `max_tokens` 再问一次就能拿到结果。
    ///
    /// `hint_max_tokens` 是服务端根据实际消耗给出的下一轮预算建议；
    /// 有它就按它来，没有就退化成翻倍。
    #[error("响应被截断：{detail}")]
    Truncated {
        detail: String,
        hint_max_tokens: Option<u32>,
    },
    /// 供应商不支持某个请求参数（例如 `response_format`）。
    ///
    /// 这类问题由客户端内部降级处理（去掉该参数重打一次），
    /// 走到这里说明降级之后依然失败。
    #[error("供应商不支持该请求参数：{detail}")]
    Unsupported { detail: String },
    /// 服务端在 200 响应体里带了错误对象。
    #[error("模型返回错误：{0}")]
    Provider(String),
    #[error("打分解析失败: {0}")]
    Scoring(#[from] ScoringError),
    #[error("流式读取失败: {0}")]
    Stream(String),
}

impl ModelError {
    /// 是否值得重试。UI 层可以据此决定是否显示「重试」按钮。
    ///
    /// `EmptyCompletion` 也算可重试：像 `openrouter/free` 这种「免费路由器」
    /// 每次请求可能落到不同的免费模型上，换一次往往就正常了。
    pub fn is_retryable(&self) -> bool {
        match self {
            ModelError::Network(_)
            | ModelError::Timeout
            | ModelError::Stream(_)
            | ModelError::EmptyCompletion
            | ModelError::IncompleteBody(_)
            | ModelError::Provider(_) => true,
            ModelError::Http { status, .. } => *status >= 500 || *status == 429,
            ModelError::Scoring(_) | ModelError::Truncated { .. } => true,
            ModelError::Parse(_) | ModelError::Unsupported { .. } => false,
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
            ModelError::IncompleteBody(message) => CoachError::Network {
                message: format!("响应体不完整（连接中途断开）：{message}"),
                retryable: true,
            },
            ModelError::EmptyCompletion => CoachError::Model {
                message: "响应缺少 choices[0].message.content".to_string(),
                retryable: true,
            },
            ModelError::Truncated { detail, .. } => CoachError::Model {
                message: format!("响应被截断：{detail}"),
                retryable: true,
            },
            ModelError::Unsupported { detail } => CoachError::Model {
                message: format!("供应商不支持该请求参数：{detail}"),
                retryable: false,
            },
            ModelError::Provider(message) => CoachError::Model {
                message: format!("模型返回错误：{message}"),
                retryable: true,
            },
            ModelError::Scoring(e) => CoachError::Scoring(e),
        }
    }
}
