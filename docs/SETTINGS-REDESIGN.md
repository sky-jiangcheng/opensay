# OpenSay 设置界面重构方案

> **状态：已落地（2026-12-06）。** 本文是当初的方案稿，行号引用对应重构前的旧版
> `app.ts`（2575 行），现已失效；实际实现以代码为准：
>
> | 位置 | 内容 |
> | :--- | :--- |
> | `frontend/src/styles/tokens.css` | 设计令牌：颜色 / 字号 / 间距 / 圆角 / 阴影 / 动效 |
> | `frontend/src/styles/components.css` | 组件层：btn / panel / card / field / switch / segmented / stepper / badge |
> | `frontend/src/ui/settings.ts` | 设置面板：分区导航 + 卡片表单 + 脏状态保护 |
> | `frontend/src/ui/shell.ts` | 外壳与弹窗外壳（`.panel`） |
> | `src-tauri/src/commands.rs` | `save_settings` / `list_providers` / `list_models` / 对话覆盖合并 |
> | `core/src/providers.rs` | 供应商注册表下发（`provider_infos`） |
>
> 与本文的差异：
> 1. 面板不是「一页四签」，而是**左侧竖排导航 + 右侧内容**的五个分区
>    （模型连接 / 练习 / 语音 / 外观 / 同步）；
> 2. 新增 `save_settings` 单命令落盘，取代 `configure_provider` + `save_preferences` 两条命令；
> 3. 对话覆盖改为「只改明确给出的字段」，见 `build_chat_override`；
> 4. 模型列表用 `GET {base_url}/models` 拉取，失败时保留手填路径。

> 目标：把「一个长表单 + 一个保存键」改成「按顺序走完的四步连接流程 + 分页签 + 有脏状态保护的弹窗」。
> 结论：三个抱怨分别对应三处具体缺陷——布局没有分组、关闭与切换没有脏状态、缺少 `/models` 能力。前两条只改前端，第三条要补一条 Rust 命令。

---

## 一、现状诊断

### 1.1 「繁琐」：一屏塞了 5 组 20+ 字段

| 位置 | 事实 | 后果 |
| :--- | :--- | :--- |
| `app.ts:313-405` | 单个弹窗内平铺「外观 / 模型 / 练习与语音 / 局域网」四组，无分组导航 | 找一项要滚动，`max-height: 62vh`（`styles.css:1599`）内滚动，看不到全貌 |
| `app.ts:339-341` | 字段顺序为「模型 ID → API Key → base_url」 | 与真实操作顺序（先端点、再鉴权、最后选模型）相反 |
| `app.ts:339` | 模型只能手填，placeholder 硬编码 `deepseek-chat` | 用户得自己去翻供应商文档抄模型名 |
| `app.ts:381-397` | 局域网同步块与配置字段混在同一表单，但它是按钮即时生效 | 「保存」到底保存了什么，无法判断 |

### 1.2 「误触导致未保存内容全部重置」：两条独立的数据丢失路径

**路径 A：关闭不判断脏状态。** `closeSettings()` 只有两行——加 `hidden`、清错误（`app.ts:1684-1687`）。三条入口全部直接调用它：

```ts
// app.ts:2434-2439（现状）
byId('btn-close-settings').addEventListener('click', closeSettings);
byId('btn-cancel-settings').addEventListener('click', closeSettings);
byId('settings-mask').addEventListener('click', (e) => {
  if (e.target === byId('settings-mask')) closeSettings();   // 点遮罩 = 静默丢弃
});
```

弹窗宽 460px 居中，遮罩占满全屏，鼠标差一点就落在遮罩上——这就是最容易发生的那次误触。

**路径 B：切换供应商直接清空输入。**

```ts
// app.ts:2422-2433（现状）
byId('f-provider').addEventListener('change', (e) => {
  const spec = PROVIDERS.find((p) => p.id === id);
  url.value = spec?.baseUrl ?? '';
  key.value = '';                 // 已输入的 Key 直接没了，不可恢复
  ...
});
```

下拉一旦误选，刚粘贴的 Key 与自定义端点立即消失，且没有任何撤销。文案（`i18n.ts:102`）还把这当成特性写了出来。

### 1.3 隐藏的第三个问题：保存会静默丢掉「没碰过」的字段

```ts
// app.ts:1655 —— 每次打开都把对话温度置空
byId<HTMLInputElement>('f-chat-temp').value = '';
```

```rust
// commands.rs:155-166 —— 对话覆盖是整体替换，不是字段合并
let chat = match (chat_model_id, chat_temperature) {
    (Some(id), temp) => Some(ChatOverride { model_id: Some(id), temperature: temp, ..Default::default() }),
    (None, Some(temp)) => Some(ChatOverride { temperature: Some(temp), ..Default::default() }),
    (None, None) => None,          // ← 表单里没填 = 把已有的 chat 覆盖整体抹掉
};
```

于是「打开设置 → 只改达标线 → 保存」这个动作，会把配置文件里 `model.chat.temperature`（以及 chat 的 `base_url` / `api_key` 覆盖）一并清掉。这比误触更隐蔽：没有任何提示，下次助力模式的温度已经悄悄变了。

### 1.4 保存不是原子的

`saveSettings()` 连续发两条 IPC：`configure_provider`（`app.ts:1988`）→ `save_preferences`（`app.ts:1997`），两个命令各自 `save_config_file` 落盘一次。第一条成功、第二条失败（例如阈值校验不过）时，模型配置已经写进磁盘，界面却只显示一行错误，用户以为整次保存都失败了。

### 1.5 「不支持 URL → Key → 下拉模型 → 保存」

这条不是前端没做，是**后端没有这个能力**：`model/src/` 只有 `client.rs`（chat / score）、`tts.rs`、`asr.rs`，`request.rs` 里只有 `chat_completions_url` / `audio_speech_url` / `audio_transcriptions_url`，没有 `models_url`；`src-tauri/src/lib.rs` 的 36 个命令里也没有列模型。所以「下拉模型」必须先补一条命令。

### 1.6 即时生效与保存生效混在一起

主题与界面语言是 `change` 立即生效（`app.ts:2354-2358`），`saveSettings` 完全不处理它们；局域网是按钮立即生效。同一个弹窗里三种生效语义并存，用户无法建立「哪些要保存」的模型。

---

## 二、目标设计

### 2.1 信息架构：一页四签

弹窗加宽到 720px，左侧竖排签，右侧只放当前组，一屏放得下。

| 页签 | 内容 | 生效方式 |
| :--- | :--- | :--- |
| **模型连接** | 四步连接流程（见 2.2） | 保存后生效 |
| **练习** | 老师风格、达标线、自动放行线、每轮最多次数 | 保存后生效 |
| **语音** | 朗读开关 / 引擎、识别开关 / 引擎 / 语言 | 保存后生效 |
| **外观与高级** | 主题、界面语言、局域网同步 | 即时生效（页内明确标注） |

### 2.2 连接页：四步顺序流

```mermaid
flowchart TD
    S1["1 服务地址<br/>供应商 + base_url"] --> S2["2 鉴权<br/>API Key"]
    S2 --> S3["3 选择模型<br/>获取列表 → 下拉选中"]
    S3 -->|"/models 不可用"| S3b["手动填写模型 ID"]
    S3 --> S4["4 采样参数"]
    S3b --> S4
    S4 --> SAVE["保存（唯一落盘点）"]
```

关键点：

1. **顺序即界面顺序**，Tab 键自然从 1 走到 4，最后落到保存。
2. **第 3 步是一个动作而不是一个输入框**：`获取模型列表` → loading → `<select>` 填充 → 选中。失败或供应商不支持（Azure）时，下拉自动退化为「手动输入模型 ID…」并保持可见，输入不丢。
3. **打分模型与对话模型共用一份列表**，对话模型多一个「跟随打分模型」的空选项。
4. 每步都带一句该供应商的确定信息（来自 `providers.rs` 的 `note`：是否需要 Key、Azure 无默认端点、Ollama 模型名要与 `ollama list` 一致）。

### 2.3 防误触规则

