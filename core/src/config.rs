//! 配置中心：config.json 的类型定义、校验与敏感字段处理。
//!
//! 设计要点
//! - 配置文件是 PC 与 iOS 之间唯一的契约，必须可校验、可版本化。
//! - `model.api_key` 落盘时只存密文；明文只在内存中出现，绝不写回配置或导出。
//! - 主密钥优先存系统钥匙串（macOS Keychain / Windows Credential Manager /
//!   Linux Secret Service）；不可用时回退 `master.key`（0600），保证离线可用。
//! - 这里的「加密」是带密钥的流加密混淆，用于避免明文泄露；真正的强度依赖
//!   系统钥匙串保存主密钥。

use crate::keychain;
use crate::providers::{self, ProviderId};
use crate::roles::RoleId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 当前配置格式版本。
pub const CONFIG_VERSION: &str = "1.0.0";

/// 加密 API Key 用的主密钥环境变量。
pub const MASTER_ENV: &str = "OPENSAY_MASTER_KEY";

/// 维度权重求和允许的误差。
pub const WEIGHT_TOLERANCE: f32 = 0.01;

/// 用户主目录：Windows 桌面进程只有 USERPROFILE，没有 HOME。
fn home_dir() -> Option<String> {
    let nonempty = |v: String| (!v.trim().is_empty()).then_some(v);
    #[cfg(target_os = "windows")]
    {
        std::env::var("USERPROFILE")
            .ok()
            .and_then(nonempty)
            .or_else(|| std::env::var("HOME").ok().and_then(nonempty))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var("HOME").ok().and_then(nonempty)
    }
}

/// 展开 `~/`：路径拼接交给 PathBuf，Windows 上不会混出反斜杠和斜杠。
pub fn expand_tilde(path: &str) -> String {
    expand_tilde_with_home(path, home_dir().as_deref())
}

fn expand_tilde_with_home(path: &str, home: Option<&str>) -> String {
    let Some(rest) = path.strip_prefix("~/").filter(|r| !r.is_empty()) else {
        return path.to_string();
    };
    match home.filter(|h| !h.is_empty()) {
        Some(home) => PathBuf::from(home)
            .join(rest)
            .to_string_lossy()
            .into_owned(),
        None => path.to_string(),
    }
}

/// Windows 配置目录：APPDATA\opensay，缺 APPDATA 时用 USERPROFILE 推回同一位置。
/// 非 Windows 只由单测调用，否则 clippy -D warnings 会报 dead_code。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_config_dir(appdata: Option<String>, profile: Option<String>) -> Option<PathBuf> {
    let nonempty = |v: String| (!v.trim().is_empty()).then_some(PathBuf::from(v));
    appdata
        .and_then(nonempty)
        .map(|p| p.join("opensay"))
        .or_else(|| {
            profile
                .and_then(nonempty)
                .map(|p| p.join("AppData").join("Roaming").join("opensay"))
        })
}

/// 默认配置路径：显式 XDG_CONFIG_HOME 仍优先；Windows 默认落在 APPDATA\opensay，
/// 其余平台沿用 XDG_CONFIG_HOME / HOME/.config，不再依赖 Windows 上缺失的 HOME。
pub fn config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("opensay").join("config.json");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = windows_config_dir(std::env::var("APPDATA").ok(), home_dir()) {
            return dir.join("config.json");
        }
    }
    PathBuf::from(home_dir().unwrap_or_default())
        .join(".config")
        .join("opensay")
        .join("config.json")
}

pub fn master_key_path() -> PathBuf {
    config_path().with_file_name("master.key")
}

/// 读取本地主密钥文件。它是主密钥的唯一真相源。
fn read_master_key_file() -> Option<String> {
    std::fs::read_to_string(master_key_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 主密钥：环境变量优先（显式覆盖），其次系统钥匙串，最后本地文件。
///
/// 环境变量优先用于显式覆盖场景；正常启动时钥匙串与文件由 `ensure_master_key`
/// 保持一致，不会出现密钥不一致导致的 401。
pub fn load_master_key() -> Option<String> {
    std::env::var(MASTER_ENV)
        .ok()
        .filter(|k| !k.is_empty())
        .or_else(keychain::load)
        .or_else(read_master_key_file)
}

/// 把主密钥注入环境变量；已有则不覆盖。
pub fn load_master_into_env() {
    if std::env::var(MASTER_ENV)
        .map(|v| !v.is_empty())
        .unwrap_or(false)
    {
        return;
    }
    if let Some(key) = load_master_key() {
        std::env::set_var(MASTER_ENV, key);
    }
}

fn rand_u64() -> u64 {
    // 主密钥是加密边界，必须用操作系统熵源，不能用时间戳 + PID（可预测）。
    // 仅在 OS 随机源不可用时回退到时间戳 + PID，保证老环境不崩。
    let mut bytes = [0u8; 8];
    if getrandom::getrandom(&mut bytes).is_ok() {
        return u64::from_ne_bytes(bytes);
    }
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    t ^ (std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// 生成 6 位数字配对码（含前导零），用于局域网只读服务的访问校验。
///
/// 每次启动服务重新生成，避免配对码长期不变；随机源与主密钥一致。
pub fn pairing_code() -> String {
    format!("{:06}", rand_u64() % 1_000_000)
}

/// 取已有主密钥；没有则生成并持久化。
///
/// 优先级：环境变量 → 系统钥匙串 → master.key → 新生成。
/// 从文件读到旧密钥时自动迁移到钥匙串；钥匙串不可用时静默保留文件回退。
/// 返回值一定同步进环境变量，保证同进程内加解密用的是同一个密钥。
pub fn ensure_master_key() -> String {
    if let Some(key) = load_master_key() {
        std::env::set_var(MASTER_ENV, &key);
        // 旧版本只有 master.key：迁移到钥匙串，文件保留作回退。
        if read_master_key_file().is_some() {
            let _ = keychain::save(&key);
        }
        return key;
    }
    let key = format!("opensay-{v:016x}", v = rand_u64());
    save_master_key(&key);
    key
}

/// 写入主密钥到系统钥匙串，并同步进环境变量。
///
/// 钥匙串不可用时回退写 `master.key`（权限 600），保证离线/无桌面会话环境可用。
/// 文件写入失败只告警，不阻断本次配置。
pub fn save_master_key(key: &str) {
    std::env::set_var(MASTER_ENV, key);
    if keychain::save(key) {
        return;
    }
    let path = master_key_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&path, key).is_err() {
        eprintln!(
            "警告：无法写入系统钥匙串或 {}，本次仍可继续，但重启后需重新输入",
            path.display()
        );
    } else {
        set_private(&path);
    }
}

/// 把配置写到默认路径（CLI 与桌面端共用同一份）。
pub fn save_config_file(config: &Config) -> Result<PathBuf, ConfigError> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, config.to_pretty_json()?)?;
    // 配置文件里含 API Key 密文，权限与 master.key 保持一致（0600）。
    set_private(&path);
    Ok(path)
}

/// 更换模型供应商的请求。
///
/// 用具名字段而不是一串位置参数：`api_key` / `base_url` / `chat` 都是
/// `Option`，位置传参时编译器无法阻止把值传错顺序。
#[derive(Debug, Clone)]
pub struct ProviderConfigRequest<'a> {
    /// 目标供应商。
    pub provider: ProviderId,
    /// 打分模型名。
    pub model_id: &'a str,
    /// 明文 API Key。留空表示不修改（切换供应商时视为清空）。
    pub api_key: Option<&'a str>,
    /// 显式端点。留空则用供应商预设。
    pub base_url: Option<String>,
    /// 采样温度。
    pub temperature: f32,
    /// 对话模型覆盖。
    pub chat: Option<ChatOverride>,
}

