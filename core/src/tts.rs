//! TTS（文本转语音）框架。
//!
//! 路线图 Phase 2 的目标：在不增加成本的前提下让 AI 回复能被朗读。
//! 分三层：
//! - **P0 浏览器 TTS**：Web Speech API，零配置。合成发生在 WebView 内，
//!   Rust 侧只负责把请求以事件推给前端，由 `frontend/src/tts/browser.ts` 执行；
//! - **P2 三方 TTS**：OpenAI 兼容的 `/audio/speech`，由 Rust 侧发请求，见 `opensay-model::tts`；
//! - **P1 Edge TTS**：需要 WebSocket 客户端（离线环境无 tungstenite），
//!   先以明确错误占位，避免写出半截实现。

use crate::config::TtsEngine;
use serde::{Deserialize, Serialize};

fn default_rate() -> f32 {
    1.0
}
fn default_pitch() -> f32 {
    1.0
}

/// 一条朗读请求。同时是 Rust ↔ 前端的事件载荷。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TtsRequest {
    pub text: String,
    /// 音色标识；`None` 表示使用引擎默认音色。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
    /// BCP-47 语种（如 `ja-JP`）；`None` 时浏览器按界面语言兜底。
    ///
    /// 三方引擎从音色就能推语种，这里主要是给 Web Speech API 用：
    /// 同一个音色读日语和读英语的发音完全不同，语种不能靠猜。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// 语速，[0.5, 2.0]，1.0 为原速。
    #[serde(default = "default_rate")]
    pub rate: f32,
    /// 音高，[0.5, 2.0]。
    #[serde(default = "default_pitch")]
    pub pitch: f32,
}

impl TtsRequest {
    pub fn new(text: impl Into<String>) -> Self {
        TtsRequest {
            text: text.into(),
            voice: None,
            lang: None,
            rate: default_rate(),
            pitch: default_pitch(),
        }
    }

    /// 校验参数。空文本与越界语速/音高在进入引擎前就被拦下。
    pub fn validate(&self) -> Result<(), TtsError> {
        if self.text.trim().is_empty() {
            return Err(TtsError::EmptyText);
        }
        if !(0.5..=2.0).contains(&self.rate) {
            return Err(TtsError::InvalidRate);
        }
        if !(0.5..=2.0).contains(&self.pitch) {
            return Err(TtsError::InvalidPitch);
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TtsError {
    #[error("朗读文本为空")]
    EmptyText,
    #[error("语速必须在 [0.5, 2.0] 区间内")]
    InvalidRate,
    #[error("音高必须在 [0.5, 2.0] 区间内")]
    InvalidPitch,
    /// 该引擎暂不支持服务端合成。浏览器引擎由 WebView 执行；Edge 需要 WebSocket 客户端。
    #[error("引擎 {0:?} 暂不支持服务端合成，请改用浏览器引擎或三方引擎")]
    UnsupportedEngine(TtsEngine),
    #[error("网络请求失败: {0}")]
    Network(String),
    #[error("音频响应异常: {0}")]
    Audio(String),
}

/// 合成器端口。
///
/// 同步返回音频字节，便于在 Tauri 命令里直接调用并把结果推给前端。
/// 浏览器引擎不在此实现——它只能在 WebView 里跑，走事件通道。
///
/// 命名为 `TtsSynthesizer`，避免与配置里的 `TtsEngine` 枚举同名冲突。
pub trait TtsSynthesizer: Send + Sync {
    /// 该引擎对应的配置枚举。
    fn engine(&self) -> TtsEngine;

    /// 合成并返回音频字节（通常为 mp3）。
    fn synthesize(&self, request: &TtsRequest) -> Result<Vec<u8>, TtsError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_rejected() {
        assert!(matches!(
            TtsRequest::new("  ").validate(),
            Err(TtsError::EmptyText)
        ));
    }

    #[test]
    fn out_of_range_rate_is_rejected() {
        let req = TtsRequest {
            text: "hello".into(),
            voice: None,
            lang: None,
            rate: 3.0,
            pitch: 1.0,
        };
        assert!(matches!(req.validate(), Err(TtsError::InvalidRate)));
    }

    #[test]
    fn out_of_range_pitch_is_rejected() {
        let req = TtsRequest {
            text: "hello".into(),
            voice: None,
            lang: None,
            rate: 1.0,
            pitch: 0.1,
        };
        assert!(matches!(req.validate(), Err(TtsError::InvalidPitch)));
    }

    #[test]
    fn valid_request_passes() {
        TtsRequest::new("hello").validate().unwrap();
    }

    #[test]
    fn request_roundtrips_through_json() {
        let req = TtsRequest {
            text: "你好".into(),
            voice: Some("zh-CN-XiaoxiaoNeural".into()),
            lang: Some("zh-CN".into()),
            rate: 1.2,
            pitch: 0.9,
        };
        let json = serde_json::to_string(&req).unwrap();
        let back: TtsRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back, req);
    }
}
