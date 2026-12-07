# 配置

> **简体中文** · [English](CONFIGURATION.md)

OpenSay 的桌面端、CLI、局域网同步共用同一份配置契约。

> 权威定义：[`config.schema.json`](../config.schema.json) · TS 镜像：[`frontend/src/config/schema.ts`](../frontend/src/config/schema.ts) · Rust 实现：[`core/src/config.rs`](../core/src/config.rs)

---

## 1. 文件位置与加载

| 项 | 路径 |
| :--- | :--- |
| 配置 | `~/.config/opensay/config.json`（`XDG_CONFIG_HOME` 优先） |
| 主密钥 | `~/.config/opensay/master.key`（权限 600） |
| 会话库 | 由 `persistence.db_path` 指定，默认 `~/Library/Application Support/opensay/coach.db` |

桌面端保存后立即落盘，CLI 下次启动生效；反之亦然。配置读取失败时使用默认配置启动，不会直接崩溃。

---

## 2. 完整示例

```jsonc
{
  "version": "1.0.0",
  "app": {
    "name": "OpenSay",
    "persona": "encouraging",     // encouraging | strict
    "language": "en",             // 目标语言：en | en-US | en-GB | ja | de | es
    "ui_language": "zh-CN",       // 界面与讲评语言：zh-CN | en-US | ja-JP | de-DE | es-ES
    "voice_locale": null          // 可选 BCP-47 覆盖；null 时由 language 推导
  },
  "model": {
    "provider": "ollama",
    "model_id": "qwen2.5:7b",
    "temperature": 0.3,
    "max_tokens": 1024,
    "timeout_secs": 60,
    "chat": {                     // 可选：对话模型覆盖
      "model_id": "qwen2.5:14b",
      "temperature": 0.7
    }
  },
  "tts": {
    "engine": "browser",          // browser | openai | azure | edge
    "enabled": true,
    "voice": null,
    "voices": {},                 // 按语言的音色，如 { "ja": "japanese-voice" }
    "rate": 1.0,
    "pitch": 1.0
  },
  "asr": {
    "engine": "browser",          // browser | http | custom
    "enabled": true,
    "language": null,             // null = 跟随目标 locale（ja-JP、de-DE…）
    "base_url": null,
    "model_id": "whisper-1",
    "api_key": null
  },
  "correction": {
    "persona": "encouraging",
    "rubric": {
      "dimensions": [
        { "name": "语法", "weight": 0.3 },
        { "name": "用词地道性", "weight": 0.3 },
        { "name": "句式多样性", "weight": 0.2 },
        { "name": "连贯性", "weight": 0.2 }
      ]
    },
    "thresholds": {
      "confirm_score": 85,
      "auto_pass_score": 90,
      "max_attempts": 3
    }
  },
  "persistence": {
    "db_path": "~/Library/Application Support/opensay/coach.db",
    "history_limit": 50
  }
}
```

---

## 3. 模型接入：一轮练习，两次调用

| 调用 | 模式 | 建议 |
| :--- | :--- | :--- |
| 打分 | 非流式、严格 JSON、低温 | 稳定优先；可用远端强模型 |
| 对话 | 流式、按 Persona | 体验优先；可用本地模型 |

`model.chat` 可以覆盖任意字段，未写的字段继承顶层，因此支持：

- 打分与对话用同一模型；
- **打分用远端、对话用本地**；
- 打分与对话用不同供应商。

解析入口：

- `ModelConfig::scoring_endpoint()`：顶层字段优先、供应商预设兜底；
- `ModelConfig::chat_endpoint()`：`chat` 覆盖优先、缺失回落。

### 供应商预设

| provider | 默认 `base_url` | 需要 API Key | 流式 |
| :--- | :--- | :--- | :--- |
| `ollama` | `http://127.0.0.1:11434/v1` | 否 | 是 |
| `deepseek` | `https://api.deepseek.com/v1` | 是 | 是 |
| `openai` | `https://api.openai.com/v1` | 是 | 是 |
| `moonshot` | `https://api.moonshot.cn/v1` | 是 | 是 |
| `zhipu` | `https://open.bigmodel.cn/api/paas/v4` | 是 | 是 |
| `dashscope` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | 是 | 是 |
| `azure` | 无（自填 deployment 路径） | 是 | 是 |
| `custom` | 无（任意 OpenAI 兼容服务） | 否 | 是 |

规则：

- 预设只填**确定**的信息；不确定的（如 Azure 路径）交给显式字段；
- 显式配置**永远优先**于预设；
- 供应商要求 Key 但没填，`Config::validate()` 阶段直接报错；
- 供应商不支持流式时自动降级为一次普通请求，前端仍拿到完整文本。

---

## 4. 配置字段速查