| 触发 | 条件 | 行为 |
| :--- | :--- | :--- |
| 切换供应商 | 总是 | **不清空**：先把当前这家已输入的内容存进内存草稿（按 provider 分键），再填入目标家的草稿或默认端点；切回去原样恢复 |
| 切换供应商 | 总是 | 清空已拉取的模型列表（列表属于上一家），提示重新获取 |
| X / 取消 / Esc / 点遮罩 | 无改动 | 直接关闭 |
| X / 取消 / Esc / 点遮罩 | 有改动 | **不关闭**，底部展开确认条「有未保存的修改，关闭将丢失 / 继续编辑 / 丢弃并关闭」，焦点落在「继续编辑」 |
| 点保存 | 无改动 | 按钮禁用（灰），并显示「未保存」徽标提示当前状态 |
| 点保存 | 校验失败 | 保留全部输入，错误定位到具体字段（红框 + 聚焦），顶部只显示第一条 |
| 点保存 | 成功 | 才关闭弹窗 |

草稿只存在于当前会话内存，**不写 localStorage**，关闭时清空——避免「密钥留在磁盘上」这类新问题。

### 2.4 保存语义：一次 IPC、一次落盘、只改给了的字段

新增 `save_settings` 命令，把模型 + 练习 + 语音合并成一次校验、一次 `save_config_file`、一次 `set_thresholds`。同时把对话覆盖从「整体替换」改成「字段合并」：

| `chat_model_id` | 含义 |
| :--- | :--- |
| `None` | 不动已有对话覆盖 |
| `Some("")` | 显式清除对话覆盖（界面上把「对话模型」选回「跟随打分模型」即发送空串） |
| `Some("gpt-4o-mini")` | 设置对话模型 |

---

## 三、改动清单

| # | 文件 | 改动 | 必要性 |
| :--- | :--- | :--- | :--- |
| 1 | `model/src/request.rs` | 新增 `models_url()` | 必需 |
| 2 | `model/src/client.rs` | 新增 `list_models()` + `parse_model_ids()` + 3 个测试 | 必需 |
| 3 | `model/src/lib.rs` | 导出 `parse_model_ids` | 必需 |
| 4 | `src-tauri/src/commands.rs` | 新增 `list_models`、`save_settings`、`merge_chat` | 必需 |
| 5 | `src-tauri/src/lib.rs` | 注册两条新命令 | 必需 |
| 6 | `frontend/src/bridge.ts` | 新增 `listModels`、`saveSettings` | 必需 |
| 7 | `frontend/src/app.ts` | 模板重写 + 草稿/脏状态/拉模型/字段错误 | 必需 |
| 8 | `frontend/src/i18n.ts` | 新增约 30 个键（中英） | 必需 |
| 9 | `frontend/src/styles.css` | 分页签、步骤卡、确认条、错误态样式 | 必需 |
| 10 | `docs/CONFIGURATION.md` | 补「在桌面端选模型」一节 | 建议 |

---

### 3.1 `model/src/request.rs`

在 `audio_transcriptions_url` 后面追加：

```rust
/// 把 base_url 规整成 `models` 地址。
///
/// 兼容 `.../v1`、`.../v1/`、`.../v1/models` 三种写法。
pub fn models_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/models") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/models")
    }
}
```

测试（加到文件末尾的 `mod tests` 里）：

```rust
    #[test]
    fn models_url_appends_path() {
        assert_eq!(
            models_url("https://api.deepseek.com/v1"),
            "https://api.deepseek.com/v1/models"
        );
    }

    #[test]
    fn models_url_is_idempotent() {
        let full = "https://api.deepseek.com/v1/models";
        assert_eq!(models_url(full), full);
    }
```

### 3.2 `model/src/client.rs`

顶部 `use` 增加 `models_url`：

```rust
use crate::request::{chat_completions_url, models_url, ChatMessage, ChatRequest, ResponseFormat};
```

`impl OpenAiClient` 内新增方法（放在 `chat_stream` 之后）：

```rust
    /// 列出端点支持的模型。设置页用它把「手填模型 ID」换成下拉选择。
    ///
    /// 只读 `GET {base}/models`，**不重试**：401/403 是密钥问题，重试没有意义，
    /// 而设置页需要快速给出可操作的失败原因。
    pub async fn list_models(
        &self,
        endpoint: &ModelEndpoint,
        api_key: Option<&str>,
    ) -> Result<Vec<String>, ModelError> {
        let mut builder = self
            .http
            .get(models_url(&endpoint.base_url))
            .timeout(Duration::from_secs(endpoint.timeout_secs.min(20)));

        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            builder = builder.header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"));
        }

        let resp = builder.send().await.map_err(map_reqwest)?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(ModelError::Http { status: status.as_u16(), body });
        }

        let body = resp
            .text()
            .await
            .map_err(|e| ModelError::Network(e.to_string()))?;
        parse_model_ids(&body)
    }
```

文件级函数（放在 `extract_content` 之后）：

```rust
/// 从 `/models` 响应里取出模型 ID。
///
/// 兼容 `{"data":[{"id":"..."}]}` 与裸数组两种写法；排序并去重——
/// 各家返回顺序不稳定，排过序的下拉更好找。
pub fn parse_model_ids(body: &str) -> Result<Vec<String>, ModelError> {
    let value: Value =
        serde_json::from_str(body).map_err(|e| ModelError::Parse(e.to_string()))?;
    let list = value
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .ok_or_else(|| ModelError::Parse("响应里没有 data 数组".to_string()))?;

    let mut ids: Vec<String> = list
        .iter()
        .filter_map(|item| {
            item.get("id")
                .and_then(Value::as_str)
                .or_else(|| item.as_str())
        })
        .map(str::to_string)
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}
```

测试（`mod tests` 内）：

```rust
    #[test]
    fn parses_model_ids_sorted_and_deduped() {
        let body = r#"{"data":[{"id":"gpt-4o-mini"},{"id":"deepseek-chat"},{"id":"gpt-4o-mini"}]}"#;
        assert_eq!(
            parse_model_ids(body).unwrap(),
            vec!["deepseek-chat", "gpt-4o-mini"]
        );
    }

    #[test]
    fn parses_bare_array() {
        let body = r#"[{"id":"llama3"},{"id":"qwen2.5:7b"}]"#;
        assert_eq!(parse_model_ids(body).unwrap(), vec!["llama3", "qwen2.5:7b"]);
    }

    #[test]
    fn missing_data_is_parse_error() {
        assert!(matches!(parse_model_ids("{}"), Err(ModelError::Parse(_))));
    }
```

### 3.3 `model/src/lib.rs`

```rust
pub use client::{extract_content, parse_model_ids, OpenAiClient};
```

### 3.4 `src-tauri/src/commands.rs`

顶部 `use` 补三项（`OpenAiClient` 若已为 TTS/ASR 导入则跳过）：

```rust
use opensay_core::{ConfigError, ProviderOverride};
use opensay_model::OpenAiClient;
```

新增两条命令（建议放在 `configure_provider` 之后）：

