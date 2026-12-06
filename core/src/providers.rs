//! 模型供应商注册表。
//!
//! 目标：配置三方模型时不用自己查文档填 base_url，选供应商即可拿到默认端点、
//! 鉴权要求与流式能力，再按需覆盖单个字段。
//!
//! 两条原则：
//! 1. **预设只填「确定」的信息**——默认端点、是否需要 key、能否流式；
//!    不确定的（如 Azure 的 deployment 路径）不填，交给显式覆盖。
//! 2. **不假设接口**——所有供应商统一走 OpenAI 兼容的 chat/completions，
//!    差异只体现在鉴权与地址上，因此 `custom` 始终可用。

use crate::config::ModelEndpoint;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// 供应商标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderId {
    #[serde(rename = "ollama")]
    Ollama,
    #[serde(rename = "deepseek")]
    Deepseek,
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "azure")]
    Azure,
    #[serde(rename = "moonshot")]
    Moonshot,
    #[serde(rename = "zhipu")]
    Zhipu,
    #[serde(rename = "dashscope")]
    Dashscope,
    #[serde(rename = "custom")]
    Custom,
}

impl ProviderId {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderId::Ollama => "ollama",
            ProviderId::Deepseek => "deepseek",
            ProviderId::OpenAi => "openai",
            ProviderId::Azure => "azure",
            ProviderId::Moonshot => "moonshot",
            ProviderId::Zhipu => "zhipu",
            ProviderId::Dashscope => "dashscope",
            ProviderId::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "ollama" => Some(ProviderId::Ollama),
            "deepseek" => Some(ProviderId::Deepseek),
            "openai" => Some(ProviderId::OpenAi),
            "azure" => Some(ProviderId::Azure),
            "moonshot" => Some(ProviderId::Moonshot),
            "zhipu" => Some(ProviderId::Zhipu),
            "dashscope" => Some(ProviderId::Dashscope),
            "custom" => Some(ProviderId::Custom),
            _ => None,
        }
    }
}

/// 一个供应商的确定信息。
#[derive(Debug, Clone)]
pub struct ProviderSpec {
    pub id: ProviderId,
    pub display_name: &'static str,
    pub base_url: Option<&'static str>,
    pub api_key_required: bool,
    pub supports_streaming: bool,
    pub note: &'static str,
}

impl ProviderSpec {
    /// 用供应商预设合并显式覆盖，得到可发起请求的端点。
    ///
    /// `overrides` 优先：显式给的 base_url / model_id / temperature / api_key 以覆盖为准。
    pub fn resolve(&self, overrides: &ProviderOverride) -> ModelEndpoint {
        ModelEndpoint {
            source: overrides.source.unwrap_or(self.default_source()),
            provider: Some(self.id),
            base_url: overrides
                .base_url
                .clone()
                .or_else(|| self.base_url.map(str::to_string))
                .unwrap_or_default(),
            model_id: overrides.model_id.clone().unwrap_or_default(),
            api_key: overrides.api_key.clone(),
            temperature: overrides.temperature.unwrap_or(0.3),
            max_tokens: overrides.max_tokens.unwrap_or(1024),
            timeout_secs: overrides.timeout_secs.unwrap_or(60),
            streaming: overrides.streaming.unwrap_or(self.supports_streaming),
        }
    }

    fn default_source(&self) -> crate::config::ModelSource {
        match self.id {
            ProviderId::Ollama => crate::config::ModelSource::Local,
            _ => crate::config::ModelSource::ThirdParty,
        }
    }
}

/// 显式覆盖项。全部可选，缺省即用供应商预设。
#[derive(Debug, Clone, Default)]
pub struct ProviderOverride {
    pub source: Option<crate::config::ModelSource>,
    pub base_url: Option<String>,
    pub model_id: Option<String>,
    pub api_key: Option<crate::config::Secret>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub timeout_secs: Option<u64>,
    pub streaming: Option<bool>,
}

/// 内置预设。
pub fn default_registry() -> Vec<ProviderSpec> {
    vec![
        ProviderSpec {
            id: ProviderId::Ollama,
            display_name: "Ollama（本地）",
            base_url: Some("http://127.0.0.1:11434/v1"),
            api_key_required: false,
            supports_streaming: true,
            note: "本地推理，无需鉴权；模型名需与 ollama list 一致",
        },
        ProviderSpec {
            id: ProviderId::Deepseek,
            display_name: "DeepSeek",
            base_url: Some("https://api.deepseek.com/v1"),
            api_key_required: true,
            supports_streaming: true,
            note: "需要 API Key；打分建议固定低温度",
        },
        ProviderId::OpenAi.into_spec(
            "OpenAI",
            Some("https://api.openai.com/v1"),
            true,
            true,
            "需要 API Key；接口与标准 OpenAI 完全一致",
        ),
        ProviderSpec {
            id: ProviderId::Azure,
            display_name: "Azure OpenAI",
            base_url: None,
            api_key_required: true,
            supports_streaming: true,
            note: "无统一默认端点，需填 deployment 路径；建议用 custom",
        },
        ProviderSpec {
            id: ProviderId::Moonshot,
            display_name: "Moonshot（Kimi）",
            base_url: Some("https://api.moonshot.cn/v1"),
            api_key_required: true,
            supports_streaming: true,
            note: "需要 API Key",
        },
        ProviderSpec {
            id: ProviderId::Zhipu,
            display_name: "智谱 GLM",
            base_url: Some("https://open.bigmodel.cn/api/paas/v4"),
            api_key_required: true,
            supports_streaming: true,
            note: "需要 API Key",
        },
        ProviderSpec {
            id: ProviderId::Dashscope,
            display_name: "百炼（Qwen）",
            base_url: Some("https://dashscope.aliyuncs.com/compatible-mode/v1"),
            api_key_required: true,
            supports_streaming: true,
            note: "需要 API Key；兼容模式走 OpenAI 协议",
        },
        ProviderSpec {
            id: ProviderId::Custom,
            display_name: "自定义（OpenAI 兼容）",
            base_url: None,
            api_key_required: false,
            supports_streaming: true,
            note: "任意 OpenAI 兼容服务，需自行填 base_url 与 model_id",
        },
    ]
}

