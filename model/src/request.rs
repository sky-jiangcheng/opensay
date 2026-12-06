//! 请求/响应 DTO 与 URL 规整。纯数据组装，可单元测试。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        ChatMessage {
            role: "system".to_string(),
            content: content.into(),
        }
    }
    pub fn user(content: impl Into<String>) -> Self {
        ChatMessage {
            role: "user".to_string(),
            content: content.into(),
        }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        ChatMessage {
            role: "assistant".to_string(),
            content: content.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ResponseFormat {
    pub r#type: String,
}

impl ResponseFormat {
    pub fn json_object() -> Self {
        ResponseFormat {
            r#type: "json_object".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub temperature: f32,
    pub max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_format: Option<ResponseFormat>,
}

/// 把 base_url 规整成 chat/completions 的完整地址。
///
/// 兼容三种写法：
/// - `http://127.0.0.1:11434/v1`
/// - `http://127.0.0.1:11434/v1/`
/// - `http://127.0.0.1:11434/v1/chat/completions`
pub fn chat_completions_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

/// 把 base_url 规整成 TTS 的 `audio/speech` 地址。
pub fn audio_speech_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/audio/speech") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/audio/speech")
    }
}

/// 把 base_url 规整成 ASR 的 `audio/transcriptions` 地址。
pub fn audio_transcriptions_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/audio/transcriptions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/audio/transcriptions")
    }
}

/// 把 base_url 规整成模型列表地址。
///
/// 兼容三种写法：
/// - `https://api.deepseek.com/v1`
/// - `https://api.deepseek.com/v1/`
/// - `https://api.deepseek.com/v1/models`
pub fn models_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/models") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/models")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_appends_path() {
        assert_eq!(
            chat_completions_url("http://127.0.0.1:11434/v1"),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
    }

    #[test]
    fn url_handles_trailing_slash() {
        assert_eq!(
            chat_completions_url("https://api.deepseek.com/v1/"),
            "https://api.deepseek.com/v1/chat/completions"
        );
    }

    #[test]
    fn url_is_idempotent() {
        let full = "https://api.deepseek.com/v1/chat/completions";
        assert_eq!(chat_completions_url(full), full);
        assert_eq!(chat_completions_url(&chat_completions_url(full)), full);
    }

    #[test]
    fn tts_url_appends_path() {
        assert_eq!(
            audio_speech_url("https://api.openai.com/v1"),
            "https://api.openai.com/v1/audio/speech"
        );
    }

    #[test]
    fn tts_url_is_idempotent() {
        let full = "https://api.openai.com/v1/audio/speech";
        assert_eq!(audio_speech_url(full), full);
    }

    #[test]
    fn tts_transcriptions_url_appends_path() {
        assert_eq!(
            audio_transcriptions_url("http://127.0.0.1:9000/v1"),
            "http://127.0.0.1:9000/v1/audio/transcriptions"
        );
    }

    #[test]
    fn models_url_appends_path() {
        assert_eq!(
            models_url("https://api.deepseek.com/v1"),
            "https://api.deepseek.com/v1/models"
        );
    }

    #[test]
    fn models_url_handles_trailing_slash() {
        assert_eq!(
            models_url("https://api.deepseek.com/v1/"),
            "https://api.deepseek.com/v1/models"
        );
    }

    #[test]
    fn models_url_is_idempotent() {
        let full = "https://api.deepseek.com/v1/models";
        assert_eq!(models_url(full), full);
        assert_eq!(models_url(&models_url(full)), full);
    }

    #[test]
    fn request_omits_optional_fields() {
        let req = ChatRequest {
            model: "m".into(),
            messages: vec![ChatMessage::user("hi")],
            temperature: 0.3,
            max_tokens: 256,
            stream: None,
            response_format: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(!json.contains("stream"));
        assert!(!json.contains("response_format"));
        assert!(json.contains("\"role\":\"user\""));
    }
}