```rust
/// 列出端点可用模型：设置页「地址 → 密钥 → 下拉选模型」的第三步。
///
/// `api_key` 留空时回退到**同一供应商**已保存的密钥，
/// 这样只换模型的用户不必重新粘贴 Key。
#[tauri::command]
pub async fn list_models(
    state: State<'_, AppState>,
    provider: ProviderId,
    base_url: String,
    api_key: Option<String>,
) -> Result<Vec<String>, ErrorPayload> {
    let spec = opensay_core::lookup(provider).ok_or_else(|| {
        CoachError::from(ConfigError::Invalid {
            field: "provider".into(),
            reason: "未知供应商".into(),
        })
    })?;

    let saved = {
        let slot = state.config.lock().map_err(lock_err)?;
        if slot.model.provider == Some(provider) {
            slot.model.api_key.clone()
        } else {
            None
        }
    };

    let endpoint = spec.resolve(&ProviderOverride {
        base_url: Some(base_url),
        ..Default::default()
    });

    let key = match api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        Some(plain) => Some(plain),
        None => match saved {
            Some(secret) => Some(secret.expose(&ensure_master_key()).map_err(CoachError::from)?),
            None => None,
        },
    };

    let client = OpenAiClient::new().map_err(CoachError::from)?;
    let models = client
        .list_models(&endpoint, key.as_deref())
        .await
        .map_err(CoachError::from)?;
    Ok(models)
}

/// 设置页的一次保存：模型 + 练习策略 + 语音，一次校验、一次落盘。
///
/// 与 `configure_provider` + `save_preferences` 两次调用的区别：
/// 1. 只落盘一次，避免第一步成功、第二步失败留下半新半旧的配置；
/// 2. 对话覆盖改为「只改显式给出的字段」——`chat_model_id` 为 `Some("")`
///    才清除，`None` 表示不动，因此保存练习设置不会顺手抹掉对话模型的温度。
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn save_settings(
    state: State<'_, AppState>,
    provider: ProviderId,
    model_id: String,
    api_key: Option<String>,
    base_url: Option<String>,
    temperature: Option<f32>,
    chat_model_id: Option<String>,
    chat_temperature: Option<f32>,
    persona: Persona,
    confirm_score: u8,
    auto_pass_score: u8,
    max_attempts: u32,
    tts_enabled: bool,
    tts_engine: TtsEngine,
    asr_enabled: bool,
    asr_engine: AsrEngine,
    asr_language: Option<String>,
) -> Result<Config, ErrorPayload> {
    let master = ensure_master_key();
    let base = {
        let slot = state.config.lock().map_err(lock_err)?;
        slot.clone()
    };

    // 1) 模型：沿用 build_provider_config 的既有语义（同供应商留空保留密钥、切换供应商丢弃旧密钥）
    let mut config = build_provider_config(
        &base,
        provider,
        &model_id,
        api_key.as_deref(),
        base_url,
        temperature.unwrap_or(base.model.temperature),
        None,
        &master,
    )
    .map_err(CoachError::from)?;
    config.model.chat = merge_chat(base.model.chat.clone(), chat_model_id, chat_temperature);

    // 2) 练习与语音
    config.app.persona = persona;
    config.correction.persona = Some(persona);
    config.correction.thresholds = Thresholds {
        confirm_score,
        auto_pass_score,
        max_attempts,
    };
    config.tts.enabled = tts_enabled;
    config.tts.engine = tts_engine;
    config.asr.enabled = asr_enabled;
    config.asr.engine = asr_engine;
    config.asr.language = asr_language
        .map(|lang| lang.trim().to_string())
        .filter(|lang| !lang.is_empty());

    // 3) 校验 + 唯一一次落盘
    config.validate()?;
    opensay_core::save_config_file(&config).map_err(CoachError::from)?;

    let thresholds = config.correction.thresholds;
    {
        let mut slot = state.config.lock().map_err(lock_err)?;
        *slot = config.clone();
    }
    state.service.set_thresholds(thresholds).await?;
    Ok(config)
}

/// 对话覆盖的合并规则：没给就不动，给空串才清除。
fn merge_chat(
    base: Option<ChatOverride>,
    model_id: Option<String>,
    temperature: Option<f32>,
) -> Option<ChatOverride> {
    if model_id.as_deref() == Some("") {
        return None;
    }
    if model_id.is_none() && temperature.is_none() {
        return base;
    }
    let mut chat = base.unwrap_or_default();
    if let Some(id) = model_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
    {
        chat.model_id = Some(id);
    }
    if temperature.is_some() {
        chat.temperature = temperature;
    }
    Some(chat)
}
```

> `ConfigError::Invalid` 是公开变体，`invalid()` 构造函数是私有的，所以上面直接构变体。

### 3.5 `src-tauri/src/lib.rs`

在 `invoke_handler` 列表里，`commands::configure_provider` 之后插入：

```rust
            commands::list_models,
            commands::save_settings,
```

### 3.6 `frontend/src/bridge.ts`

`api` 对象里，`configure` / `savePreferences` 之后追加：

```ts
  /** 列出端点模型，供设置页下拉选择；apiKey 为空时后端回退到已保存的密钥。 */
  listModels: (args: { provider: ProviderId; baseUrl: string; apiKey?: string | null }) =>
    call<string[]>('list_models', args),

  /** 设置页的一次保存：模型 + 练习 + 语音，单次落盘。 */
  saveSettings: (args: {
    provider: ProviderId;
    modelId: string;
    apiKey?: string | null;
    baseUrl?: string | null;
    temperature?: number | null;
    chatModelId?: string | null;
    chatTemperature?: number | null;
    persona: Persona;
    confirmScore: number;
    autoPassScore: number;
    maxAttempts: number;
    ttsEnabled: boolean;
    ttsEngine: TtsEngine;
    asrEnabled: boolean;
    asrEngine: AsrEngine;
    asrLanguage?: string | null;
  }) => call<Config>('save_settings', args),
```

### 3.7 `frontend/src/app.ts`

#### (a) `PROVIDERS` 补三个字段（`app.ts:38-55` 整体替换）

```ts
const PROVIDERS: Array<{
  id: ProviderId;
  baseUrl?: string;
  needsKey: boolean;
  /** 是否支持 `GET /models`；azure 走 deployment 路径，不提供列表。 */
  listModels: boolean;
  /** 供应商说明的 i18n key，内容与 core/src/providers.rs 的 note 一致。 */
  noteKey: string;
}> = [
  {
    id: 'ollama',
    baseUrl: 'http://127.0.0.1:11434/v1',
    needsKey: false,
    listModels: true,
    noteKey: 'providerNote.ollama',
  },
  {
    id: 'deepseek',
    baseUrl: 'https://api.deepseek.com/v1',
    needsKey: true,
    listModels: true,
    noteKey: 'providerNote.deepseek',
  },
  {
    id: 'openai',
    baseUrl: 'https://api.openai.com/v1',
    needsKey: true,
    listModels: true,
    noteKey: 'providerNote.openai',
  },
  { id: 'azure', needsKey: true, listModels: false, noteKey: 'providerNote.azure' },
  {
    id: 'moonshot',
    baseUrl: 'https://api.moonshot.cn/v1',
    needsKey: true,
    listModels: true,
    noteKey: 'providerNote.moonshot',
  },
  {
    id: 'zhipu',
    baseUrl: 'https://open.bigmodel.cn/api/paas/v4',
    needsKey: true,
    listModels: true,
    noteKey: 'providerNote.zhipu',
  },
  {
    id: 'dashscope',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    needsKey: true,
    listModels: true,
    noteKey: 'providerNote.dashscope',
  },
  { id: 'custom', needsKey: false, listModels: true, noteKey: 'providerNote.custom' },
];
```

#### (b) 设置弹窗模板（整体替换 `app.ts:313-405`）

