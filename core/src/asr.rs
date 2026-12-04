//! ASR（语音识别）框架。
//!
//! Phase 2.5 的目标是**把「说」的入口先接好**，避免后期重构。
//! 最关键的一条约定：**ASR 只负责把语音转成文本，文本照原样进入 `submit_answer`**——
//! 状态机、打分与纠错链路完全不感知语音。语音后置时，接 ASR 不是「改架构」而是「补一条通道」。
//!
//! 与 TTS 对称：
//! - **浏览器引擎**：在 WebView 内用 SpeechRecognition 识别，Rust 侧不参与；
//! - **HTTP 引擎**：Rust 侧发请求，见 `opensay-model::asr`。

use serde::{Deserialize, Serialize};

/// 一次识别的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AsrResult {
    pub text: String,
    /// 置信度，0–1；引擎不给则为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    /// 产生该结果的引擎，用于诊断与报告。
    pub engine: String,
}

impl AsrResult {
    pub fn new(text: impl Into<String>, engine: impl Into<String>) -> Self {
        AsrResult {
            text: text.into(),
            confidence: None,
            engine: engine.into(),
        }
    }

    pub fn with_confidence(mut self, confidence: f32) -> Self {
        self.confidence = Some(confidence);
        self
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AsrError {
    #[error("音频为空")]
    EmptyAudio,
    /// 浏览器引擎由前端执行；Edge 需要 WebSocket 客户端。
    #[error("识别引擎 {0} 暂不支持服务端识别")]
    UnsupportedEngine(String),
    #[error("网络请求失败: {0}")]
    Network(String),
    #[error("识别响应异常: {0}")]
    Audio(String),
}

/// 识别器端口。
///
/// 同步返回文本，与 `TtsSynthesizer` 保持对称，便于在 Tauri 命令里直接调用。
pub trait AsrTranscriber: Send + Sync {
    /// 引擎标识，用于结果与日志。
    fn engine(&self) -> &'static str;

    /// 把音频字节转成文本。
    fn transcribe(&self, audio: &[u8], language: Option<&str>)
        -> Result<AsrResult, AsrError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_roundtrips_through_json() {
        let result = AsrResult::new("My hometown is small.", "http").with_confidence(0.92);
        let json = serde_json::to_string(&result).unwrap();
        let back: AsrResult = serde_json::from_str(&json).unwrap();
        assert_eq!(back, result);
    }

    #[test]
    fn result_without_confidence_skips_field() {
        let result = AsrResult::new("hi", "http");
        let json = serde_json::to_string(&result).unwrap();
        assert!(!json.contains("confidence"));
    }

    #[test]
    fn empty_audio_error_display() {
        assert_eq!(AsrError::EmptyAudio.to_string(), "音频为空");
    }
}