impl ProviderId {
    fn into_spec(
        self,
        display_name: &'static str,
        base_url: Option<&'static str>,
        api_key_required: bool,
        supports_streaming: bool,
        note: &'static str,
    ) -> ProviderSpec {
        ProviderSpec {
            id: self,
            display_name,
            base_url,
            api_key_required,
            supports_streaming,
            note,
        }
    }
}

/// 进程内共享的注册表。
fn registry() -> &'static [ProviderSpec] {
    static REGISTRY: OnceLock<Vec<ProviderSpec>> = OnceLock::new();
    REGISTRY.get_or_init(default_registry).as_slice()
}

/// 查一个供应商。找不到返回 `None`，由调用方决定是报错还是走 `custom`。
pub fn lookup(id: ProviderId) -> Option<&'static ProviderSpec> {
    registry().iter().find(|s| s.id == id)
}

/// 按字符串查供应商。
pub fn lookup_str(id: &str) -> Option<&'static ProviderSpec> {
    ProviderId::parse(id).and_then(lookup)
}

/// 供桌面端渲染供应商下拉的只读视图。
///
/// 后端注册表是唯一事实来源：展示名、默认端点、是否要 key、注意事项都从这里下发，
/// 前端不再自带一份会过期的副本。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub display_name: String,
    pub base_url: Option<String>,
    pub api_key_required: bool,
    pub supports_streaming: bool,
    pub note: String,
}

/// 把注册表导出成前端可用的列表。
pub fn provider_infos() -> Vec<ProviderInfo> {
    registry()
        .iter()
        .map(|spec| ProviderInfo {
            id: spec.id.as_str().to_string(),
            display_name: spec.display_name.to_string(),
            base_url: spec.base_url.map(str::to_string),
            api_key_required: spec.api_key_required,
            supports_streaming: spec.supports_streaming,
            note: spec.note.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_providers_are_parseable() {
        for spec in default_registry() {
            assert_eq!(ProviderId::parse(spec.id.as_str()), Some(spec.id));
        }
    }

    #[test]
    fn known_providers_have_base_url() {
        for id in [
            ProviderId::Deepseek,
            ProviderId::OpenAi,
            ProviderId::Moonshot,
            ProviderId::Zhipu,
            ProviderId::Dashscope,
        ] {
            assert!(
                lookup(id).unwrap().base_url.is_some(),
                "{id:?} 应有默认端点"
            );
        }
    }

    #[test]
    fn azure_and_custom_have_no_default_endpoint() {
        assert_eq!(lookup(ProviderId::Azure).unwrap().base_url, None);
        assert_eq!(lookup(ProviderId::Custom).unwrap().base_url, None);
    }

    #[test]
    fn key_requirements_match_expectation() {
        assert!(!lookup(ProviderId::Ollama).unwrap().api_key_required);
        assert!(lookup(ProviderId::Deepseek).unwrap().api_key_required);
        assert!(!lookup(ProviderId::Custom).unwrap().api_key_required);
    }

    #[test]
    fn resolve_prefers_overrides() {
        let spec = lookup(ProviderId::Deepseek).unwrap();
        let ep = spec.resolve(&ProviderOverride {
            base_url: Some("https://mirror.example/v1".into()),
            model_id: Some("deepseek-chat".into()),
            temperature: Some(0.5),
            ..Default::default()
        });
        assert_eq!(ep.base_url, "https://mirror.example/v1");
        assert_eq!(ep.model_id, "deepseek-chat");
        assert_eq!(ep.temperature, 0.5);
        assert!(ep.streaming);
        assert_eq!(ep.source, crate::config::ModelSource::ThirdParty);
    }

    #[test]
    fn ollama_resolves_to_local_source() {
        let spec = lookup(ProviderId::Ollama).unwrap();
        let ep = spec.resolve(&ProviderOverride {
            model_id: Some("qwen2.5:7b".into()),
            ..Default::default()
        });
        assert_eq!(ep.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(ep.source, crate::config::ModelSource::Local);
    }
}