```html
    <div class="modal-mask hidden" id="settings-mask">
      <div class="modal modal-settings" role="dialog" aria-modal="true" aria-labelledby="settings-title">
        <div class="modal-head">
          <h2 id="settings-title" data-i18n="settings.title">设置</h2>
          <span class="dirty-badge hidden" id="settings-dirty" data-i18n="settings.unsaved">未保存</span>
          <button class="icon-btn" id="btn-close-settings" data-i18n-aria-label="settings.close">${icon('close')}</button>
        </div>

        <div class="settings-shell">
          <nav class="settings-nav" role="tablist" aria-orientation="vertical">
            <button class="settings-tab active" type="button" role="tab" data-tab="connect" aria-selected="true" data-i18n="settings.tabConnect">模型连接</button>
            <button class="settings-tab" type="button" role="tab" data-tab="practice" aria-selected="false" data-i18n="settings.tabPractice">练习</button>
            <button class="settings-tab" type="button" role="tab" data-tab="voice" aria-selected="false" data-i18n="settings.tabVoice">语音</button>
            <button class="settings-tab" type="button" role="tab" data-tab="advanced" aria-selected="false" data-i18n="settings.tabAdvanced">外观与高级</button>
          </nav>

          <div class="settings-panes">
            <div class="form-error hidden" id="f-error" role="alert"></div>

            <section class="settings-pane active" data-pane="connect" role="tabpanel">
              <div class="step">
                <div class="step-head"><span class="step-no">1</span><span data-i18n="settings.stepEndpoint">服务地址</span></div>
                <label><span data-i18n="settings.provider">供应商</span><select id="f-provider"></select></label>
                <div class="form-note" id="provider-note"></div>
                <label><span data-i18n="settings.baseUrl">base_url</span>
                  <span class="field-row">
                    <input id="f-url" placeholder="https://…/v1" spellcheck="false" />
                    <button class="ghost-btn mini" type="button" id="btn-default-url" data-i18n="settings.useDefault">用默认</button>
                  </span>
                </label>
              </div>

              <div class="step">
                <div class="step-head"><span class="step-no">2</span><span data-i18n="settings.stepKey">鉴权</span></div>
                <label><span data-i18n="settings.apiKey">API Key</span>
                  <span class="field-row">
                    <input id="f-key" type="password" placeholder="sk-…" autocomplete="off" spellcheck="false" />
                    <button class="ghost-btn mini" type="button" id="btn-toggle-key" data-i18n="settings.showKey">显示</button>
                  </span>
                </label>
                <div class="form-note" id="key-note"></div>
              </div>

              <div class="step">
                <div class="step-head"><span class="step-no">3</span><span data-i18n="settings.stepModel">选择模型</span></div>
                <div class="field-row">
                  <button class="ghost-btn" type="button" id="btn-fetch-models" data-i18n="settings.fetchModels">获取模型列表</button>
                  <span class="form-note" id="models-hint" aria-live="polite"></span>
                </div>
                <label><span data-i18n="settings.scoreModel">打分模型</span>
                  <select id="f-model-select"></select>
                </label>
                <label id="f-model-row"><span data-i18n="settings.modelId">模型 ID</span><input id="f-model" placeholder="deepseek-chat" spellcheck="false" /></label>
                <label><span data-i18n="settings.chatModel">对话模型（留空沿用打分模型）</span>
                  <select id="f-chat-model-select"></select>
                </label>
                <label id="f-chat-model-row" class="hidden"><span data-i18n="settings.chatModelId">对话模型 ID</span><input id="f-chat-model" placeholder="gpt-4o-mini" spellcheck="false" /></label>
              </div>

              <div class="step">
                <div class="step-head"><span class="step-no">4</span><span data-i18n="settings.stepTuning">采样参数</span></div>
                <label><span data-i18n="settings.temperature">打分温度</span><input id="f-temp" type="number" step="0.1" min="0" max="2" placeholder="0.3" /></label>
                <label><span data-i18n="settings.chatTemp">对话温度</span><input id="f-chat-temp" type="number" step="0.1" min="0" max="2" placeholder="0.7" /></label>
                <div class="form-note" data-i18n="settings.keyNote">API Key 加密保存到本地配置，不明文落盘；配置与 CLI 共用同一份文件。</div>
              </div>
            </section>

            <section class="settings-pane" data-pane="practice" role="tabpanel">
              <label><span data-i18n="settings.persona">老师风格</span>
                <select id="f-persona">
                  <option value="encouraging" data-i18n="persona.encouraging">鼓励型</option>
                  <option value="strict" data-i18n="persona.strict">严谨型</option>
                </select>
              </label>
              <label><span data-i18n="settings.confirmLine">达标线（0-100）</span><input id="f-confirm" type="number" min="0" max="100" step="1" /></label>
              <label><span data-i18n="settings.autoLine">自动放行线（0-100）</span><input id="f-auto" type="number" min="0" max="100" step="1" /></label>
              <label><span data-i18n="settings.maxAttempts">每轮最多提交次数</span><input id="f-max" type="number" min="1" max="10" step="1" /></label>
              <div class="form-note" data-i18n="settings.thresholdNote">达标线不能高于自动放行线；这些值会写入共享配置，CLI 立即生效。</div>
            </section>

            <section class="settings-pane" data-pane="voice" role="tabpanel">
              <label class="check-row"><input id="f-tts-enabled" type="checkbox" /> <span data-i18n="settings.ttsEnabled">启用语音朗读（关闭后隐藏朗读入口）</span></label>
              <label><span data-i18n="settings.ttsEngine">朗读引擎</span>
                <select id="f-tts-engine">
                  <option value="browser" data-i18n="settings.ttsBrowser">浏览器 / 系统语音</option>
                  <option value="openai">OpenAI TTS</option>
                  <option value="azure">Azure TTS</option>
                </select>
              </label>
              <label class="check-row"><input id="f-asr-enabled" type="checkbox" /> <span data-i18n="settings.asrEnabled">启用语音输入</span></label>
              <label><span data-i18n="settings.asrEngine">识别引擎</span>
                <select id="f-asr-engine">
                  <option value="browser" data-i18n="settings.asrBrowser">浏览器识别</option>
                  <option value="http" data-i18n="settings.asrHttp">HTTP 端点</option>
                  <option value="custom" data-i18n="settings.asrCustom">自定义</option>
                </select>
              </label>
              <label><span data-i18n="settings.asrLanguage">识别语言</span>
                <select id="f-asr-lang">
                  <option value="" data-i18n="settings.asrFollow">跟随应用</option>
                  <option value="en-US">en-US</option>
                  <option value="en-GB">en-GB</option>
                  <option value="en">en</option>
                </select>
              </label>
              <div class="form-note" data-i18n="settings.voiceNote">语音服务地址仍在配置文件中维护。</div>
            </section>

            <section class="settings-pane" data-pane="advanced" role="tabpanel">
              <div class="form-note" data-i18n="settings.instantNote">本页设置即时生效，不需要保存。</div>
              <label><span data-i18n="settings.theme">主题</span>
                <select id="f-theme">
                  <option value="system" data-i18n="theme.system">跟随系统</option>
                  <option value="light" data-i18n="theme.light">浅色</option>
                  <option value="dark" data-i18n="theme.dark">深色</option>
                </select>
              </label>
              <label><span data-i18n="settings.language">界面语言</span>
                <select id="f-ui-lang">
                  <option value="zh">中文</option>
                  <option value="en">English</option>
                </select>
              </label>
              <div class="modal-divider" data-i18n="settings.lanTitle">局域网同步（只读，默认关闭）</div>
              <div class="lan-box" id="lan-box">
                <div class="lan-head">
                  <span id="lan-status" data-i18n="lan.off">未开启</span>
                  <span class="lan-state" id="lan-state">OFF</span>
                </div>
                <div class="lan-detail hidden" id="lan-detail">
                  <div class="lan-row"><span class="lan-label" data-i18n="lan.address">地址</span><code id="lan-url"></code></div>
                  <div class="lan-row"><span class="lan-label" data-i18n="lan.code">配对码</span><code id="lan-code"></code></div>
                </div>
                <div class="lan-actions">
                  <button class="ghost-btn" id="btn-lan-start" type="button" data-i18n="lan.start">开启</button>
                  <button class="ghost-btn" id="btn-lan-stop" type="button" disabled data-i18n="lan.stop">关闭</button>
                  <button class="ghost-btn" id="btn-lan-copy" type="button" disabled data-i18n="lan.copy">复制地址</button>
                </div>
                <div class="form-note" id="lan-note" data-i18n="lan.note">iOS 端需同时填写地址与配对码；只返回剔除密钥后的配置。</div>
              </div>
            </section>
          </div>
        </div>

        <div class="modal-foot modal-foot-settings">
          <span class="form-note" data-i18n="settings.footNote">主题与界面语言即时生效；其余项保存后生效</span>
          <div class="dirty-confirm hidden" id="settings-dirty-confirm">
            <span data-i18n="settings.unsavedPrompt">有未保存的修改，关闭将丢失</span>
            <button class="ghost-btn" id="btn-keep-editing" type="button" data-i18n="settings.keepEditing">继续编辑</button>
            <button class="ghost-btn danger" id="btn-discard-settings" type="button" data-i18n="settings.discard">丢弃并关闭</button>
          </div>
          <div class="foot-actions">
            <button class="ghost-btn" id="btn-cancel-settings" type="button" data-i18n="settings.cancel">取消</button>
            <button class="primary-btn" id="btn-save-settings" type="button" data-i18n="settings.save">保存</button>
          </div>
        </div>
      </div>
    </div>
```

#### (c) 设置逻辑（整体替换 `app.ts:1640-1687`）

