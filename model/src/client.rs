//! OpenAI 兼容客户端。
//!
//! 两类调用刻意分开：
//! - [`OpenAiClient::score`]：非流式、JSON 强约束，喂给 `opensay-core` 的打分解析；
//! - [`OpenAiClient::chat_stream`]：流式 SSE，逐 token 回调，供 UI 打字机效果。
//!
//! 另外还有 [`OpenAiClient::define`]：非流式的一次性问答，用于词典查词。

use crate::error::ModelError;
use crate::request::{chat_completions_url, models_url, ChatMessage, ChatRequest, ResponseFormat};
use crate::sse;
use opensay_core::{parse_report, ModelEndpoint, Rubric, ScoreReport};
use serde_json::Value;
use std::time::Duration;

pub struct OpenAiClient {
    http: reqwest::Client,
}

/// 打分请求的开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreOptions {
    /// 是否要求供应商强制 JSON 输出（`response_format: json_object`）。
    ///
    /// 供应商不支持时会自动降级为「只靠提示词约束」，所以它只是个偏好，不是保证。
    pub json_mode: bool,
}

impl Default for ScoreOptions {
    fn default() -> Self {
        Self { json_mode: true }
    }
}

/// 一次非流式回复的结构化视图。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    /// 正文。空字符串表示模型没写出正文（被截断或走了别的字段）。
    pub content: String,
    /// `finish_reason`：`stop` / `length` / `content_filter` 等。
    pub finish_reason: Option<String>,
    /// 推理型模型会把思考过程放在这里。
    pub reasoning: Option<String>,
    /// 推理消耗的 token 数（服务端在 `usage` 里报）。
    pub reasoning_tokens: Option<u32>,
}

impl Completion {
    fn is_truncated(&self) -> bool {
        self.finish_reason.as_deref() == Some("length")
    }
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

    /// 打分：请求 → 取正文 → 按 rubric 解析。
    pub async fn score(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        system: &str,
        user: &str,
        rubric: &Rubric,
    ) -> Result<ScoreReport, ModelError> {
        self.score_with(
            endpoint,
            api_key,
            system,
            user,
            rubric,
            ScoreOptions::default(),
        )
        .await
    }

    /// 打分（可指定开关）。
    ///
    /// 供应商拒绝 `response_format` 时，这里会**自己降级重打一次**：
    /// 去掉 `response_format`，靠提示词约束 JSON。免费模型站经常不认这个参数，
    /// 但提示词本身已经要求「只输出 JSON」，照样能解析。
    pub async fn score_with(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        system: &str,
        user: &str,
        rubric: &Rubric,
        opts: ScoreOptions,
    ) -> Result<ScoreReport, ModelError> {
        let content = self
            .chat_json(endpoint, api_key, system, user, opts.json_mode)
            .await?;
        Ok(parse_report(&content, rubric)?)
    }

    /// 一次性问答（非流式），要求 JSON 输出。用于词典查词。
    pub async fn define(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        system: &str,
        user: &str,
    ) -> Result<String, ModelError> {
        self.ask_json(endpoint, api_key, system, user).await
    }

    /// 一次性 JSON 问答（非流式）。
    ///
    /// 查词、对话复盘、水平评估共用这一条路：一次问答 + 一个 JSON 结果。
    pub async fn ask_json(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        system: &str,
        user: &str,
    ) -> Result<String, ModelError> {
        self.chat_json(endpoint, api_key, system, user, true).await
    }

    /// 带完整多轮上下文的一次性 JSON 问答（非流式）。
    ///
    /// 助力 / 翻译模式的「一次调用返回两样东西」需要前面的对话做语境，
    /// 而 [`ask_json`] 只发 system + user 两条，所以单独开一条：
    /// 结构与 [`chat_json`] 一致，只是消息由调用方给出。
    pub async fn ask_json_messages(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        messages: Vec<ChatMessage>,
    ) -> Result<String, ModelError> {
        let req = ChatRequest {
            model: endpoint.model_id.clone(),
            messages,
            temperature: endpoint.temperature,
            max_tokens: endpoint.max_tokens,
            stream: Some(false),
            response_format: Some(ResponseFormat::json_object()),
        };

        let body = match self.post_json(endpoint, api_key, &req).await {
            Err(ModelError::Http { status, body })
                if mentions_json_mode(&body) && (400..500).contains(&status) =>
            {
                tracing::warn!("供应商不支持 response_format=json_object，降级为提示词约束");
                let plain = ChatRequest {
                    response_format: None,
                    ..req
                };
                self.post_json(endpoint, api_key, &plain).await?
            }
            other => other?,
        };

        let completion = extract_completion(&body)?;
        Ok(completion.content)
    }

