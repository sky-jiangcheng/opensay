//! TTS 引擎实现。
//!
//! 目前实现的是**三方 OpenAI 兼容**的 `/audio/speech`（覆盖 `openai` / `azure` / `custom`）。
//! 浏览器引擎不在这里——它只能在 WebView 内执行，由 `frontend/src/tts/browser.ts` 处理。
//! Edge TTS 依赖 WebSocket，需先引入 tungstenite 客户端，见 README 的待办。

use crate::error::ModelError;
use crate::pool::pooled_blocking_client;
use crate::request::audio_speech_url;
use opensay_core::config::TtsEngine as TtsEngineKind;
use opensay_core::{ModelEndpoint, TtsSynthesizer, TtsRequest, TtsError};
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;

/// OpenAI 兼容的 `/audio/speech` 请求体。
#[derive(Debug, Clone, Serialize)]
pub struct SpeechRequest {
    pub model: String,
    pub input: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
}

/// 走 HTTP 的 TTS 引擎。
///
/// 共享进程级阻塞客户端（连接池只建一次）；超时按请求设置，互不干扰。
pub struct HttpTtsEngine {
    http: Arc<reqwest::blocking::Client>,
    endpoint: ModelEndpoint,
    /// 引擎默认音色；请求未指定时使用。
    voice: Option<String>,
    /// 已解密的 API Key，由调用方传入。
    api_key: Option<String>,
}

impl HttpTtsEngine {
    pub fn new(
        endpoint: &ModelEndpoint,
        voice: Option<&str>,
        api_key: Option<String>,
    ) -> Result<Self, TtsError> {
        Ok(HttpTtsEngine {
            http: pooled_blocking_client(),
            endpoint: endpoint.clone(),
            voice: voice.map(str::to_string),
            api_key,
        })
    }

    fn engine_kind(&self) -> TtsEngineKind {
        match self.endpoint.provider {
            Some(opensay_core::ProviderId::Azure) => TtsEngineKind::Azure,
            Some(opensay_core::ProviderId::OpenAi) => TtsEngineKind::Openai,
            _ => TtsEngineKind::Openai,
        }
    }
}

impl TtsSynthesizer for HttpTtsEngine {
    fn engine(&self) -> TtsEngineKind {
        self.engine_kind()
    }

    fn synthesize(&self, request: &TtsRequest) -> Result<Vec<u8>, TtsError> {
        request.validate()?;

        let body = SpeechRequest {
            model: self.endpoint.model_id.clone(),
            input: request.text.clone(),
            voice: request.voice.clone().or_else(|| self.voice.clone()),
            response_format: Some("mp3".to_string()),
            speed: Some(request.rate),
        };

        let url = audio_speech_url(&self.endpoint.base_url);
        let mut builder = self
            .http
            .post(url)
            .timeout(Duration::from_secs(self.endpoint.timeout_secs.max(1)))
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

        let response = builder
            .send()
            .map_err(|e| TtsError::Network(e.to_string()))?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().map_err(|e| TtsError::Network(e.to_string()))?;
            return Err(TtsError::Audio(format!("HTTP {status}: {body}")));
        }

        response
            .bytes()
            .map(|b| b.to_vec())
            .map_err(|e| TtsError::Audio(e.to_string()))
    }
}

/// 把 ModelError 转成 TtsError，便于上层统一。
impl From<ModelError> for TtsError {
    fn from(e: ModelError) -> Self {
        match e {
            ModelError::Network(m) | ModelError::Stream(m) => TtsError::Network(m),
            ModelError::Timeout => TtsError::Network("请求超时".to_string()),
            other => TtsError::Audio(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opensay_core::{ModelSource, ProviderId};

    #[test]
    fn speech_request_omits_optional_fields() {
        let req = SpeechRequest {
            model: "m".into(),
            input: "hello".into(),
            voice: None,
            response_format: Some("mp3".into()),
            speed: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(!json.contains("voice"));
        assert!(!json.contains("speed"));
        assert!(json.contains("\"response_format\":\"mp3\""));
    }

    #[test]
    fn engine_kind_follows_provider() {
        let ep = ModelEndpoint {
            source: ModelSource::ThirdParty,
            provider: Some(ProviderId::OpenAi),
            base_url: "https://example/v1".into(),
            model_id: "m".into(),
            api_key: None,
            temperature: 0.3,
            max_tokens: 1024,
            timeout_secs: 60,
            streaming: true,
        };
        let engine = HttpTtsEngine::new(&ep, None, None).unwrap();
        assert_eq!(engine.engine(), TtsEngineKind::Openai);
    }

    #[test]
    fn request_without_text_is_rejected() {
        let ep = ModelEndpoint {
            source: ModelSource::ThirdParty,
            provider: Some(ProviderId::OpenAi),
            base_url: "https://example/v1".into(),
            model_id: "m".into(),
            api_key: None,
            temperature: 0.3,
            max_tokens: 1024,
            timeout_secs: 60,
            streaming: true,
        };
        let engine = HttpTtsEngine::new(&ep, None, None).unwrap();
        assert!(matches!(
            engine.synthesize(&TtsRequest::new("")),
            Err(TtsError::EmptyText)
        ));
    }
}