```ts
// --- settings --------------------------------------------------------------

type SettingsTab = 'connect' | 'practice' | 'voice' | 'advanced';

/** 下拉里代表「手动输入」的哨兵值。 */
const MODEL_CUSTOM = '__custom__';

interface SettingsDraft {
  provider: ProviderId;
  baseUrl: string;
  apiKey: string;
  modelId: string;
  chatModelId: string;
  temperature: string;
  chatTemperature: string;
  persona: Persona;
  confirm: string;
  auto: string;
  max: string;
  ttsEnabled: boolean;
  ttsEngine: TtsEngine;
  asrEnabled: boolean;
  asrEngine: AsrEngine;
  asrLang: string;
}

/** 当前已拉取的模型列表（属于当前供应商）。 */
let settingsModels: string[] = [];
/** 打开弹窗时的快照，用来判断是否有未保存修改。 */
let settingsBaseline = '';
/** 当前下拉选中的供应商，用来在切换时保存上一家的草稿。 */
let settingsProvider: ProviderId = 'custom';
/** 每家供应商的输入草稿：误触切走再切回，输入原样恢复。只在内存里。 */
const providerDrafts = new Map<
  ProviderId,
  { baseUrl: string; apiKey: string; modelId: string; chatModelId: string }
>();

function specOf(id: ProviderId): (typeof PROVIDERS)[number] {
  return PROVIDERS.find((p) => p.id === id) ?? PROVIDERS[PROVIDERS.length - 1];
}

function readSettings(): SettingsDraft {
  const modelSelect = byId<HTMLSelectElement>('f-model-select');
  const chatSelect = byId<HTMLSelectElement>('f-chat-model-select');
  return {
    provider: byId<HTMLSelectElement>('f-provider').value as ProviderId,
    baseUrl: byId<HTMLInputElement>('f-url').value.trim(),
    apiKey: byId<HTMLInputElement>('f-key').value.trim(),
    modelId:
      modelSelect.value === MODEL_CUSTOM
        ? byId<HTMLInputElement>('f-model').value.trim()
        : modelSelect.value,
    chatModelId:
      chatSelect.value === MODEL_CUSTOM
        ? byId<HTMLInputElement>('f-chat-model').value.trim()
        : chatSelect.value,
    temperature: byId<HTMLInputElement>('f-temp').value.trim(),
    chatTemperature: byId<HTMLInputElement>('f-chat-temp').value.trim(),
    persona: byId<HTMLSelectElement>('f-persona').value as Persona,
    confirm: byId<HTMLInputElement>('f-confirm').value.trim(),
    auto: byId<HTMLInputElement>('f-auto').value.trim(),
    max: byId<HTMLInputElement>('f-max').value.trim(),
    ttsEnabled: byId<HTMLInputElement>('f-tts-enabled').checked,
    ttsEngine: byId<HTMLSelectElement>('f-tts-engine').value as TtsEngine,
    asrEnabled: byId<HTMLInputElement>('f-asr-enabled').checked,
    asrEngine: byId<HTMLSelectElement>('f-asr-engine').value as AsrEngine,
    asrLang: byId<HTMLSelectElement>('f-asr-lang').value,
  };
}

function isDirty(): boolean {
  return JSON.stringify(readSettings()) !== settingsBaseline;
}

/** 刷新「未保存」徽标与保存按钮可用性。 */
function refreshDirty(): void {
  const dirty = isDirty();
  byId('settings-dirty').classList.toggle('hidden', !dirty);
  byId<HTMLButtonElement>('btn-save-settings').disabled = !dirty;
  if (!dirty) byId('settings-dirty-confirm').classList.add('hidden');
}

function setFormError(text: string): void {
  const node = byId('f-error');
  node.textContent = text;
  node.classList.toggle('hidden', !text);
}

/** 把后端 `字段: 原因` 形式的错误定位到具体输入框。 */
const FIELD_IDS: Array<[string, string]> = [
  ['model.chat.model_id', 'f-chat-model'],
  ['model.chat.temperature', 'f-chat-temp'],
  ['model.base_url', 'f-url'],
  ['model.model_id', 'f-model'],
  ['model.api_key', 'f-key'],
  ['model.temperature', 'f-temp'],
  ['correction.thresholds.confirm_score', 'f-confirm'],
  ['correction.thresholds.auto_pass_score', 'f-auto'],
  ['correction.thresholds.max_attempts', 'f-max'],
  ['correction.thresholds', 'f-confirm'],
];

function showFieldErrors(errors: string[]): void {
  document.querySelectorAll('.field-invalid').forEach((n) => n.classList.remove('field-invalid'));
  const first = errors[0] ?? '';
  setFormError(first);
  if (!first) return;
  const field = first.split(':')[0]?.trim() ?? '';
  const hit = FIELD_IDS.find(([prefix]) => field.startsWith(prefix));
  if (!hit) return;
  const node = byId(hit[1]);
  node.classList.add('field-invalid');
  node.focus();
}

function showSettingsTab(tab: SettingsTab): void {
  document.querySelectorAll<HTMLElement>('.settings-tab').forEach((node) => {
    const active = node.dataset.tab === tab;
    node.classList.toggle('active', active);
    node.setAttribute('aria-selected', String(active));
  });
  document.querySelectorAll<HTMLElement>('.settings-pane').forEach((node) => {
    node.classList.toggle('active', node.dataset.pane === tab);
  });
}

/** 重填两个模型下拉。手动输入的模型保留在输入框里，不丢。 */
function renderModelOptions(models: string[], scoreCurrent: string, chatCurrent: string): void {
  const score = byId<HTMLSelectElement>('f-model-select');
  score.replaceChildren();
  for (const id of models) {
    const opt = el('option', undefined, id);
    opt.value = id;
    score.append(opt);
  }
  const scoreManual = el('option', undefined, t('settings.manualModel'));
  scoreManual.value = MODEL_CUSTOM;
  score.append(scoreManual);

  const chat = byId<HTMLSelectElement>('f-chat-model-select');
  chat.replaceChildren();
  const follow = el('option', undefined, t('settings.followScoring'));
  follow.value = '';
  chat.append(follow);
  for (const id of models) {
    const opt = el('option', undefined, id);
    opt.value = id;
    chat.append(opt);
  }
  const chatManual = el('option', undefined, t('settings.manualModel'));
  chatManual.value = MODEL_CUSTOM;
  chat.append(chatManual);

  const scoreInList = !!scoreCurrent && models.includes(scoreCurrent);
  byId<HTMLInputElement>('f-model').value = scoreInList ? '' : scoreCurrent;
  score.value = scoreInList ? scoreCurrent : MODEL_CUSTOM;
  byId('f-model-row').classList.toggle('hidden', scoreInList);

  const chatInList = !!chatCurrent && models.includes(chatCurrent);
  byId<HTMLInputElement>('f-chat-model').value = chatInList ? '' : chatCurrent;
  chat.value = chatInList ? chatCurrent : chatCurrent ? MODEL_CUSTOM : '';
  byId('f-chat-model-row').classList.toggle('hidden', chatInList || !chatCurrent);
}

function renderProviderHint(id: ProviderId): void {
  const spec = specOf(id);
  byId('provider-note').textContent = t(spec.noteKey);
  byId('key-note').textContent = spec.needsKey
    ? t('settings.keyRequired')
    : t('settings.keyOptional');
  byId<HTMLInputElement>('f-key').placeholder = spec.needsKey ? 'sk-…' : t('settings.noKey');
}

/** 切换供应商：不清空，按供应商存/取草稿。 */
function applyProvider(next: ProviderId): void {
  if (next === settingsProvider) return;
  providerDrafts.set(settingsProvider, {
    baseUrl: byId<HTMLInputElement>('f-url').value,
    apiKey: byId<HTMLInputElement>('f-key').value,
    modelId: readSettings().modelId,
    chatModelId: readSettings().chatModelId,
  });

  settingsProvider = next;
  const spec = specOf(next);
  const draft = providerDrafts.get(next);
  byId<HTMLInputElement>('f-url').value = draft?.baseUrl ?? spec.baseUrl ?? '';
  byId<HTMLInputElement>('f-key').value = draft?.apiKey ?? '';
  settingsModels = [];
  byId('models-hint').textContent = '';
  renderModelOptions([], draft?.modelId ?? '', draft?.chatModelId ?? '');
  renderProviderHint(next);
  setFormError('');
  refreshDirty();
}

function openSettings(): void {
  const provider = config?.model.provider ?? 'custom';
  settingsProvider = provider;
  settingsModels = [];

  byId<HTMLSelectElement>('f-provider').value = provider;
  byId<HTMLInputElement>('f-url').value = config?.model.base_url ?? specOf(provider).baseUrl ?? '';
  byId<HTMLInputElement>('f-key').value = '';
  byId<HTMLInputElement>('f-temp').value = String(config?.model.temperature ?? 0.3);
  // 对话覆盖要回填，否则保存一次就把它抹掉了
  byId<HTMLInputElement>('f-chat-temp').value =
    config?.model.chat?.temperature != null ? String(config.model.chat.temperature) : '';
  renderModelOptions(
    [],
    config?.model.model_id ?? '',
    config?.model.chat?.model_id ?? '',
  );
  renderProviderHint(provider);

  const thresholds = config?.correction?.thresholds;
  byId<HTMLSelectElement>('f-persona').value =
    config?.correction?.persona ?? config?.app.persona ?? 'encouraging';
  byId<HTMLInputElement>('f-confirm').value = String(thresholds?.confirm_score ?? 85);
  byId<HTMLInputElement>('f-auto').value = String(thresholds?.auto_pass_score ?? 90);
  byId<HTMLInputElement>('f-max').value = String(thresholds?.max_attempts ?? 3);
  byId<HTMLInputElement>('f-tts-enabled').checked = config?.tts?.enabled !== false;
  setSelect('f-tts-engine', config?.tts?.engine ?? 'browser', 'browser');
  byId<HTMLInputElement>('f-asr-enabled').checked = config?.asr?.enabled !== false;
  setSelect('f-asr-engine', config?.asr?.engine ?? 'browser', 'browser');
  setSelect('f-asr-lang', config?.asr?.language ?? '', '');
  byId<HTMLSelectElement>('f-theme').value = theme;
  byId<HTMLSelectElement>('f-ui-lang').value = getLang();

  byId('models-hint').textContent = '';
  byId('settings-dirty-confirm').classList.add('hidden');
  setFormError('');
  showSettingsTab('connect');
  byId('settings-mask').classList.remove('hidden');
  settingsBaseline = JSON.stringify(readSettings());
  refreshDirty();
  void refreshLan();
  byId<HTMLInputElement>('f-url').focus();
}

/** 下拉兜底：配置里出现当前 UI 未提供的引擎时，回退到可用项。 */
function setSelect(id: string, value: string, fallback: string): void {
  const select = byId<HTMLSelectElement>(id);
  const exists = Array.from(select.options).some((opt) => opt.value === value);
  select.value = exists ? value : fallback;
}

function closeSettings(): void {
  byId('settings-mask').classList.add('hidden');
  byId('settings-dirty-confirm').classList.add('hidden');
  setFormError('');
}

/** 所有关闭入口都走这里：有未保存修改时先确认，避免误触丢输入。 */
function requestCloseSettings(): void {
  if (!isDirty()) {
    closeSettings();
    return;
  }
  byId('settings-dirty-confirm').classList.remove('hidden');
  byId('btn-keep-editing').focus();
}

/** 丢弃：连草稿一起清掉，避免下次打开又"恢复"出被丢弃的内容。 */
function discardSettings(): void {
  providerDrafts.clear();
  closeSettings();
}

/** 拉模型列表：第 3 步的动作。失败不阻塞，退化为手动输入。 */
async function fetchModels(): Promise<void> {
  const provider = byId<HTMLSelectElement>('f-provider').value as ProviderId;
  const spec = specOf(provider);
  const hint = byId('models-hint');

  if (!spec.listModels) {
    hint.textContent = t('settings.modelsUnsupported');
    renderModelOptions([], readSettings().modelId, readSettings().chatModelId);
    return;
  }

  const baseUrl = byId<HTMLInputElement>('f-url').value.trim() || spec.baseUrl || '';
  if (!baseUrl) {
    hint.textContent = t('settings.needUrl');
    byId('f-url').focus();
    return;
  }

  const apiKey = byId<HTMLInputElement>('f-key').value.trim() || null;
  const button = byId<HTMLButtonElement>('btn-fetch-models');
  const current = readSettings();
  button.disabled = true;
  hint.textContent = t('settings.modelsLoading');

  try {
    settingsModels = await api.listModels({ provider, baseUrl, apiKey });
    hint.textContent = settingsModels.length
      ? t('settings.modelsCount', { n: settingsModels.length })
      : t('settings.modelsEmpty');
  } catch (e) {
    settingsModels = [];
    hint.textContent = t('settings.modelsFailed', { msg: errorMessage(e) });
  } finally {
    button.disabled = false;
    renderModelOptions(settingsModels, current.modelId, current.chatModelId);
    refreshDirty();
  }
}

function validateForm(form: SettingsDraft): string[] {
  const errors: string[] = [];
  if (!form.baseUrl) {
    errors.push(`model.base_url: ${t('settings.needUrl')}`);
  } else if (!/^https?:\/\//.test(form.baseUrl)) {
    errors.push(`model.base_url: ${t('settings.urlScheme')}`);
  }
  if (!form.modelId) {
    errors.push(`model.model_id: ${t('settings.needModel')}`);
  }

  const confirm = Number(form.confirm || 85);
  const auto = Number(form.auto || 90);
  const max = Number(form.max || 3);
  if (!Number.isFinite(confirm) || confirm < 0 || confirm > 100) {
    errors.push(`correction.thresholds.confirm_score: ${t('settings.thresholdRange')}`);
  }
  if (!Number.isFinite(auto) || auto < 0 || auto > 100) {
    errors.push(`correction.thresholds.auto_pass_score: ${t('settings.thresholdRange')}`);
  }
  if (confirm > auto) {
    errors.push(`correction.thresholds: ${t('settings.confirmAboveAuto')}`);
  }
  if (!Number.isFinite(max) || max < 1) {
    errors.push(`correction.thresholds.max_attempts: ${t('settings.maxAttemptsMin')}`);
  }
  return errors;
}
```

