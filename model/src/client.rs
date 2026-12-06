//! OpenAI 兼容客户端。
//!
//! 两类调用刻意分开：
//! - [`OpenAiClient::score`]：非流式、JSON 强约束，喂给 `opensay-core` 的打分解析；
//! - [`OpenAiClient::chat_stream`]：流式 SSE，逐 token 回调，供 UI 打字机效果。

use crate::error::ModelError;
use crate::request::{chat_completions_url, ChatMessage, ChatRequest, ResponseFormat};
use crate::sse;
use opensay_core::{parse_report, ModelEndpoint, Rubric, ScoreReport};
use serde_json::Value;
use std::time::Duration;

pub struct OpenAiClient {
    http: reqwest::Client,
}

impl OpenAiClient {
    /// 连接与空闲（读）超时设在客户端级：
    /// - 非流式（打分）请求另套各自总时长 `.timeout()`，语义不变；
    /// - 流式（对话）请求不再受总时长约束，只受「相邻数据块空闲 60s」限制，
    ///   长回复不会被整体时长截断，模型长时间不吐字才会超时。
    pub fn new() -> Result<Self, ModelError> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| ModelError::Network(e.to_string()))?;
        Ok(Self { http })
    }

    /// 打分：请求 → 取 `choices[0].message.content` → 按 rubric 解析。
    pub async fn score(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        system: &str,
        user: &str,
        rubric: &Rubric,
    ) -> Result<ScoreReport, ModelError> {
        let req = ChatRequest {
            model: endpoint.model_id.clone(),
            messages: vec![ChatMessage::system(system), ChatMessage::user(user)],
            temperature: endpoint.temperature,
            max_tokens: endpoint.max_tokens,
            stream: Some(false),
            response_format: Some(ResponseFormat::json_object()),
        };
        let body = self.post_json(endpoint, api_key, &req).await?;
        let content = extract_content(&body)?;
        Ok(parse_report(&content, rubric)?)
    }

    /// 对话：流式读取，每拿到一段增量就回调一次。
    ///
    /// 返回完整文本，方便调用方持久化；回调只负责实时展示。
    /// 供应商不支持流式（`endpoint.streaming == false`）时退化为一次普通请求，
    /// 把整段文本作为单个增量回调，避免直接报错。
    pub async fn chat_stream<F>(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        messages: Vec<ChatMessage>,
        mut on_token: F,
    ) -> Result<String, ModelError>
    where
        F: FnMut(&str),
    {
        let req = ChatRequest {
            model: endpoint.model_id.clone(),
            messages,
            temperature: endpoint.temperature,
            max_tokens: endpoint.max_tokens,
            stream: Some(endpoint.streaming),
            response_format: None,
        };

        let mut resp = self.send(endpoint, api_key, &req).await?;

        // 非流式供应商：一次拿全文，作为单个增量回调
        if !endpoint.streaming {
            let body = resp
                .text()
                .await
                .map_err(|e| ModelError::Network(e.to_string()))?;
            let content = extract_content(&body)?;
            on_token(&content);
            return Ok(content);
        }

        let mut buf: Vec<u8> = Vec::new();
        let mut full = String::new();

        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| ModelError::Stream(e.to_string()))?
        {
            // 按字节累积：UTF-8 字符可能跨 chunk 边界，逐块解码会把它劈成乱码。
            buf.extend_from_slice(&chunk);
            for line in sse::drain_lines(&mut buf) {
                if sse::is_done(&line) {
                    continue;
                }
                if let Some(message) = sse::extract_error(&line) {
                    // 服务端在流里报错：必须让用户看见，不能当成空回复。
                    return Err(ModelError::Stream(message));
                }
                if let Some(delta) = sse::extract_delta(&line) {
                    full.push_str(&delta);
                    on_token(&delta);
                }
            }
        }

        Ok(full)
    }

    async fn post_json(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        req: &ChatRequest,
    ) -> Result<String, ModelError> {
        let resp = self.send(endpoint, api_key, req).await?;
        resp.text()
            .await
            .map_err(|e| ModelError::Network(e.to_string()))
    }

    async fn send(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        req: &ChatRequest,
    ) -> Result<reqwest::Response, ModelError> {
        let url = chat_completions_url(&endpoint.base_url);
        let mut builder = self.http.post(url).json(req);

        // 非流式：总时长上限 `.timeout()`，超时后交退避重试。
        // 流式：不套总时长（长回复不应被整体时长截断），空闲超时由客户端级
        // read_timeout 约束——模型长时间不吐字才判超时。
        //
        // 判断依据是**本次请求**是否流式（`req.stream`），不是端点是否支持流式：
        // 打分请求恒为非流式，即使供应商支持流式，也必须受用户配置的超时约束。
        if req.stream != Some(true) {
            builder = builder.timeout(Duration::from_secs(endpoint.timeout_secs));
        }

        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            builder = builder.header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"));
        }

        let resp = builder.send().await.map_err(map_reqwest)?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ModelError::Http {
                status: status.as_u16(),
                body,
            });
        }
        Ok(resp)
    }
}

fn map_reqwest(e: reqwest::Error) -> ModelError {
    if e.is_timeout() {
        ModelError::Timeout
    } else {
        ModelError::Network(e.to_string())
    }
}

/// 从非流式响应里取出正文。
pub fn extract_content(body: &str) -> Result<String, ModelError> {
    let value: Value = serde_json::from_str(body).map_err(|e| ModelError::Parse(e.to_string()))?;
    value
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or(ModelError::EmptyCompletion)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_message_content() {
        let body = r#"{"choices":[{"message":{"role":"assistant","content":"hello"}}]}"#;
        assert_eq!(extract_content(body).unwrap(), "hello");
    }

    #[test]
    fn missing_choices_is_error() {
        assert!(matches!(
            extract_content("{}"),
            Err(ModelError::EmptyCompletion)
        ));
    }

    #[test]
    fn invalid_json_is_parse_error() {
        assert!(matches!(extract_content("nope"), Err(ModelError::Parse(_))));
    }

    #[test]
    fn retryable_classification() {
        assert!(ModelError::Timeout.is_retryable());
        assert!(ModelError::Http {
            status: 503,
            body: String::new()
        }
        .is_retryable());
        assert!(ModelError::Http {
            status: 429,
            body: String::new()
        }
        .is_retryable());
        assert!(!ModelError::Http {
            status: 401,
            body: String::new()
        }
        .is_retryable());
        assert!(!ModelError::Parse("x".into()).is_retryable());
    }
}
