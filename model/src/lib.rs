//! opensay-model —— OpenAI 兼容的模型接入适配器。
//!
//! 只做「发请求 / 收响应 / 解析」，业务判断仍在 `opensay-core`。

pub mod asr;
pub mod client;
pub mod error;
pub mod pool;
pub mod request;
pub mod retry;
pub mod sse;
pub mod tts;

pub use asr::{HttpAsrEngine, TranscriptionRequest};
pub use client::{extract_content, parse_model_ids, OpenAiClient};
pub use error::ModelError;
pub use pool::pooled_blocking_client;
pub use request::{chat_completions_url, models_url, ChatMessage, ChatRequest, ResponseFormat};
pub use retry::{
    json_with_retry, json_with_retry_messages, retry_with_budget, score_with_retry, RetryPolicy,
};
pub use tts::{HttpTtsEngine, SpeechRequest};