| 字段 | 说明 |
| :--- | :--- |
| `version` | SemVer；读取方遇到更高主版本拒绝加载 |
| `app.persona` | `encouraging` 鼓励型 / `strict` 严谨纠错 |
| `model.source` | `local`（Ollama）/ `remote` / `third-party` |
| `model.provider` | 供应商预设；留空按 `source` 推断 |
| `model.base_url` | OpenAI 兼容地址；留空取预设（`custom` / `azure` 必填） |
| `model.api_key` | **只存密文**，导出快照时被剥离 |
| `model.temperature` | 打分建议固定低温度 |
| `app.language` | 目标语言；切换时会连带改写预设 rubric、音色 locale 与角色话题 |
| `app.ui_language` | 界面与讲评语言，与 `app.language` 相互独立 |
| `app.voice_locale` | 可选的 BCP-47 覆盖（朗读 / 识别）；null 时由 `app.language` 推导 |
| `tts.voices` | 按语言的音色表（`{ "ja": "..." }`），缺省回落 `tts.voice` |
| `model.chat` | 对话覆盖：`provider` / `base_url` / `model_id` / `temperature` 等 |
| `correction.rubric` | 评分维度与权重，权重和须为 1.0（容差 0.01） |
| `correction.thresholds` | `confirm_score ≤ auto_pass_score`，`max_attempts ≥ 1` |
| `persistence.db_path` | SQLite 路径，`~` 自动展开 |
| `persistence.history_limit` | 会话列表默认数量上限 |

校验入口：`Config::validate()`（Rust）与 `validateConfig()`（TS），规则一一对应。

---

## 5. 密钥处理

- `Secret` 的 `Debug` 输出 `Secret(<redacted>)`，不会泄露明文；
- 落盘与 `to_client_snapshot()` 都只写密文；快照额外剥掉 `api_key` 字段；
- 加密是带主密钥的流混淆，用于防明文泄露；**不提供完整性保护**；
- 主密钥由操作系统随机源（`getrandom`）生成，不用「时间戳 + PID」这类可推算熵；
- `master.key` 与含密文的 `config.json` 均以 0600 落盘；
- 主密钥默认存入系统钥匙串（macOS Keychain / Windows Credential Manager / Linux Secret Service）；钥匙串不可用时回退到 0600 的 `master.key`。设置 `OPENSAY_NO_KEYCHAIN=1` 可强制只用文件。旧 `master.key` 会在下次使用时自动迁移到钥匙串。

---

## 6. 持久化

SQLite 仓储实现 `opensay_core::SessionRepo` 端口，四张表：

| 表 | 作用 |
| :--- | :--- |
| `sessions` | 一次连续练习，记录 `topic` 与 `config_version` |
| `turns` | 一轮练习，保存 `state` / `attempts`（恢复依据） |
| `messages` | 用户与 AI 的消息 |
| `scores` | 每次打分，**只追加不覆盖** |

设计约束：

1. **一次打分 = 一条不可变记录**；错题本 = 查 `total < 阈值`，A/B = 按 `model_id` 分组；
2. **状态可恢复**：重启后从 `turns` + 最新 `scores` 重建状态机；
3. **配置版本可追溯**：`config_version` 记在 session 上，旧记录不因改配置而失真；
4. **状态机与数据库一致**：`apply_score` 先推进状态机再落库；落库失败则一并回滚，该轮可重新打分。

数据库打不开时回退内存库，保证应用仍能启动。

---

## 7. TTS 配置

| 引擎 | 实现位置 | 说明 |
| :--- | :--- | :--- |
| `browser` | `frontend/src/tts/browser.ts` | WebView `SpeechSynthesis`，零配置 |
| `openai` / `azure` | `model/src/tts.rs` | Rust 调 `/audio/speech`，音频以 base64 事件推给前端 |
| `edge` | 预留 | 需要 WebSocket 客户端，当前返回明确错误 |

- 朗读前自动 `cancel()` 上一句，避免叠加；
- `tts_speak` 复用**对话端点**的地址与密钥；
- 文本为空或语速 / 音高越界会在 `TtsRequest::validate()` 阶段被拦下。

---

## 8. ASR 配置

| 引擎 | 实现位置 | 说明 |
| :--- | :--- | :--- |
| `browser` | `frontend/src/asr/browser.ts` | WebView `SpeechRecognition`，零配置 |
| `http` / `custom` | `frontend/src/asr/recorder.ts` + `model/src/asr.rs` | 录音后由 Rust 调 `/audio/transcriptions` |

- `http` / `custom` 必须提供 `base_url`；
- `api_key` 留空时复用对话端点的密钥；
- 识别结果只回填输入框，用户确认后照常发送，状态机不感知语音；
- 浏览器引擎依赖 WebView 支持情况，不支持时改用 `http`。

---

## 9. 局域网只读快照

设置弹窗可手动开启局域网服务，开启后显示地址与 6 位配对码：

```bash
curl "http://192.168.1.10:54321/health"
curl "http://192.168.1.10:54321/snapshot?code=123456"
```

- 默认关闭，每次启动重新生成配对码；
- 仅接受私有地址（回环 / 10/8 / 172.16/12 / 192.168/16 / 链路本地 / IPv6 ULA）；
- 只返回 `to_client_snapshot()`，密钥已剥离；服务端不提供任何写接口。