    /// 非流式 JSON 对话：带 `response_format` 失败时自动降级。
    async fn chat_json(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        system: &str,
        user: &str,
        json_mode: bool,
    ) -> Result<String, ModelError> {
        let req = ChatRequest {
            model: endpoint.model_id.clone(),
            messages: vec![ChatMessage::system(system), ChatMessage::user(user)],
            temperature: endpoint.temperature,
            max_tokens: endpoint.max_tokens,
            stream: Some(false),
            response_format: json_mode.then(ResponseFormat::json_object),
        };

        let body = match self.post_json(endpoint, api_key, &req).await {
            Err(ModelError::Http { status, body })
                if json_mode && mentions_json_mode(&body) && (400..500).contains(&status) =>
            {
                // 供应商不认 response_format：去掉它重打一次。
                tracing::warn!("供应商不支持 response_format=json_object，降级为提示词约束");
                let plain = ChatRequest {
                    response_format: None,
                    ..req
                };
                self.post_json(endpoint, api_key, &plain).await?
            }
            other => other?,
        };

        let completion = extract_completion(&body)?;
        Ok(completion.content)
    }

    /// 一次性普通问答（非流式，不要求 JSON）。
    ///
    /// 中文提示走这条路：短短两三句话，一次性拿回来比流式更省事，
    /// 也不需要 JSON 解析与容错。
    pub async fn chat(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        system: &str,
        user: &str,
    ) -> Result<String, ModelError> {
        let req = ChatRequest {
            model: endpoint.model_id.clone(),
            messages: vec![ChatMessage::system(system), ChatMessage::user(user)],
            temperature: endpoint.temperature,
            max_tokens: endpoint.max_tokens,
            stream: Some(false),
            response_format: None,
        };
        let body = self.post_json(endpoint, api_key, &req).await?;
        let completion = extract_completion(&body)?;
        Ok(completion.content)
    }