/// 在 `base` 之上更换模型供应商，其余配置（语音、纠正策略、持久化）原样保留。
/// 明文 Key 只在此处加密一次。
///
/// 同一供应商下 `api_key` 留空表示不修改；**切换供应商时旧 Key 与旧端点一律丢弃**，
/// 避免把上一家的密钥/地址误发给新供应商。
pub fn build_provider_config(
    base: &Config,
    request: ProviderConfigRequest<'_>,
    master_key: &str,
) -> Result<Config, ConfigError> {
    let ProviderConfigRequest {
        provider,
        model_id,
        api_key,
        base_url,
        temperature,
        chat,
    } = request;
    let spec = providers::lookup(provider)
        .ok_or_else(|| ConfigError::invalid("provider", "未知供应商"))?;
    let switched = base.model.provider != Some(provider);
    // 前端禁用供应商下拉后仍可能把旧端点带回；切换供应商时视同未提供。
    let explicit_url = base_url
        .map(|url| url.trim().to_string())
        .filter(|url| !url.is_empty())
        .filter(|url| !(switched && base.model.base_url.as_deref() == Some(url.as_str())));
    let mut config = base.clone();
    config.model = ModelConfig {
        source: if provider == ProviderId::Ollama {
            ModelSource::Local
        } else {
            ModelSource::ThirdParty
        },
        provider: Some(provider),
        base_url: Some(
            explicit_url.unwrap_or_else(|| spec.base_url.unwrap_or_default().to_string()),
        ),
        model_id: model_id.to_string(),
        api_key: match api_key.map(str::trim).filter(|k| !k.is_empty()) {
            Some(plain) => Some(Secret::from_plaintext(plain, master_key)),
            None if switched => None,
            None => base.model.api_key.clone(),
        },
        temperature,
        chat,
        max_tokens: base.model.max_tokens,
        timeout_secs: base.model.timeout_secs,
    };
    config.validate()?;
    Ok(config)
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("配置 JSON 解析失败: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("读取配置失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("配置版本 {actual} 与当前支持的 {supported} 不兼容")]
    VersionMismatch { actual: String, supported: String },
    #[error("字段 `{field}` 非法: {reason}")]
    Invalid { field: String, reason: String },
    #[error("密钥处理失败: {0}")]
    Crypto(String),
}

impl ConfigError {
    fn invalid(field: impl Into<String>, reason: impl Into<String>) -> Self {
        ConfigError::Invalid {
            field: field.into(),
            reason: reason.into(),
        }
    }
}

// ---------------------------------------------------------------------------
// 枚举
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Persona {
    /// 鼓励型外教。
    Encouraging,
    /// 严谨纠错老师。
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "en-US")]
    EnUs,
    #[serde(rename = "en-GB")]
    EnGb,
    #[serde(rename = "ja")]
    Ja,
    #[serde(rename = "de")]
    De,
    #[serde(rename = "es")]
    Es,
}

impl Language {
    /// Wire format used by config files and database columns.
    pub fn as_str(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::EnUs => "en-US",
            Language::EnGb => "en-GB",
            Language::Ja => "ja",
            Language::De => "de",
            Language::Es => "es",
        }
    }

    /// Parse a stored language code; unknown values are rejected, never guessed.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "en" => Some(Language::En),
            "en-US" => Some(Language::EnUs),
            "en-GB" => Some(Language::EnGb),
            "ja" => Some(Language::Ja),
            "de" => Some(Language::De),
            "es" => Some(Language::Es),
            _ => None,
        }
    }

    /// Collapse accent variants to the base target language.
    pub fn base(self) -> Language {
        match self {
            Language::EnUs | Language::EnGb => Language::En,
            other => other,
        }
    }

    /// Chinese display name used by the prompt text and the UI.
    pub fn label_zh(self) -> &'static str {
        match self.base() {
            Language::Ja => "日语",
            Language::De => "德语",
            Language::Es => "西班牙语",
            _ => "英语",
        }
    }

    /// English name used inside English instructions ("reply in Japanese").
    pub fn label_en(self) -> &'static str {
        match self.base() {
            Language::Ja => "Japanese",
            Language::De => "German",
            Language::Es => "Spanish",
            _ => "English",
        }
    }

    /// BCP-47 locale for speech synthesis and recognition.
    pub fn voice_locale(self) -> &'static str {
        match self {
            Language::En | Language::EnUs => "en-US",
            Language::EnGb => "en-GB",
            Language::Ja => "ja-JP",
            Language::De => "de-DE",
            Language::Es => "es-ES",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguage {
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en-US")]
    EnUs,
    #[serde(rename = "ja-JP")]
    JaJp,
    #[serde(rename = "de-DE")]
    DeDe,
    #[serde(rename = "es-ES")]
    EsEs,
}

impl UiLanguage {
    /// Wire format used by config files and database columns.
    pub fn as_str(self) -> &'static str {
        match self {
            UiLanguage::ZhCn => "zh-CN",
            UiLanguage::EnUs => "en-US",
            UiLanguage::JaJp => "ja-JP",
            UiLanguage::DeDe => "de-DE",
            UiLanguage::EsEs => "es-ES",
        }
    }

    /// Parse a stored UI language code; unknown values are rejected.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "zh-CN" => Some(UiLanguage::ZhCn),
            "en-US" => Some(UiLanguage::EnUs),
            "ja-JP" => Some(UiLanguage::JaJp),
            "de-DE" => Some(UiLanguage::DeDe),
            "es-ES" => Some(UiLanguage::EsEs),
            _ => None,
        }
    }

    /// Chinese display name of the interface / comment language.
    pub fn label_zh(self) -> &'static str {
        match self {
            UiLanguage::ZhCn => "中文",
            UiLanguage::EnUs => "英文",
            UiLanguage::JaJp => "日文",
            UiLanguage::DeDe => "德文",
            UiLanguage::EsEs => "西班牙文",
        }
    }

    /// English name used when the surrounding instruction is English.
    pub fn label_en(self) -> &'static str {
        match self {
            UiLanguage::ZhCn => "Chinese",
            UiLanguage::EnUs => "English",
            UiLanguage::JaJp => "Japanese",
            UiLanguage::DeDe => "German",
            UiLanguage::EsEs => "Spanish",
        }
    }

    /// Keep the default out of serialized configs so older binaries still read them.
    fn is_default(&self) -> bool {
        *self == UiLanguage::ZhCn
    }
}

impl Default for Language {
    fn default() -> Self {
        Language::En
    }
}

