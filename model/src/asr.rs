//! ASR 引擎实现。
//!
//! 目前实现的是**OpenAI 兼容的 `/audio/transcriptions`**，用 base64 JSON 传音频——
//! 本地 Whisper 服务普遍支持该形式，且无需 multipart 依赖，测试也更容易构造。
//! 若目标服务只接受 multipart，可后续替换请求构造，`AsrTranscriber` 端口不变。
//!
//! 浏览器引擎不在这里：它只能在 WebView 内识别，见 `frontend/src/asr/browser.ts`。

use crate::error::ModelError;
use crate::pool::pooled_blocking_client;
use crate::request::audio_transcriptions_url;
use base64::Engine as _;
use opensay_core::{AsrError, AsrResult, AsrTranscriber};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

/// 识别请求体。
#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionRequest {
    pub model: String,
    /// base64 编码的音频。
    pub audio: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<String>,
}

/// 识别响应体。
#[derive(Debug, Clone, Deserialize)]
pub struct TranscriptionResponse {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
}

/// 走 HTTP 的识别引擎。
///
/// 共享进程级阻塞客户端（连接池只建一次）；超时按请求设置，互不干扰。
pub struct HttpAsrEngine {
    http: Arc<reqwest::blocking::Client>,
    base_url: String,
    model_id: String,
    api_key: Option<String>,
    timeout_secs: u64,
}

impl HttpAsrEngine {
    pub fn new(
        base_url: &str,
        model_id: &str,
        api_key: Option<String>,
        timeout_secs: u64,
    ) -> Result<Self, AsrError> {
        Ok(HttpAsrEngine {
            http: pooled_blocking_client(),
            base_url: base_url.to_string(),
            model_id: model_id.to_string(),
            api_key,
            timeout_secs,
        })
    }
}

impl AsrTranscriber for HttpAsrEngine {
    fn engine(&self) -> &'static str {
        "http"
    }

    fn transcribe(
        &self,
        audio: &[u8],
        language: Option<&str>,
    ) -> Result<AsrResult, AsrError> {
        if audio.is_empty() {
            return Err(AsrError::EmptyAudio);
        }

        let encoded = base64::engine::general_purpose::STANDARD.encode(audio);
        let body = TranscriptionRequest {
            model: self.model_id.clone(),
            audio: encoded,
            language: language.map(str::to_string),
            response_format: Some("json".to_string()),
        };

        let url = audio_transcriptions_url(&self.base_url);
        let mut builder = self
            .http
            .post(url)
            .timeout(Duration::from_secs(self.timeout_secs.max(1)))
            .json(&body);

        if let Some(key) = self
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            builder = builder.header(
                reqwest::header::AUTHORIZATION,
                format!("Bearer {key}"),
            );
        }

        let response = builder.send().map_err(|e| AsrError::Network(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().map_err(|e| AsrError::Network(e.to_string()))?;
            return Err(AsrError::Audio(format!("HTTP {status}: {body}")));
        }

        let parsed: TranscriptionResponse = response
            .json()
            .map_err(|e| AsrError::Audio(format!("识别响应不是合法 JSON: {e}")))?;

        Ok(AsrResult {
            text: parsed.text,
            confidence: parsed.confidence,
            engine: self.engine().to_string(),
        })
    }
}

/// 把 ModelError 转成 AsrError，便于上层统一。
impl From<ModelError> for AsrError {
    fn from(e: ModelError) -> Self {
        match e {
            ModelError::Network(m) | ModelError::Stream(m) => AsrError::Network(m),
            ModelError::Timeout => AsrError::Network("请求超时".to_string()),
            other => AsrError::Audio(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcription_request_omits_optional_fields() {
        let req = TranscriptionRequest {
            model: "whisper-1".into(),
            audio: "AAAA".into(),
            language: None,
            response_format: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(!json.contains("language"));
        assert!(!json.contains("response_format"));
    }

    #[test]
    fn empty_audio_is_rejected() {
        let engine = HttpAsrEngine::new("http://127.0.0.1:9000/v1", "whisper-1", None, 5)
            .expect("引擎应能构造");
        assert!(matches!(
            engine.transcribe(&[], Some("en")),
            Err(AsrError::EmptyAudio)
        ));
    }
}