#### (d) `saveSettings` 整体替换（原 `app.ts:1951-2021`）

```ts
async function saveSettings(): Promise<void> {
  const form = readSettings();
  const localErrors = validateForm(form);
  if (localErrors.length) {
    showFieldErrors(localErrors);
    return;
  }

  const button = byId<HTMLButtonElement>('btn-save-settings');
  button.disabled = true;
  setFormError('');

  try {
    config = await api.saveSettings({
      provider: form.provider,
      modelId: form.modelId,
      apiKey: form.apiKey || null,
      baseUrl: form.baseUrl || null,
      temperature: form.temperature ? Number(form.temperature) : null,
      // 空串 = 显式清除对话覆盖；null 才是「不动」
      chatModelId: form.chatModelId || '',
      chatTemperature: form.chatTemperature ? Number(form.chatTemperature) : null,
      persona: form.persona,
      confirmScore: Number(form.confirm || 85),
      autoPassScore: Number(form.auto || 90),
      maxAttempts: Number(form.max || 3),
      ttsEnabled: form.ttsEnabled,
      ttsEngine: form.ttsEngine,
      asrEnabled: form.asrEnabled,
      asrEngine: form.asrEngine,
      asrLanguage: form.asrLang || null,
    });

    if (!config.tts.enabled) {
      autoSpeak = false;
      localStorage.setItem('opensay.autoSpeak', '0');
    }

    providerDrafts.clear();
    settingsBaseline = JSON.stringify(readSettings());
    refreshDirty();
    closeSettings();
    renderModel();
    renderGoal();
    renderHeader();
    renderMic();
    system(t('settings.saved'));
  } catch (e) {
    showFieldErrors(errorMessage(e).split('\n'));
  } finally {
    button.disabled = !isDirty();
  }
}
```

#### (e) 事件绑定（替换原 `app.ts:2422-2439`）