impl Default for UiLanguage {
    fn default() -> Self {
        UiLanguage::ZhCn
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    /// 本地 Ollama。
    Local,
    /// 自建或官方远端。
    Remote,
    /// 第三方 OpenAI 兼容服务。注意：schema 与配置里用的是连字符 `third-party`，需显式 rename。
    #[serde(rename = "third-party")]
    ThirdParty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsEngine {
    Browser,
    Edge,
    Openai,
    Azure,
}

/// 语音识别引擎。
///
/// - `browser`：WebView 内的 SpeechRecognition，零成本；
/// - `http`：Rust 侧调 OpenAI 兼容的 `/audio/transcriptions`；
/// - `edge` / `custom`：需要额外客户端，当前预留。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsrEngine {
    Browser,
    Http,
    Edge,
    Custom,
}

// ---------------------------------------------------------------------------
// 敏感字段
// ---------------------------------------------------------------------------

/// 只保存密文的密钥。Serialize 永远输出密文，明文只能通过 `expose` 取回。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    /// 用主密钥把明文加密成 `Secret`。
    pub fn from_plaintext(plain: &str, master_key: &str) -> Self {
        Secret(encrypt_secret(plain, master_key))
    }

    /// 用主密钥解出明文。仅在真正发起请求时调用。
    pub fn expose(&self, master_key: &str) -> Result<String, ConfigError> {
        decrypt_secret(&self.0, master_key)
    }

    /// 密文本身，用于落盘与导出。
    pub fn ciphertext(&self) -> &str {
        &self.0
    }

    /// 直接以已有密文构造（例如从配置文件读回）。
    pub fn from_ciphertext(cipher: impl Into<String>) -> Self {
        Secret(cipher.into())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// 带密钥的流加密混淆（同一密钥 + 同一明文结果确定，便于配置对比）。
///
/// 注意：这不是 AEAD，不提供完整性保护。生产环境应把主密钥放进系统钥匙串。
pub fn encrypt_secret(plain: &str, master_key: &str) -> String {
    let ks = keystream(master_key, plain.len());
    let out: Vec<u8> = plain
        .as_bytes()
        .iter()
        .zip(ks)
        .map(|(b, k)| b ^ k)
        .collect();
    hex_encode(&out)
}

pub fn decrypt_secret(cipher_hex: &str, master_key: &str) -> Result<String, ConfigError> {
    let bytes =
        hex_decode(cipher_hex).ok_or_else(|| ConfigError::Crypto("密文不是合法十六进制".into()))?;
    let ks = keystream(master_key, bytes.len());
    let plain: Vec<u8> = bytes.iter().zip(ks).map(|(b, k)| b ^ k).collect();
    String::from_utf8(plain).map_err(|_| ConfigError::Crypto("解密结果不是合法 UTF-8".into()))
}

fn keystream(key: &str, len: usize) -> Vec<u8> {
    // FNV-1a 生成种子，再用 xorshift64* 产生伪随机流。
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut x = h | 1;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        out.push((x & 0xff) as u8);
    }
    out
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// 把文件权限收紧到 0600（仅属主可读写）。非 Unix 平台无操作。
fn set_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for pair in bytes.chunks(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// 配置结构
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: String,
    pub app: AppConfig,
    pub model: ModelConfig,
    pub tts: TtsConfig,
    /// 语音识别。默认 `browser`，缺省时自动补全，老配置无需改动。
    #[serde(default)]
    pub asr: AsrConfig,
    pub correction: CorrectionConfig,
    pub persistence: PersistenceConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    pub name: String,
    pub persona: Persona,
    /// Target language to practise. Keeps the legacy key `language` for compatibility.
    pub language: Language,
    /// UI and coach-note language. Defaults to zh-CN for legacy configs.
    #[serde(default, skip_serializing_if = "UiLanguage::is_default")]
    pub ui_language: UiLanguage,
    /// Explicit BCP-47 locale override; falls back to `language.voice_locale()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_locale: Option<String>,
    /// 当前选择的对话对象。留空时用默认角色（英语老师）。
    ///
    /// 选谁陪你练，决定了聊天的语气与默认话题：妈妈唠叨、爸爸稳重、
    /// 老师严谨、同学活泼、鹦鹉天真。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelConfig {
    pub source: ModelSource,
    /// 供应商标识。留空时按 `source` 推断（local→ollama，remote/third-party→custom）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    /// 不填则用供应商预设的默认端点；`custom` / `azure` 必须显式给出。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub model_id: String,
    /// 只有密文，禁止写入明文。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    #[serde(default = "default_temperature")]
    pub temperature: f32,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// 可选的对话模型覆盖。打分用小模型求稳，对话可用更强的模型。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatOverride>,
}

/// 解析后的、可直接用于发起请求的模型连接参数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelEndpoint {
    pub source: ModelSource,
    /// 供应商标识，用于诊断与报告。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    pub base_url: String,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout_secs: u64,
    /// 该端点是否支持流式；来自供应商预设或显式覆盖。
    pub streaming: bool,
}

/// 对话模型的局部覆盖：只写需要改的字段，其余继承顶层 `model`。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ModelSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    /// 覆盖流式能力；不填则跟随供应商预设。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming: Option<bool>,
}

impl ChatOverride {
    /// 覆盖里是否没有任何实质字段。
    ///
    /// 用于「保存后清理」：当所有覆盖项都回到跟随打分模型时，整个覆盖对象就不该留在配置里，
    /// 否则配置文件会堆出一堆语义为空的字段。
    pub fn is_effectively_empty(&self) -> bool {
        self.provider.is_none()
            && self.source.is_none()
            && self.base_url.is_none()
            && self.model_id.is_none()
            && self.api_key.is_none()
            && self.temperature.is_none()
            && self.max_tokens.is_none()
            && self.timeout_secs.is_none()
            && self.streaming.is_none()
    }
}

impl ModelConfig {
    /// 解析打分端点：先取 `chat` 覆盖里的字段，否则取顶层，再回落供应商预设。
    pub fn resolve_endpoint(&self, overrides: Option<&ChatOverride>) -> ModelEndpoint {
        let provider_id = overrides.and_then(|c| c.provider).or(self.provider);
        let spec = providers::lookup(provider_id.unwrap_or(ProviderId::Custom))
            .expect("供应商注册表必须包含 custom");

        let base_url = overrides
            .and_then(|c| c.base_url.clone())
            .or_else(|| self.base_url.clone())
            .unwrap_or_else(|| spec.base_url.unwrap_or("").to_string());
        let model_id = overrides
            .and_then(|c| c.model_id.clone())
            .unwrap_or_else(|| self.model_id.clone());
        let api_key = overrides
            .and_then(|c| c.api_key.clone())
            .or_else(|| self.api_key.clone());
        let temperature = overrides
            .and_then(|c| c.temperature)
            .unwrap_or(self.temperature);
        let max_tokens = overrides
            .and_then(|c| c.max_tokens)
            .unwrap_or(self.max_tokens);
        let timeout_secs = overrides
            .and_then(|c| c.timeout_secs)
            .unwrap_or(self.timeout_secs);
        let streaming = overrides
            .and_then(|c| c.streaming)
            .unwrap_or(spec.supports_streaming);

        ModelEndpoint {
            source: overrides.and_then(|c| c.source).unwrap_or(self.source),
            provider: provider_id,
            base_url,
            model_id,
            api_key,
            temperature,
            max_tokens,
            timeout_secs,
            streaming,
        }
    }