    /// 一次性问答（非流式，保留完整多轮上下文）。
    ///
    /// 流式回复为空时作兜底：reasoning 模型可能把 max_tokens 全花在思考上，
    /// content 一段没吐出来；非流式重发通常能拿到正文。
    pub async fn chat_messages(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        messages: Vec<ChatMessage>,
    ) -> Result<String, ModelError> {
        let req = ChatRequest {
            model: endpoint.model_id.clone(),
            messages,
            temperature: endpoint.temperature,
            max_tokens: endpoint.max_tokens,
            stream: Some(false),
            response_format: None,
        };
        let body = self.post_json(endpoint, api_key, &req).await?;
        let completion = extract_completion(&body)?;
        Ok(completion.content)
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
            let body = resp.text().await.map_err(map_body_err)?;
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

    /// 拉取服务端可用的模型列表（`GET {base_url}/models`）。
    ///
    /// 用于设置页「选择模型」下拉：用户不必去翻供应商文档抄模型名。
    /// 供应商不提供该接口（Azure 等）时返回错误，调用方回退到手动输入，不阻断配置。
    pub async fn list_models(
        &self,
        base_url: &str,
        api_key: Option<&str>,
    ) -> Result<Vec<String>, ModelError> {
        let url = models_url(base_url);
        let mut builder = self.http.get(url).timeout(Duration::from_secs(20));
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
        let body = resp
            .text()
            .await
            .map_err(|e| ModelError::Network(e.to_string()))?;
        parse_model_ids(&body)
    }

    async fn post_json(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
        req: &ChatRequest,
    ) -> Result<String, ModelError> {
        let resp = self.send(endpoint, api_key, req).await?;
        resp.text().await.map_err(map_body_err)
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

/// 读响应体失败时的归类。
///
/// reqwest 把「读超时」和「连接中途断开」都报成 `error decoding response body`，
/// 但这两件事要区别对待：
/// - 读超时 = 模型太慢（免费推理模型动辄 40~90 秒），**放宽超时再试**；
/// - 连接断 = 上游掐了，**换个模型再试**。
fn map_body_err(e: reqwest::Error) -> ModelError {
    if e.is_timeout() {
        ModelError::Timeout
    } else if e.is_decode() {
        ModelError::IncompleteBody(e.to_string())
    } else {
        ModelError::Network(e.to_string())
    }
}

/// 服务端是否因为「不认 JSON 模式」而拒绝请求。
fn mentions_json_mode(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("response_format")
        || lower.contains("json_object")
        || lower.contains("json mode")
        || lower.contains("json mode is not supported")
}

/// 从非流式响应里取出正文与元信息。
///
/// 不同供应商（尤其是 `openrouter/free` 这类路由器）返回的形状差别很大：
/// - 正文在 `choices[0].message.content`（标准写法）；
/// - 正文在 `choices[0].message.content` 的**数组**形式（分片内容）；
/// - 正文在 `choices[0].text`（老式 completions）；
/// - 正文为空但 `reasoning` 有内容 —— 推理型模型把 token 花光在思考上；
/// - HTTP 200 但响应体里是 `{"error": {...}}`。
///
/// 这里把这些形状统一成 [`Completion`]，让上层只关心「有没有正文」。
pub fn extract_completion(body: &str) -> Result<Completion, ModelError> {
    let value: Value = serde_json::from_str(body).map_err(|e| ModelError::Parse(e.to_string()))?;

    // 200 但体内带错误对象：把它变成错误，别让上层去解析一个空回复。
    if let Some(err) = value.get("error") {
        let message = err
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| err.to_string());
        return Err(ModelError::Provider(message));
    }

    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .ok_or(ModelError::EmptyCompletion)?;

    let message = choice.get("message");
    let finish_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(str::to_string);

    let reasoning = message
        .and_then(|m| m.get("reasoning").or_else(|| m.get("reasoning_content")))
        .and_then(Value::as_str)
        .map(str::to_string);

    let content = message
        .and_then(|m| m.get("content"))
        .map(flatten_content)
        .unwrap_or_default();

    // 老式 completions：正文在 `text`。
    let content = if content.trim().is_empty() {
        choice
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or(content)
    } else {
        content
    };

    // 推理 token 数：截断时用它算出「下一轮该给多少预算」。
    let reasoning_tokens = value
        .get("usage")
        .and_then(|u| u.get("completion_tokens_details"))
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(Value::as_u64)
        .map(|n| n as u32);

    let completion = Completion {
        content,
        finish_reason,
        reasoning,
        reasoning_tokens,
    };

    if completion.content.trim().is_empty() {
        let has_reasoning = completion
            .reasoning
            .as_ref()
            .is_some_and(|r| !r.trim().is_empty());
        let hit_limit = completion.is_truncated();
        let hint = completion.reasoning_tokens.map(budget_for);
        return Err(match (has_reasoning, hit_limit) {
            (true, true) => ModelError::Truncated {
                detail: "模型把 token 用在了思考过程上，达到 max_tokens 上限，正文为空".to_string(),
                hint_max_tokens: hint,
            },
            (true, false) => ModelError::Truncated {
                detail: "模型只输出了思考过程，没有正文".to_string(),
                hint_max_tokens: hint,
            },
            (false, true) => ModelError::Truncated {
                detail: "输出达到 max_tokens 上限就停了".to_string(),
                hint_max_tokens: hint,
            },
            (false, false) => ModelError::EmptyCompletion,
        });
    }

    Ok(completion)
}

/// 按推理实际消耗的 token 推下一轮预算：给两倍思考空间，再留一点正文余量。
fn budget_for(reasoning_tokens: u32) -> u32 {
    reasoning_tokens.saturating_mul(2).saturating_add(512)
}

/// `content` 可能是字符串，也可能是分片数组（`[{ "type": "text", "text": "..." }]`）。
fn flatten_content(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Array(items) => {
            let mut out = String::new();
            for item in items {
                if let Some(text) = item.as_str() {
                    out.push_str(text);
                    continue;
                }
                let piece = item
                    .get("text")
                    .and_then(Value::as_str)
                    .or_else(|| item.get("content").and_then(Value::as_str));
                if let Some(piece) = piece {
                    out.push_str(piece);
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// 从非流式响应里取出正文（只关心字符串正文的老接口）。
pub fn extract_content(body: &str) -> Result<String, ModelError> {
    extract_completion(body).map(|c| c.content)
}

/// 从 `/models` 响应里取出模型 ID 列表。
///
/// 兼容不同供应商的返回形状：`data` 数组里的 `id` 是标准写法，
/// 少数服务直接返回字符串数组；两种都认，认不出就返回空列表（不报错——
/// 空列表对调用方来说就是「这家没有可用模型，去手动填」）。
pub fn parse_model_ids(body: &str) -> Result<Vec<String>, ModelError> {
    let value: Value = serde_json::from_str(body).map_err(|e| ModelError::Parse(e.to_string()))?;
    let items: Vec<&Value> = match value.get("data") {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(map)) => map.values().collect(),
        _ => return Ok(Vec::new()),
    };
    let mut ids: Vec<String> = items
        .iter()
        .filter_map(|item| match item {
            Value::String(s) => Some(s.clone()),
            Value::Object(_) => item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string),
            _ => None,
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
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
    fn reasoning_only_response_is_truncated() {
        // 推理型免费模型的真实形态：token 全烧在 reasoning 上，正文为空。
        let body = r#"{"choices":[{"finish_reason":"length","message":{"role":"assistant","content":null,"reasoning":"thinking..."}}],"usage":{"completion_tokens_details":{"reasoning_tokens":1110}}}"#;
        match extract_content(body) {
            Err(ModelError::Truncated {
                detail,
                hint_max_tokens,
            }) => {
                assert!(detail.contains("思考"));
                // 服务端报了推理消耗，下一轮预算按它的两倍加余量来给。
                assert_eq!(hint_max_tokens, Some(2732));
            }
            other => panic!("应当识别为截断，实际: {other:?}"),
        }
        assert!(ModelError::Truncated {
            detail: "x".into(),
            hint_max_tokens: None
        }
        .is_retryable());
    }

    #[test]
    fn length_finish_reason_without_reasoning_is_truncated() {
        let body = r#"{"choices":[{"finish_reason":"length","message":{"role":"assistant","content":""}}]}"#;
        assert!(matches!(
            extract_content(body),
            Err(ModelError::Truncated { .. })
        ));
    }

    #[test]
    fn content_array_is_flattened() {
        let body = r#"{"choices":[{"message":{"content":[{"type":"text","text":"he"},{"type":"text","text":"llo"}]}}]}"#;
        assert_eq!(extract_content(body).unwrap(), "hello");
    }

    #[test]
    fn legacy_text_field_is_accepted() {
        let body = r#"{"choices":[{"text":"legacy"}]}"#;
        assert_eq!(extract_content(body).unwrap(), "legacy");
    }

    #[test]
    fn in_band_error_becomes_provider_error() {
        let body = r#"{"error":{"message":"No endpoints available","code":503}}"#;
        match extract_content(body) {
            Err(ModelError::Provider(message)) => assert!(message.contains("No endpoints")),
            other => panic!("应当识别为服务商错误，实际: {other:?}"),
        }
    }

    #[test]
    fn json_mode_rejection_is_detected() {
        assert!(mentions_json_mode(
            r#"{"error":{"message":"response_format is not supported"}}"#
        ));
        assert!(!mentions_json_mode("rate limit exceeded"));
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
        // 免费路由器：换一个模型往往就正常了，值得重试。
        assert!(ModelError::EmptyCompletion.is_retryable());
    }

    #[test]
    fn parses_model_ids_from_data_array() {
        let body = r#"{"object":"list","data":[{"id":"gpt-4o-mini"},{"id":"gpt-4o"}]}"#;
        assert_eq!(
            parse_model_ids(body).unwrap(),
            vec!["gpt-4o".to_string(), "gpt-4o-mini".to_string()]
        );
    }

    #[test]
    fn parses_model_ids_from_plain_strings() {
        let body = r#"{"data":["b-model","a-model"]}"#;
        assert_eq!(
            parse_model_ids(body).unwrap(),
            vec!["a-model".to_string(), "b-model".to_string()]
        );
    }

    #[test]
    fn model_ids_dedupe_and_skip_blanks() {
        let body = r#"{"data":[{"id":"a"},{"id":"a"},{"id":"  "},{"id":""}]}"#;
        assert_eq!(parse_model_ids(body).unwrap(), vec!["a".to_string()]);
    }

    #[test]
    fn unknown_model_payload_is_empty_list() {
        assert!(parse_model_ids(r#"{"object":"list"}"#).unwrap().is_empty());
    }
}