```ts
  byId('nav-settings').addEventListener('click', openSettings);
  byId('btn-close-settings').addEventListener('click', requestCloseSettings);
  byId('btn-cancel-settings').addEventListener('click', requestCloseSettings);
  byId('btn-keep-editing').addEventListener('click', () => {
    byId('settings-dirty-confirm').classList.add('hidden');
  });
  byId('btn-discard-settings').addEventListener('click', discardSettings);
  byId('btn-save-settings').addEventListener('click', () => void saveSettings());
  byId('settings-mask').addEventListener('click', (e) => {
    if (e.target === byId('settings-mask')) requestCloseSettings();
  });
  byId('settings-mask').addEventListener('keydown', (e) => {
    if ((e as KeyboardEvent).key === 'Escape') requestCloseSettings();
  });

  document.querySelectorAll<HTMLElement>('.settings-tab').forEach((node) => {
    node.addEventListener('click', () => {
      showSettingsTab((node.dataset.tab ?? 'connect') as SettingsTab);
    });
  });

  byId<HTMLSelectElement>('f-provider').addEventListener('change', (e) => {
    applyProvider((e.target as HTMLSelectElement).value as ProviderId);
  });
  byId('btn-default-url').addEventListener('click', () => {
    byId<HTMLInputElement>('f-url').value = specOf(settingsProvider).baseUrl ?? '';
    refreshDirty();
  });
  byId('btn-toggle-key').addEventListener('click', () => {
    const input = byId<HTMLInputElement>('f-key');
    const hidden = input.type === 'password';
    input.type = hidden ? 'text' : 'password';
    byId('btn-toggle-key').textContent = hidden ? t('settings.hideKey') : t('settings.showKey');
  });
  byId('btn-fetch-models').addEventListener('click', () => void fetchModels());

  byId<HTMLSelectElement>('f-model-select').addEventListener('change', (e) => {
    const manual = (e.target as HTMLSelectElement).value === MODEL_CUSTOM;
    byId('f-model-row').classList.toggle('hidden', !manual);
    if (manual) byId<HTMLInputElement>('f-model').focus();
    refreshDirty();
  });
  byId<HTMLSelectElement>('f-chat-model-select').addEventListener('change', (e) => {
    const manual = (e.target as HTMLSelectElement).value === MODEL_CUSTOM;
    byId('f-chat-model-row').classList.toggle('hidden', !manual);
    if (manual) byId<HTMLInputElement>('f-chat-model').focus();
    refreshDirty();
  });

  ['f-url', 'f-key', 'f-model', 'f-chat-model', 'f-temp', 'f-chat-temp', 'f-confirm', 'f-auto', 'f-max'].forEach(
    (id) => byId<HTMLInputElement>(id).addEventListener('input', refreshDirty),
  );
  ['f-persona', 'f-tts-enabled', 'f-tts-engine', 'f-asr-enabled', 'f-asr-engine', 'f-asr-lang'].forEach(
    (id) => byId(id).addEventListener('change', refreshDirty),
  );
```

> 原有 `closeMistakes` / `openMistakes` 等不受影响；`f-model` 从「主输入」降级为「手动兜底输入」，但 id 未变，其余引用它的代码无需改动。

### 3.8 `frontend/src/i18n.ts`

中文块（`settings.saved` 之后）追加：

```ts
  'settings.unsaved': '未保存',
  'settings.tabConnect': '模型连接',
  'settings.tabPractice': '练习',
  'settings.tabVoice': '语音',
  'settings.tabAdvanced': '外观与高级',
  'settings.stepEndpoint': '服务地址',
  'settings.stepKey': '鉴权',
  'settings.stepModel': '选择模型',
  'settings.stepTuning': '采样参数',
  'settings.useDefault': '用默认',
  'settings.showKey': '显示',
  'settings.hideKey': '隐藏',
  'settings.keyRequired': '该供应商需要 API Key；已保存的密钥会保留，留空表示不修改。',
  'settings.keyOptional': '该供应商无需 Key，留空即可。',
  'settings.fetchModels': '获取模型列表',
  'settings.modelsLoading': '正在读取模型列表…',
  'settings.modelsCount': '已读取 {n} 个模型',
  'settings.modelsEmpty': '端点返回空列表，请手动填写模型 ID',
  'settings.modelsFailed': '读取失败：{msg}；可手动填写模型 ID',
  'settings.modelsUnsupported': '该供应商不支持列出模型，请手动填写模型 ID',
  'settings.needUrl': '请先填写 base_url',
  'settings.urlScheme': 'base_url 必须以 http:// 或 https:// 开头',
  'settings.manualModel': '手动输入模型 ID…',
  'settings.modelId': '模型 ID',
  'settings.chatModelId': '对话模型 ID',
  'settings.followScoring': '跟随打分模型',
  'settings.unsavedPrompt': '有未保存的修改，关闭将丢失',
  'settings.discard': '丢弃并关闭',
  'settings.keepEditing': '继续编辑',
  'settings.footNote': '主题与界面语言即时生效；其余项保存后生效',
  'settings.instantNote': '本页设置即时生效，不需要保存。',
  'settings.thresholdNote': '达标线不能高于自动放行线；这些值会写入共享配置，CLI 立即生效。',
  'providerNote.ollama': '本地推理，无需鉴权；模型名需与 ollama list 一致。',
  'providerNote.deepseek': '需要 API Key；打分建议固定低温度。',
  'providerNote.openai': '需要 API Key；接口与标准 OpenAI 完全一致。',
  'providerNote.azure': 'Azure 无统一端点，也不提供模型列表；请填 deployment 路径并手动填写模型 ID。',
  'providerNote.moonshot': '需要 API Key。',
  'providerNote.zhipu': '需要 API Key。',
  'providerNote.dashscope': '需要 API Key；兼容模式走 OpenAI 协议。',
  'providerNote.custom': '任意 OpenAI 兼容服务，需自行填 base_url 与模型 ID。',
```

英文块对应位置追加：

```ts
  'settings.unsaved': 'Unsaved',
  'settings.tabConnect': 'Model connection',
  'settings.tabPractice': 'Practice',
  'settings.tabVoice': 'Voice',
  'settings.tabAdvanced': 'Appearance & advanced',
  'settings.stepEndpoint': 'Endpoint',
  'settings.stepKey': 'Authentication',
  'settings.stepModel': 'Pick a model',
  'settings.stepTuning': 'Sampling',
  'settings.useDefault': 'Use default',
  'settings.showKey': 'Show',
  'settings.hideKey': 'Hide',
  'settings.keyRequired': 'This provider needs an API key. A saved key is kept; leave blank to keep it.',
  'settings.keyOptional': 'This provider needs no key — leave it blank.',
  'settings.fetchModels': 'Fetch model list',
  'settings.modelsLoading': 'Reading models…',
  'settings.modelsCount': '{n} models found',
  'settings.modelsEmpty': 'The endpoint returned no models — enter the model ID manually',
  'settings.modelsFailed': 'Failed: {msg}. You can enter the model ID manually',
  'settings.modelsUnsupported': 'This provider cannot list models — enter the model ID manually',
  'settings.needUrl': 'Enter the base_url first',
  'settings.urlScheme': 'base_url must start with http:// or https://',
  'settings.manualModel': 'Enter a model ID…',
  'settings.modelId': 'Model ID',
  'settings.chatModelId': 'Chat model ID',
  'settings.followScoring': 'Follow the scoring model',
  'settings.unsavedPrompt': 'Unsaved changes will be lost on close',
  'settings.discard': 'Discard and close',
  'settings.keepEditing': 'Keep editing',
  'settings.footNote': 'Theme and language apply instantly; everything else applies on save',
  'settings.instantNote': 'Settings on this tab apply instantly — no save needed.',
  'settings.thresholdNote': "The pass line can't exceed the auto-pass line. These values are shared with the CLI.",
  'providerNote.ollama': 'Local inference, no auth. Model names must match `ollama list`.',
  'providerNote.deepseek': 'Needs an API key. Keep the scoring temperature low.',
  'providerNote.openai': 'Needs an API key. Fully compatible with the OpenAI API.',
  'providerNote.azure': 'No default endpoint and no model list — enter the deployment path and the model ID manually.',
  'providerNote.moonshot': 'Needs an API key.',
  'providerNote.zhipu': 'Needs an API key.',
  'providerNote.dashscope': 'Needs an API key. Compatible mode speaks the OpenAI protocol.',
  'providerNote.custom': 'Any OpenAI-compatible service — fill in base_url and model ID yourself.',
```

旧的 `settings.providerNote` 可以删除（已被 `providerNote.*` 取代）。

### 3.9 `frontend/src/styles.css`