    /// 打分所用的端点。
    pub fn scoring_endpoint(&self) -> ModelEndpoint {
        self.resolve_endpoint(None)
    }

    /// 对话所用的端点：`chat` 覆盖优先，缺失字段回落到顶层与供应商预设。
    pub fn chat_endpoint(&self) -> ModelEndpoint {
        self.resolve_endpoint(self.chat.as_ref())
    }

    /// 校验一个已解析的端点，把字段名带上前缀以便前端定位。
    fn validate_endpoint(&self, endpoint: &ModelEndpoint, field: &str) -> Result<(), ConfigError> {
        if endpoint.base_url.trim().is_empty() {
            return Err(ConfigError::invalid(
                format!("{field}.base_url"),
                "不能为空（或指定 provider 以使用预设端点）",
            ));
        }
        if !(endpoint.base_url.starts_with("http://") || endpoint.base_url.starts_with("https://"))
        {
            return Err(ConfigError::invalid(
                format!("{field}.base_url"),
                "必须以 http:// 或 https:// 开头",
            ));
        }
        if endpoint.model_id.trim().is_empty() {
            return Err(ConfigError::invalid(
                format!("{field}.model_id"),
                "不能为空",
            ));
        }
        if !(0.0..=2.0).contains(&endpoint.temperature) {
            return Err(ConfigError::invalid(
                format!("{field}.temperature"),
                "必须在 [0, 2] 区间内",
            ));
        }
        if endpoint.max_tokens == 0 {
            return Err(ConfigError::invalid(
                format!("{field}.max_tokens"),
                "必须大于 0",
            ));
        }
        if endpoint.timeout_secs == 0 {
            return Err(ConfigError::invalid(
                format!("{field}.timeout_secs"),
                "必须大于 0",
            ));
        }

        if let Some(id) = endpoint.provider {
            let spec = providers::lookup(id)
                .ok_or_else(|| ConfigError::invalid(format!("{field}.provider"), "未知供应商"))?;
            if spec.api_key_required && endpoint.api_key.is_none() {
                return Err(ConfigError::invalid(
                    format!("{field}.api_key"),
                    format!("供应商 {id:?} 需要 API Key"),
                ));
            }
        }

        Ok(())
    }
}

fn default_temperature() -> f32 {
    0.3
}
fn default_max_tokens() -> u32 {
    1024
}
fn default_timeout_secs() -> u64 {
    60
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TtsConfig {
    pub engine: TtsEngine,
    pub enabled: bool,
    #[serde(default)]
    pub voice: Option<String>,
    /// 按目标语言指定音色，键为语种代码（`en` / `ja` / `de` / `es`）。
    ///
    /// 三方 TTS 的音色是按语言划分的：拿英语音色读日语会读出外语口音，
    /// 所以换语言必须换音色。没有配置对应语言时回落到 `voice`。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub voices: BTreeMap<String, String>,
    #[serde(default = "default_rate")]
    pub rate: f32,
    #[serde(default = "default_pitch")]
    pub pitch: f32,
}

impl TtsConfig {
    /// 目标语言对应的音色：先按完整代码找（`en-GB`），再按基础语言找（`en`），最后回落 `voice`。
    pub fn voice_for(&self, language: Language) -> Option<&str> {
        self.voices
            .get(language.as_str())
            .or_else(|| self.voices.get(language.base().as_str()))
            .map(String::as_str)
            .or(self.voice.as_deref())
    }
}

fn default_rate() -> f32 {
    1.0
}
fn default_pitch() -> f32 {
    1.0
}

/// 语音识别配置。
///
/// 默认 `browser`：零成本、零配置，识别在 WebView 内完成。
/// 要接三方或本地 Whisper，把 `engine` 改成 `http` 并填 `base_url` / `model_id`。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AsrConfig {
    pub engine: AsrEngine,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 识别语种，例如 `en`。不填则跟随 `app.language`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// `http` 引擎的端点；不填则取供应商预设。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
}

fn default_true() -> bool {
    true
}