追加到「局域网同步」样式之后：

```css
/* ---------- 设置弹窗：分页签 + 步骤 ---------- */

.modal-settings {
  width: 720px;
}

.modal-head .dirty-badge {
  margin-left: auto;
  margin-right: 8px;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  color: var(--text-dim);
  border: 1px solid var(--line-strong);
  background: var(--bg);
}

/* 徽标出现时接管 auto 边距，关闭按钮回到徽标右侧 */
.modal-head .dirty-badge + .icon-btn {
  margin-left: 0;
}

.settings-shell {
  display: grid;
  grid-template-columns: 136px 1fr;
  min-height: 0;
}

.settings-nav {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 12px 8px;
  border-right: 1px solid var(--line);
  background: var(--bg);
}

.settings-tab {
  padding: 8px 10px;
  border-radius: 8px;
  text-align: left;
  font-size: 12.5px;
  color: var(--text-dim);
}

.settings-tab:hover {
  background: var(--bg-hover);
  color: var(--text);
}

.settings-tab.active {
  background: var(--bg-panel);
  color: var(--text);
  box-shadow: inset 2px 0 0 var(--accent);
}

.settings-panes {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px;
  max-height: 60vh;
  overflow-y: auto;
}

.settings-pane {
  display: none;
  flex-direction: column;
  gap: 10px;
}

.settings-pane.active {
  display: flex;
}

.settings-panes label {
  display: flex;
  flex-direction: column;
  gap: 5px;
  font-size: 12px;
  color: var(--text-dim);
}

.settings-panes input,
.settings-panes select {
  background: var(--bg-panel);
  border: 1px solid var(--line-strong);
  border-radius: 8px;
  padding: 7px 10px;
  color: var(--text);
  font: inherit;
  font-size: 13px;
  outline: none;
}

.settings-panes input:focus,
.settings-panes select:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 3px var(--accent-soft);
}

.settings-panes label.check-row {
  flex-direction: row;
  align-items: center;
  gap: 8px;
}

.step {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--line);
  border-radius: 10px;
  background: var(--bg);
}

.step-head {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  font-weight: 600;
  color: var(--text);
}

.step-no {
  width: 18px;
  height: 18px;
  border-radius: 999px;
  display: grid;
  place-items: center;
  font-family: var(--mono);
  font-size: 11px;
  color: var(--text-dim);
  border: 1px solid var(--line-strong);
}

.field-row {
  display: flex;
  align-items: center;
  gap: 6px;
}

.field-row input {
  flex: 1;
  min-width: 0;
}

.ghost-btn.mini {
  padding: 4px 10px;
  border: 1px solid var(--line);
  font-size: 12px;
  white-space: nowrap;
}

.field-invalid {
  border-color: #dc2626 !important;
  box-shadow: 0 0 0 3px color-mix(in srgb, #dc2626 16%, transparent) !important;
}

.modal-foot-settings {
  flex-direction: column;
  align-items: stretch;
  gap: 8px;
}

.foot-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

.dirty-confirm {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border: 1px solid var(--line);
  border-radius: 8px;
  background: var(--bg);
  font-size: 12px;
  color: var(--text-dim);
}

.dirty-confirm span:first-child {
  margin-right: auto;
}

.ghost-btn.danger {
  color: #dc2626;
  border-color: color-mix(in srgb, #dc2626 35%, transparent);
}
```

---

## 四、验收清单

| # | 操作 | 期望 |
| :--- | :--- | :--- |
| 1 | 打开设置 → 只改达标线 → 关掉 | 弹确认条；点「继续编辑」留在弹窗，改动还在 |
| 2 | 同上，点「丢弃并关闭」 | 关闭；再打开时达标线是旧值 |
| 3 | 填好 URL + Key，误点供应商下拉换成别的 | URL 换成新家默认值，**Key 仍保留在原供应商草稿里**；切回去 Key 回来了 |
| 4 | 填 URL + Key → 点「获取模型列表」 | 下拉出现模型；选中后「模型 ID」输入框隐藏 |
| 5 | 断网/错误 Key → 点获取 | 提示失败原因，下拉自动切到「手动输入模型 ID…」，已填内容不丢 |
| 6 | Azure 供应商 → 点获取 | 直接提示不支持，保持手动输入 |
| 7 | 已有对话温度 0.7 → 只改练习页达标线 → 保存 | `~/.config/opensay/config.json` 里 `model.chat.temperature` **仍是 0.7** |
| 8 | 把对话模型选回「跟随打分模型」→ 保存 | 配置里 `model.chat` 被移除 |
| 9 | 保存失败（例如达标线 > 放行线） | 弹窗不关，达标线输入框红框并聚焦，顶部显示原因 |
| 10 | 未做任何修改 | 保存按钮禁用，标题栏无「未保存」徽标 |
| 11 | 点遮罩 / Esc | 与「取消」行为一致，有改动时先确认 |
| 12 | 切到「外观与高级」改主题 | 立即生效，不产生「未保存」状态 |

命令层验证：

```bash
cd model && cargo test --offline        # 新增 5 个测试（models_url ×2、parse_model_ids ×3）
cd src-tauri && cargo test
npm --prefix frontend run check
node scripts/check-parity.mjs           # 新增两条命令后确认 CLI/App 能力表未失衡
```

---

## 五、取舍与风险

| 项 | 说明 |
| :--- | :--- |
| **Azure 没有 `/models`** | `providers.rs` 已注明 Azure 无统一端点、走 deployment 路径。方案里用 `listModels: false` 直接不显示拉取按钮，保留手动输入，而不是让它去撞一个必然 404 的接口。 |
| **部分兼容端点不支持 `/models`** | 404 / 501 会走 `ModelError::Http`，前端退化为手动输入并显示状态码。不为此加"猜模型名"的兜底。 |
| **密钥仍可能出现在内存草稿里** | 草稿只在当前会话内存、关闭即清、不写 localStorage。跨供应商切换时保留草稿是「可撤销」的前提，代价是密钥在进程内存里多留一会儿——与现状（输入框里本来就有明文）相比没有新增暴露面。 |
| **不做自动保存** | 自动保存会与「CLI 共用同一份配置文件」冲突：边打字边落盘，CLI 侧可能读到半成品配置。保持显式保存 + 原子落盘。 |
| **`save_settings` 与旧命令并存** | 保留 `configure_provider` / `save_preferences` 不动（CLI 与测试可能依赖），桌面端只切到新命令。后续可把旧命令标记为 deprecated。 |
| **i18n 的 `btn-toggle-key` 文案** | 该按钮文本由 JS 切换，`applyI18n` 在切换语言时会按 `data-i18n` 重置回「显示」。可接受；若要更严谨，改为两个图标按钮或给按钮加 `data-i18n-skip`。 |
| **文档同步** | `docs/CONFIGURATION.md` 需要补一节「在桌面端选模型（URL → Key → 列表 → 保存）」，`docs/FEATURES.md` 的命令表要加上 `list_models` / `save_settings`。 |

---

## 六、最小落地顺序

如果不想一次改完，按这个顺序做也能每一步都可用：

1. **只做防误触**（3.7(c) 的脏状态 + `requestCloseSettings` + 3.7(e) 的关闭绑定 + 3.9 的徽标与确认条样式）——不动后端，直接消灭「误触丢全部」。
2. **修 `f-chat-temp` 回填 + 对话覆盖合并**（3.4 的 `merge_chat` 与 `save_settings`）——消灭静默丢字段。
3. **分页签 + 四步布局**（3.7(b)）——解决「繁琐」。
4. **补 `/models` 与下拉选模型**（3.1–3.6）——补上缺失的流程。
<!-- AIGC: {"Label":"1","ContentProducer":"001191110000802100433B10002","ProduceID":"376635417491206_1796524041_999a0bcdd6414096ad38f428bd0f9bea","ReservedCode1":"09e9a68bc1f0643f72e393f39f227368ca62d75045bcfac2a8ff02ef6241cb98","ContentPropagator":"001191110000802100433B10002","PropagateID":"376635417491206_1796524041_999a0bcdd6414096ad38f428bd0f9bea","ReservedCode2":"09e9a68bc1f0643f72e393f39f227368ca62d75045bcfac2a8ff02ef6241cb98"} -->