impl Default for AsrConfig {
    fn default() -> Self {
        AsrConfig {
            engine: AsrEngine::Browser,
            enabled: true,
            language: None,
            base_url: None,
            model_id: None,
            api_key: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectionConfig {
    #[serde(default)]
    pub persona: Option<Persona>,
    pub rubric: Rubric,
    pub thresholds: Thresholds,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rubric {
    pub dimensions: Vec<RubricDimension>,
}

impl Rubric {
    /// 目标语言的预设维度表。
    ///
    /// 评分标准不是语言中立的：雅思四维套到日语会漏掉敬语与文体，套到德语会漏掉格与性，
    /// 套到西语会漏掉虚拟式。四份预设的权重见 `examples/rubrics/*.json`（与本函数一一对应，
    /// 有测试盯着两边不许漂）。英语预设与历史默认逐字一致。
    pub fn for_language(language: Language) -> Rubric {
        let dims: &[(&str, f32)] = match language.base() {
            Language::Ja => &[
                ("语法与助词", 0.25),
                ("敬语与文体", 0.25),
                ("用词与搭配", 0.25),
                ("连贯与自然度", 0.25),
            ],
            Language::De => &[
                ("语法：格与性", 0.25),
                ("语序与从句", 0.2),
                ("用词与语域", 0.3),
                ("连贯性", 0.25),
            ],
            Language::Es => &[
                ("动词变位与式", 0.3),
                ("ser/estar 与介词", 0.2),
                ("用词与语域", 0.25),
                ("连贯性", 0.25),
            ],
            _ => &[
                ("语法", 0.3),
                ("用词地道性", 0.3),
                ("句式多样性", 0.2),
                ("连贯性", 0.2),
            ],
        };
        Rubric {
            dimensions: dims
                .iter()
                .map(|(name, weight)| RubricDimension {
                    name: (*name).to_string(),
                    weight: *weight,
                })
                .collect(),
        }
    }

    /// 是否仍是某个内置预设（也就是没被用户改过）。
    pub fn is_builtin_preset(&self) -> bool {
        [Language::En, Language::Ja, Language::De, Language::Es]
            .iter()
            .any(|language| *self == Rubric::for_language(*language))
    }

    /// 按名字查权重；找不到返回 0，交给加权总分自行兜底。
    pub fn weight_for(&self, name: &str) -> f32 {
        self.dimensions
            .iter()
            .find(|d| d.name == name)
            .map(|d| d.weight)
            .unwrap_or(0.0)
    }

    /// rubric 里是否存在同名维度。
    ///
    /// 与 `weight_for` 分开：权重本身允许为 0，不能用「权重非零」来判断名字是否命中。
    pub fn has_dimension(&self, name: &str) -> bool {
        self.dimensions.iter().any(|d| d.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RubricDimension {
    pub name: String,
    pub weight: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thresholds {
    /// 达到即确认通过。
    pub confirm_score: u8,
    /// 达到即自动放行。
    pub auto_pass_score: u8,
    /// 同一轮最多允许的提交次数。
    pub max_attempts: u32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Thresholds {
            confirm_score: 85,
            auto_pass_score: 90,
            // 陪练单次提交即放行：用户发一句，教练直接给出更优表达与点评并续聊，
            // 不再要求改到达标。保留字段只为兼容旧配置，默认不再是 3 次重试。
            max_attempts: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersistenceConfig {
    pub db_path: String,
    #[serde(default = "default_history_limit")]
    pub history_limit: u32,
}

fn default_history_limit() -> u32 {
    500
}

impl Default for Config {
    fn default() -> Self {
        Config {
            version: CONFIG_VERSION.to_string(),
            app: AppConfig {
                name: "开口 OpenSay".to_string(),
                persona: Persona::Encouraging,
                language: Language::En,
                ui_language: UiLanguage::ZhCn,
                voice_locale: None,
                role: None,
            },
            model: ModelConfig {
                source: ModelSource::Local,
                provider: Some(ProviderId::Ollama),
                base_url: None,
                model_id: "qwen2.5:7b".to_string(),
                api_key: None,
                temperature: default_temperature(),
                max_tokens: default_max_tokens(),
                timeout_secs: default_timeout_secs(),
                chat: None,
            },
            tts: TtsConfig {
                engine: TtsEngine::Browser,
                enabled: true,
                voice: None,
                voices: BTreeMap::new(),
                rate: default_rate(),
                pitch: default_pitch(),
            },
            correction: CorrectionConfig {
                persona: Some(Persona::Encouraging),
                rubric: Rubric {
                    dimensions: vec![
                        RubricDimension {
                            name: "语法".to_string(),
                            weight: 0.3,
                        },
                        RubricDimension {
                            name: "用词地道性".to_string(),
                            weight: 0.3,
                        },
                        RubricDimension {
                            name: "句式多样性".to_string(),
                            weight: 0.2,
                        },
                        RubricDimension {
                            name: "连贯性".to_string(),
                            weight: 0.2,
                        },
                    ],
                },
                thresholds: Thresholds::default(),
            },
            asr: AsrConfig::default(),
            persistence: PersistenceConfig {
                db_path: "~/Library/Application Support/opensay/coach.db".to_string(),
                history_limit: default_history_limit(),
            },
        }
    }
}

// ---------------------------------------------------------------------------
// 加载 / 序列化 / 校验
// ---------------------------------------------------------------------------

impl Config {
    pub fn from_json(raw: &str) -> Result<Self, ConfigError> {
        let mut cfg: Config = serde_json::from_str(raw)?;
        // 手改配置把 language 换成日语、rubric 还停在英语预设时，按新语言对齐一次；
        // 用户自己写的维度不动。
        cfg.sync_rubric_preset();
        cfg.validate()?;
        Ok(cfg)
    }

    /// 切目标语言：清掉 BCP-47 覆盖，预设 rubric 换成新语言的（自定义 rubric 不动）。
    pub fn set_target_language(&mut self, language: Language) {
        self.app.language = language;
        self.app.voice_locale = None;
        self.sync_rubric_preset();
    }

    /// 预设 rubric 跟着目标语言走；用户改过维度就不碰。
    pub fn sync_rubric_preset(&mut self) {
        if self.correction.rubric.is_builtin_preset() {
            self.correction.rubric = Rubric::for_language(self.app.language);
        }
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let raw = std::fs::read_to_string(path)?;
        Self::from_json(&raw)
    }

    pub fn to_pretty_json(&self) -> Result<String, ConfigError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// 全量校验。任何一条不满足都返回明确的字段级错误。
    pub fn validate(&self) -> Result<(), ConfigError> {
        // 1. 版本
        let supported = major_version(CONFIG_VERSION).unwrap_or(0);
        let actual = major_version(&self.version)
            .ok_or_else(|| ConfigError::invalid("version", "必须是 x.y.z 形式的 SemVer"))?;
        if actual > supported {
            return Err(ConfigError::VersionMismatch {
                actual: self.version.clone(),
                supported: CONFIG_VERSION.to_string(),
            });
        }

        // 2. 应用
        if self.app.name.trim().is_empty() {
            return Err(ConfigError::invalid("app.name", "不能为空"));
        }

        // 3. 模型：解析出打分与对话两个端点后统一校验
        // （供应商预设会填充 base_url，未覆盖时无需显式填写）
        self.model
            .validate_endpoint(&self.model.scoring_endpoint(), "model")?;
        if self.model.chat.is_some() {
            self.model
                .validate_endpoint(&self.model.chat_endpoint(), "model.chat")?;
        }

        // 4. 打分维度
        if self.correction.rubric.dimensions.is_empty() {
            return Err(ConfigError::invalid(
                "correction.rubric.dimensions",
                "至少需要一个评分维度",
            ));
        }
        let mut weight_sum = 0.0f32;
        for (i, dim) in self.correction.rubric.dimensions.iter().enumerate() {
            if dim.name.trim().is_empty() {
                return Err(ConfigError::invalid(
                    format!("correction.rubric.dimensions[{i}].name"),
                    "不能为空",
                ));
            }
            if !(0.0..=1.0).contains(&dim.weight) {
                return Err(ConfigError::invalid(
                    format!("correction.rubric.dimensions[{i}].weight"),
                    "必须在 [0, 1] 区间内",
                ));
            }
            weight_sum += dim.weight;
        }
        if (weight_sum - 1.0).abs() > WEIGHT_TOLERANCE {
            return Err(ConfigError::invalid(
                "correction.rubric.dimensions",
                format!("权重之和应为 1.0（容差 {WEIGHT_TOLERANCE}），当前为 {weight_sum:.4}"),
            ));
        }

        // 5. 阈值
        let th = &self.correction.thresholds;
        if th.confirm_score > 100 || th.auto_pass_score > 100 {
            return Err(ConfigError::invalid(
                "correction.thresholds",
                "分数阈值必须在 [0, 100] 区间内",
            ));
        }
        if th.confirm_score > th.auto_pass_score {
            return Err(ConfigError::invalid(
                "correction.thresholds",
                "confirm_score 必须小于或等于 auto_pass_score",
            ));
        }
        if th.max_attempts == 0 {
            return Err(ConfigError::invalid(
                "correction.thresholds.max_attempts",
                "必须至少为 1",
            ));
        }

        // 5.5 语音识别（默认浏览器引擎，无需端点）
        if let Some(lang) = &self.asr.language {
            if lang.trim().is_empty() {
                return Err(ConfigError::invalid("asr.language", "不能为空"));
            }
        }
        if matches!(self.asr.engine, AsrEngine::Http | AsrEngine::Custom) {
            let has_endpoint = self
                .asr
                .base_url
                .as_ref()
                .map(|u| !u.trim().is_empty())
                .unwrap_or(false);
            if !has_endpoint {
                return Err(ConfigError::invalid(
                    "asr.base_url",
                    "http / custom 引擎必须提供识别端点",
                ));
            }
        }

        // 6. 持久化
        if self.persistence.db_path.trim().is_empty() {
            return Err(ConfigError::invalid("persistence.db_path", "不能为空"));
        }

        Ok(())
    }

    /// 生成给 iOS 的只读配置：剥掉全部密钥，其余原样。
    pub fn to_client_snapshot(&self) -> Result<String, ConfigError> {
        let mut copy = self.clone();
        copy.model.api_key = None;
        if let Some(chat) = copy.model.chat.as_mut() {
            chat.api_key = None;
        }
        copy.asr.api_key = None;
        Ok(serde_json::to_string_pretty(&copy)?)
    }
}

fn major_version(v: &str) -> Option<u32> {
    v.trim().split('.').next()?.trim().parse().ok()
}

// ---------------------------------------------------------------------------
// 单元测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn expand_tilde_uses_provided_home() {
        let got = expand_tilde_with_home(
            "~/Library/Application Support/opensay/coach.db",
            Some("/home/u"),
        );
        assert_eq!(
            got,
            PathBuf::from("/home/u/Library/Application Support/opensay/coach.db").to_string_lossy()
        );
    }

    #[test]
    fn expand_tilde_leaves_unexpandable_paths_alone() {
        assert_eq!(expand_tilde_with_home("~/a", None), "~/a");
        assert_eq!(expand_tilde_with_home("~", Some("/home/u")), "~");
        assert_eq!(expand_tilde_with_home("/abs/a", Some("/home/u")), "/abs/a");
    }

    #[test]
    fn windows_config_dir_prefers_appdata_then_userprofile() {
        let appdata = r"C:\Users\u\AppData\Roaming";
        let profile = r"C:\Users\u";
        let got = windows_config_dir(Some(appdata.into()), Some(profile.into())).unwrap();
        assert_eq!(got, PathBuf::from(appdata).join("opensay"));
        let got = windows_config_dir(None, Some(profile.into())).unwrap();
        assert_eq!(
            got,
            PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("opensay")
        );
        assert!(windows_config_dir(None, None).is_none());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn config_path_honors_xdg_override() {
        static ENV_LOCK: Mutex<()> = Mutex::new(());
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let previous = std::env::var_os("XDG_CONFIG_HOME");
        std::env::set_var("XDG_CONFIG_HOME", "/tmp/opensay-xdg-probe");
        let got = config_path();
        match previous {
            Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
        assert_eq!(
            got,
            PathBuf::from("/tmp/opensay-xdg-probe/opensay/config.json")
        );
    }

    fn sample() -> Config {
        Config::default()
    }

    /// 主密钥熵源：连续生成应互不相同，说明用的是 OS 随机源而非可预测的时间戳+PID。
    #[test]
    fn rand_u64_draws_differently() {
        let a = rand_u64();
        let b = rand_u64();
        assert_ne!(a, b, "连续两次主密钥熵应不同，否则可被预测");
    }

    /// 配对码必须是 6 位数字，且允许前导零。
    #[test]
    fn pairing_code_is_six_digits() {
        for _ in 0..32 {
            let code = pairing_code();
            assert_eq!(code.len(), 6, "配对码应为 6 位：{code}");
            assert!(
                code.chars().all(|c| c.is_ascii_digit()),
                "配对码必须全为数字：{code}"
            );
        }
    }

    /// set_private 应把文件权限收紧到 0600（仅属主可读写），与 master.key 口径一致。
    #[cfg(unix)]
    #[test]
    fn set_private_tightens_to_0600() {
        use std::fs::File;
        use std::os::unix::fs::PermissionsExt;
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("opensay-perm-{pid}"));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("secret.txt");
        File::create(&file).expect("建临时文件");
        set_private(&file);
        let mode = std::fs::metadata(&file)
            .expect("读元数据")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "敏感文件应收紧到 0600");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_config_is_valid() {
        sample().validate().unwrap();
    }

    #[test]
    fn roundtrip_keeps_fields() {
        let cfg = sample();
        let json = cfg.to_pretty_json().unwrap();
        let back = Config::from_json(&json).unwrap();
        assert_eq!(back.model.model_id, cfg.model.model_id);
        assert_eq!(back.correction.thresholds, cfg.correction.thresholds);
    }

    #[test]
    fn legacy_config_defaults_language_fields() {
        let mut value: serde_json::Value =
            serde_json::from_str(&sample().to_pretty_json().unwrap()).unwrap();
        value["app"].as_object_mut().unwrap().remove("ui_language");
        value["app"].as_object_mut().unwrap().remove("voice_locale");
        let cfg = Config::from_json(&value.to_string()).unwrap();
        assert_eq!(cfg.app.ui_language, UiLanguage::ZhCn);
        assert_eq!(cfg.app.voice_locale, None);
    }

    #[test]
    fn default_config_keeps_legacy_json_shape() {
        let json = sample().to_pretty_json().unwrap();
        assert!(
            !json.contains("ui_language"),
            "default must stay out of serialized config"
        );
        assert!(
            !json.contains("voice_locale"),
            "unset override must stay out"
        );
    }

    #[test]
    fn language_fields_roundtrip() {
        let mut cfg = sample();
        cfg.app.language = Language::Ja;
        cfg.app.ui_language = UiLanguage::JaJp;
        cfg.app.voice_locale = Some("ja-JP".into());
        let back = Config::from_json(&cfg.to_pretty_json().unwrap()).unwrap();
        assert_eq!(back.app.language, Language::Ja);
        assert_eq!(back.app.ui_language, UiLanguage::JaJp);
        assert_eq!(back.app.voice_locale.as_deref(), Some("ja-JP"));
    }

    #[test]
    fn target_language_derives_voice_locale() {
        assert_eq!(Language::En.voice_locale(), "en-US");
        assert_eq!(Language::EnUs.voice_locale(), "en-US");
        assert_eq!(Language::EnGb.voice_locale(), "en-GB");
        assert_eq!(Language::Ja.voice_locale(), "ja-JP");
        assert_eq!(Language::De.voice_locale(), "de-DE");
        assert_eq!(Language::Es.voice_locale(), "es-ES");
    }

    #[test]
    fn accent_variants_collapse_to_base_language() {
        assert_eq!(Language::EnUs.base(), Language::En);
        assert_eq!(Language::EnGb.base(), Language::En);
        assert_eq!(Language::Ja.base(), Language::Ja);
    }

    #[test]
    fn labels_follow_the_language() {
        assert_eq!(Language::EnGb.label_zh(), "英语");
        assert_eq!(Language::Ja.label_zh(), "日语");
        assert_eq!(Language::De.label_zh(), "德语");
        assert_eq!(Language::Es.label_zh(), "西班牙语");
        assert_eq!(UiLanguage::ZhCn.label_zh(), "中文");
        assert_eq!(UiLanguage::EnUs.label_zh(), "英文");
        assert_eq!(Language::Ja.label_en(), "Japanese");
        assert_eq!(Language::EnUs.label_en(), "English");
        assert_eq!(UiLanguage::ZhCn.label_en(), "Chinese");
    }

    #[test]
    fn switching_language_swaps_only_the_preset_rubric() {
        let mut cfg = sample();
        cfg.app.voice_locale = Some("en-GB".to_string());
        cfg.set_target_language(Language::Ja);
        assert_eq!(cfg.app.language, Language::Ja);
        assert!(
            cfg.app.voice_locale.is_none(),
            "换语言后旧的 locale 覆盖必须清掉"
        );
        assert_eq!(cfg.correction.rubric, Rubric::for_language(Language::Ja));

        // 用户自己写的维度不许被预设顶掉。
        cfg.correction.rubric = Rubric {
            dimensions: vec![RubricDimension {
                name: "自建维度".to_string(),
                weight: 1.0,
            }],
        };
        cfg.set_target_language(Language::De);
        assert_eq!(cfg.correction.rubric.dimensions[0].name, "自建维度");
    }

    #[test]
    fn loading_a_config_realigns_the_preset_rubric() {
        // 手改配置把 language 换成日语、rubric 还是英语预设：加载时对齐到日语。
        let mut cfg = sample();
        cfg.app.language = Language::Ja;
        let raw = cfg.to_pretty_json().unwrap();
        let back = Config::from_json(&raw).unwrap();
        assert_eq!(back.correction.rubric, Rubric::for_language(Language::Ja));
    }

    #[test]
    fn tts_voice_follows_the_target_language() {
        let mut tts = sample().tts;
        assert_eq!(
            tts.voice_for(Language::En),
            None,
            "没配音色时不该凭空造一个"
        );

        tts.voice = Some("alloy".into());
        assert_eq!(
            tts.voice_for(Language::Ja),
            Some("alloy"),
            "缺语言音色回落到通用音色"
        );

        tts.voices.insert("ja".into(), "japanese-voice".into());
        assert_eq!(tts.voice_for(Language::Ja), Some("japanese-voice"));
        assert_eq!(
            tts.voice_for(Language::En),
            Some("alloy"),
            "空语言音色不串台"
        );

        tts.voices.insert("en-GB".into(), "british-voice".into());
        assert_eq!(
            tts.voice_for(Language::EnGb),
            Some("british-voice"),
            "完整代码优先"
        );
        assert_eq!(
            tts.voice_for(Language::En),
            Some("alloy"),
            "基础语言不串到口音变体"
        );
    }

    #[test]
    fn rejects_bad_temperature() {
        let mut cfg = sample();
        cfg.model.temperature = 3.0;
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, ConfigError::Invalid { field, .. } if field == "model.temperature"));
    }

    #[test]
    fn rejects_weights_not_summing_to_one() {
        let mut cfg = sample();
        cfg.correction.rubric.dimensions[0].weight = 0.9;
        let err = cfg.validate().unwrap_err();
        assert!(
            matches!(err, ConfigError::Invalid { field, .. } if field == "correction.rubric.dimensions")
        );
    }

    #[test]
    fn rejects_inverted_thresholds() {
        let mut cfg = sample();
        cfg.correction.thresholds.confirm_score = 95;
        cfg.correction.thresholds.auto_pass_score = 90;
        let err = cfg.validate().unwrap_err();
        assert!(
            matches!(err, ConfigError::Invalid { field, .. } if field == "correction.thresholds")
        );
    }

    #[test]
    fn rejects_future_major_version() {
        let mut cfg = sample();
        cfg.version = "2.0.0".to_string();
        assert!(matches!(
            cfg.validate().unwrap_err(),
            ConfigError::VersionMismatch { .. }
        ));
    }

    #[test]
    fn provider_config_keeps_non_model_settings() {
        let mut base = sample();
        base.correction.thresholds.confirm_score = 77;
        base.persistence.db_path = "/tmp/custom.db".to_string();

        let cfg = build_provider_config(
            &base,
            ProviderConfigRequest {
                provider: ProviderId::Deepseek,
                model_id: "deepseek-chat",
                api_key: Some("sk-new"),
                base_url: None,
                temperature: 0.3,
                chat: None,
            },
            "master-key",
        )
        .unwrap();

        assert_eq!(
            cfg.correction.thresholds.confirm_score, 77,
            "阈值不应被重置"
        );
        assert_eq!(cfg.persistence.db_path, "/tmp/custom.db");
        assert_eq!(cfg.model.model_id, "deepseek-chat");
    }

    #[test]
    fn provider_config_blank_key_keeps_existing_ciphertext() {
        let mut base = sample();
        base.model.provider = Some(ProviderId::Deepseek);
        base.model.base_url = Some("https://api.deepseek.com/v1".to_string());
        base.model.api_key = Some(Secret::from_plaintext("sk-old", "master-key"));

        let cfg = build_provider_config(
            &base,
            ProviderConfigRequest {
                provider: ProviderId::Deepseek,
                model_id: "deepseek-chat",
                api_key: Some("   "),
                base_url: None,
                temperature: 0.3,
                chat: None,
            },
            "master-key",
        )
        .unwrap();

        assert_eq!(
            cfg.model.api_key, base.model.api_key,
            "同一供应商下留空表示不修改，应沿用原密文"
        );
    }

    #[test]
    fn switching_provider_drops_old_key_and_stale_url() {
        let mut base = sample();
        base.model.provider = Some(ProviderId::Deepseek);
        base.model.base_url = Some("https://api.deepseek.com/v1".to_string());
        base.model.api_key = Some(Secret::from_plaintext("sk-old", "master-key"));

        // 切到 Ollama，同时把上一家的端点原样带回：两者都不应被沿用。
        let cfg = build_provider_config(
            &base,
            ProviderConfigRequest {
                provider: ProviderId::Ollama,
                model_id: "qwen2.5:7b",
                api_key: None,
                base_url: Some("https://api.deepseek.com/v1".to_string()),
                temperature: 0.3,
                chat: None,
            },
            "master-key",
        )
        .unwrap();

        assert!(cfg.model.api_key.is_none(), "切换供应商必须清空旧密钥");
        assert_eq!(
            cfg.model.base_url.as_deref(),
            Some("http://127.0.0.1:11434/v1"),
            "切换供应商应使用新预设端点，而不是旧端点"
        );
    }

    #[test]
    fn secret_roundtrip_and_redaction() {
        let s = Secret::from_plaintext("sk-live-123", "master-key");
        assert_ne!(s.ciphertext(), "sk-live-123");
        assert_eq!(s.expose("master-key").unwrap(), "sk-live-123");
        assert!(format!("{s:?}").contains("redacted"));
        assert!(s.expose("wrong-key").is_err());
    }

    #[test]
    fn client_snapshot_strips_api_key() {
        let mut cfg = sample();
        cfg.model.api_key = Some(Secret::from_plaintext("sk-x", "k"));
        let snapshot = cfg.to_client_snapshot().unwrap();
        assert!(!snapshot.contains("sk-x"));
        assert!(!snapshot.contains("\"api_key\""));
    }

    #[test]
    fn rejects_unknown_fields() {
        let json = r#"{"version":"1.0.0","app":{"name":"x","persona":"encouraging","language":"en"},"model":{"source":"local","base_url":"http://a","model_id":"m"},"tts":{"engine":"browser","enabled":true},"correction":{"rubric":{"dimensions":[{"name":"语法","weight":1.0}]},"thresholds":{"confirm_score":85,"auto_pass_score":90,"max_attempts":3}},"persistence":{"db_path":"~/x.db"},"unexpected":1}"#;
        assert!(Config::from_json(json).is_err());
    }

    #[test]
    fn chat_endpoint_inherits_and_overrides() {
        let mut cfg = sample();
        cfg.model.chat = Some(ChatOverride {
            model_id: Some("deepseek-chat".into()),
            temperature: Some(0.7),
            ..Default::default()
        });
        let chat = cfg.model.chat_endpoint();
        assert_eq!(chat.model_id, "deepseek-chat");
        assert_eq!(chat.temperature, 0.7);
        // 未覆盖的字段继承顶层
        assert_eq!(chat.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(chat.timeout_secs, cfg.model.timeout_secs);
        // 打分端点不受影响
        assert_eq!(cfg.model.scoring_endpoint().model_id, cfg.model.model_id);
    }

    #[test]
    fn rejects_bad_chat_override() {
        let mut cfg = sample();
        cfg.model.chat = Some(ChatOverride {
            base_url: Some("ftp://x".into()),
            ..Default::default()
        });
        let err = cfg.validate().unwrap_err();
        assert!(
            matches!(err, ConfigError::Invalid { field, .. } if field == "model.chat.base_url")
        );
    }

    #[test]
    fn provider_preset_fills_base_url() {
        let mut cfg = sample();
        cfg.model.provider = Some(ProviderId::Deepseek);
        cfg.model.api_key = Some(Secret::from_plaintext("sk-1", "master"));
        cfg.validate().unwrap();

        let ep = cfg.model.scoring_endpoint();
        assert_eq!(ep.base_url, "https://api.deepseek.com/v1");
        assert_eq!(ep.provider, Some(ProviderId::Deepseek));
        assert!(ep.streaming);
    }

    #[test]
    fn provider_requires_api_key() {
        let mut cfg = sample();
        cfg.model.provider = Some(ProviderId::Deepseek);
        // 未提供 key 应被校验拦下
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, ConfigError::Invalid { field, .. } if field == "model.api_key"));
    }

    #[test]
    fn custom_provider_needs_explicit_base_url() {
        let mut cfg = sample();
        cfg.model.provider = Some(ProviderId::Custom);
        cfg.model.base_url = None;
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, ConfigError::Invalid { field, .. } if field == "model.base_url"));
    }

    #[test]
    fn chat_can_override_provider_independently() {
        let mut cfg = sample();
        // 顶层打分用本地，对话覆盖成 DeepSeek
        cfg.model.provider = Some(ProviderId::Ollama);
        cfg.model.chat = Some(ChatOverride {
            provider: Some(ProviderId::Deepseek),
            model_id: Some("deepseek-chat".into()),
            api_key: Some(Secret::from_plaintext("sk-2", "master")),
            ..Default::default()
        });
        cfg.validate().unwrap();

        let scoring = cfg.model.scoring_endpoint();
        let chat = cfg.model.chat_endpoint();
        assert_eq!(scoring.base_url, "http://127.0.0.1:11434/v1");
        assert_eq!(chat.base_url, "https://api.deepseek.com/v1");
        assert_eq!(chat.provider, Some(ProviderId::Deepseek));
    }

    #[test]
    fn model_source_roundtrips_third_party() {
        // 锁定连字符写法，避免 serde 默认名与 schema 漂移
        let json = r#"{"source":"third-party","provider":"deepseek","model_id":"m"}"#;
        let model: ModelConfig = serde_json::from_str(json).unwrap();
        assert_eq!(model.source, ModelSource::ThirdParty);
        assert_eq!(
            serde_json::to_string(&model.source).unwrap(),
            "\"third-party\""
        );
    }

    #[test]
    fn secret_cipher_is_deterministic() {
        // 记录一个固定向量，防止流加密算法被改动后历史配置无法解密
        let s = Secret::from_plaintext("sk-demo-deepseek-123", "demo-master-key");
        assert_eq!(s.ciphertext(), "5325d18b6567836c2730004db8b9447e4c925813");
        assert_eq!(s.expose("demo-master-key").unwrap(), "sk-demo-deepseek-123");
    }

    #[test]
    fn client_snapshot_strips_nested_api_key() {
        let mut cfg = sample();
        cfg.model.chat = Some(ChatOverride {
            api_key: Some(Secret::from_plaintext("sk-chat", "k")),
            ..Default::default()
        });
        let snapshot = cfg.to_client_snapshot().unwrap();
        assert!(!snapshot.contains("sk-chat"));
    }

    #[test]
    fn default_asr_is_browser_and_enabled() {
        let cfg = sample();
        assert_eq!(cfg.asr.engine, AsrEngine::Browser);
        assert!(cfg.asr.enabled);
        assert!(cfg.asr.base_url.is_none());
        cfg.validate().unwrap();
    }

    #[test]
    fn http_asr_requires_endpoint() {
        let mut cfg = sample();
        cfg.asr.engine = AsrEngine::Http;
        cfg.asr.base_url = None;
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, ConfigError::Invalid { field, .. } if field == "asr.base_url"));
    }

    #[test]
    fn custom_asr_with_endpoint_is_valid() {
        let mut cfg = sample();
        cfg.asr.engine = AsrEngine::Custom;
        cfg.asr.base_url = Some("http://127.0.0.1:9000/v1".into());
        cfg.asr.model_id = Some("whisper-1".into());
        cfg.validate().unwrap();
        assert_eq!(cfg.asr.engine, AsrEngine::Custom);
    }

    #[test]
    fn asr_api_key_is_stripped_from_client_snapshot() {
        let mut cfg = sample();
        cfg.asr.api_key = Some(Secret::from_plaintext("sk-asr", "master"));
        let snapshot = cfg.to_client_snapshot().unwrap();
        assert!(!snapshot.contains("sk-asr"));
        assert!(!snapshot.contains("\"api_key\""));
    }

    #[test]
    fn asr_engine_roundtrips_through_json() {
        // 锁定 snake_case，避免与 schema 漂移
        let json = r#"{"engine":"http","enabled":true,"language":"en"}"#;
        let asr: AsrConfig = serde_json::from_str(json).unwrap();
        assert_eq!(asr.engine, AsrEngine::Http);
        assert_eq!(serde_json::to_string(&asr.engine).unwrap(), "\"http\"");
    }

    #[test]
    fn role_defaults_to_none_and_roundtrips() {
        // 默认没有角色 = 用默认老师，而不是把老师硬写进配置。
        assert_eq!(sample().app.role, None);

        let mut cfg = sample();
        cfg.app.role = Some(RoleId::Mum);
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"role\":\"mum\""), "角色应写进配置：{json}");
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(back.app.role, Some(RoleId::Mum));
    }

    #[test]
    fn config_without_role_key_still_loads() {
        // 老配置文件里没有 role 字段，加载不能报错。
        let cfg = sample();
        let mut value = serde_json::to_value(&cfg).unwrap();
        value["app"].as_object_mut().unwrap().remove("role");
        let back: Config = serde_json::from_value(value).unwrap();
        assert_eq!(back.app.role, None);
    }
}
