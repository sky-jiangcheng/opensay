# Configuration

> **English** · [简体中文](CONFIGURATION.zh-CN.md)

OpenSay's desktop app, CLI, and LAN sync share the same configuration contract.

> Authoritative definition: [`config.schema.json`](../config.schema.json) · TS mirror: [`frontend/src/config/schema.ts`](../frontend/src/config/schema.ts) · Rust implementation: [`core/src/config.rs`](../core/src/config.rs)

---

## 1. File locations and loading

| Item | Path |
| :--- | :--- |
| Configuration | `~/.config/opensay/config.json` (`XDG_CONFIG_HOME` takes priority) |
| Master key | `~/.config/opensay/master.key` (permissions 600) |
| Session database | Specified by `persistence.db_path`, default `~/Library/Application Support/opensay/coach.db` |

The desktop app persists immediately after saving, while the CLI takes effect on the next launch; the same applies in reverse. If the configuration fails to load, the app starts with the default configuration instead of crashing.

---

## 2. Full example

```jsonc
{
  "version": "1.0.0",
  "app": {
    "name": "OpenSay",
    "persona": "encouraging",     // encouraging | strict
    "language": "en",             // target language: en | en-US | en-GB | ja | de | es
    "ui_language": "zh-CN",       // UI + coach-note language: zh-CN | en-US | ja-JP | de-DE | es-ES
    "voice_locale": null          // optional BCP-47 override; derived from language when null
  },
  "model": {
    "provider": "ollama",
    "model_id": "qwen2.5:7b",
    "temperature": 0.3,
    "max_tokens": 1024,
    "timeout_secs": 60,
    "chat": {                     // Optional: chat model override
      "model_id": "qwen2.5:14b",
      "temperature": 0.7
    }
  },
  "tts": {
    "engine": "browser",          // browser | openai | azure | edge
    "enabled": true,
    "voice": null,
    "voices": {},                 // per-language voices, e.g. { "ja": "japanese-voice" }
    "rate": 1.0,
    "pitch": 1.0
  },
  "asr": {
    "engine": "browser",          // browser | http | custom
    "enabled": true,
    "language": null,             // null = follow the target locale (ja-JP, de-DE…)
    "base_url": null,
    "model_id": "whisper-1",
    "api_key": null
  },
  "correction": {
    "persona": "encouraging",
    "rubric": {
      "dimensions": [
        { "name": "Grammar", "weight": 0.3 },
        { "name": "Idiomatic word choice", "weight": 0.3 },
        { "name": "Sentence variety", "weight": 0.2 },
        { "name": "Coherence", "weight": 0.2 }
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

Dimension names are display labels and can be localized; the example above uses English labels.

---

## 3. Model integration: one practice turn, two calls

| Call | Mode | Recommendation |
| :--- | :--- | :--- |
| Scoring | Non-streaming, strict JSON, low temperature | Stability first; a strong remote model works well |
| Chat | Streaming, per persona | Experience first; a local model works well |

`model.chat` can override any field; fields that are not set inherit from the top level, which supports:

- Using the same model for scoring and chat;
- **Remote model for scoring, local model for chat**;
- Using different providers for scoring and chat.

Resolution entry points:

- `ModelConfig::scoring_endpoint()`: top-level fields take priority, with provider presets as the fallback;
- `ModelConfig::chat_endpoint()`: `chat` overrides take priority, falling back when missing.

### Provider presets

| provider | Default `base_url` | Requires API key | Streaming |
| :--- | :--- | :--- | :--- |
| `ollama` | `http://127.0.0.1:11434/v1` | No | Yes |
| `deepseek` | `https://api.deepseek.com/v1` | Yes | Yes |
| `openai` | `https://api.openai.com/v1` | Yes | Yes |
| `moonshot` | `https://api.moonshot.cn/v1` | Yes | Yes |
| `zhipu` | `https://open.bigmodel.cn/api/paas/v4` | Yes | Yes |
| `dashscope` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | Yes | Yes |
| `azure` | None (fill in the deployment path yourself) | Yes | Yes |
| `custom` | None (any OpenAI-compatible service) | No | Yes |

Rules:

- Presets fill in only **certain** information; uncertain values (such as the Azure path) are left to explicit fields;
- Explicit configuration **always takes priority** over presets;
- If a provider requires a key but none is provided, `Config::validate()` reports an error directly;
- When a provider does not support streaming, it automatically degrades to a single regular request, and the frontend still receives the full text.

---

## 4. Configuration field reference

| Field | Description |
| :--- | :--- |
| `version` | SemVer; readers refuse to load a higher major version |
| `app.persona` | `encouraging` encouraging / `strict` rigorous correction |
| `model.source` | `local` (Ollama) / `remote` / `third-party` |
| `model.provider` | Provider preset; when empty, inferred from `source` |
| `model.base_url` | OpenAI-compatible address; when empty, the preset is used (`custom` / `azure` require it) |
| `model.api_key` | **Stored as ciphertext only**; stripped when exporting a snapshot |
| `model.temperature` | A fixed low temperature is recommended for scoring |
| `app.language` | Target language; switching it also rewrites the preset rubric, the voice locale and the role topics |
| `app.ui_language` | Interface and coach-note language; independent of `app.language` |
| `app.voice_locale` | Optional BCP-47 override for TTS / ASR; derived from `app.language` when null |
| `tts.voices` | Per-language voice map (`{ "ja": "..." }`); falls back to `tts.voice` |
| `model.chat` | Chat overrides: `provider` / `base_url` / `model_id` / `temperature`, etc. |
| `correction.rubric` | Scoring dimensions and weights; weights must sum to 1.0 (tolerance 0.01) |
| `correction.thresholds` | `confirm_score ≤ auto_pass_score`, `max_attempts ≥ 1` |
| `persistence.db_path` | SQLite path; `~` is expanded automatically |
| `persistence.history_limit` | Default maximum number of sessions in the list |

Validation entry points: `Config::validate()` (Rust) and `validateConfig()` (TS), with rules that correspond one to one.

---

## 5. Key handling

- `Secret`'s `Debug` output is `Secret(<redacted>)` and never leaks plaintext;
- Both persistence and `to_client_snapshot()` write ciphertext only; the snapshot additionally strips the `api_key` field;
- Encryption is stream obfuscation with a master key, used to prevent plaintext leakage; **it does not provide integrity protection**;
- The master key is generated from the operating system's random source (`getrandom`), not from predictable entropy such as "timestamp + PID";
- `master.key` and the ciphertext-containing `config.json` are both written with 0600 permissions;
- The master key is stored in the OS keychain by default (macOS Keychain / Windows Credential Manager / Linux Secret Service), with a `0600` `master.key` file as fallback when the keychain is unavailable; set `OPENSAY_NO_KEYCHAIN=1` for file-only mode. Existing `master.key` values are migrated to the keychain on next use.

---

## 6. Persistence

The SQLite repository implements the `opensay_core::SessionRepo` port, with four tables:

| Table | Purpose |
| :--- | :--- |
| `sessions` | One continuous practice session, recording `topic` and `config_version` |
| `turns` | One practice turn, storing `state` / `attempts` (the basis for restoration) |
| `messages` | User and AI messages |
| `scores` | Each scoring run, **append-only, never overwritten** |

Design constraints:

1. **One scoring run = one immutable record**; mistakes notebook = query `total < threshold`, A/B = group by `model_id`;
2. **State is recoverable**: after a restart, the state machine is rebuilt from `turns` + the latest `scores`;
3. **Configuration versions are traceable**: `config_version` is recorded on the session, so old records are not distorted by configuration changes;
4. **The state machine and database stay consistent**: `apply_score` advances the state machine first, then persists; if persistence fails, both are rolled back and the turn can be scored again.

If the database cannot be opened, it falls back to an in-memory database so the app can still start.

---

## 7. TTS configuration

| Engine | Implementation | Description |
| :--- | :--- | :--- |
| `browser` | `frontend/src/tts/browser.ts` | WebView `SpeechSynthesis`, zero configuration |
| `openai` / `azure` | `model/src/tts.rs` | Rust calls `/audio/speech`; audio is pushed to the frontend as base64 events |
| `edge` | Reserved | Requires a WebSocket client; currently returns an explicit error |

- Before speaking, the previous sentence is `cancel()`ed automatically to avoid overlap;
- `tts_speak` reuses the address and key of the **chat endpoint**;
- Empty text or out-of-range rate / pitch is rejected at the `TtsRequest::validate()` stage.

---

## 8. ASR configuration

| Engine | Implementation | Description |
| :--- | :--- | :--- |
| `browser` | `frontend/src/asr/browser.ts` | WebView `SpeechRecognition`, zero configuration |
| `http` / `custom` | `frontend/src/asr/recorder.ts` + `model/src/asr.rs` | After recording, Rust calls `/audio/transcriptions` |

- `http` / `custom` must provide `base_url`;
- When `api_key` is empty, the chat endpoint's key is reused;
- Recognition results only fill the input box; the user sends as usual after confirming, so the state machine is unaware of voice;
- The browser engine depends on WebView support; use `http` when unsupported.

---

## 9. LAN read-only snapshot

The settings dialog can manually enable the LAN service; once enabled, it displays the address and a 6-digit pairing code:

```bash
curl "http://192.168.1.10:54321/health"
curl "http://192.168.1.10:54321/snapshot?code=123456"
```

- Disabled by default; the pairing code is regenerated on every launch;
- Accepts only private addresses (loopback / 10/8 / 172.16/12 / 192.168/16 / link-local / IPv6 ULA);
- Returns only `to_client_snapshot()`, with keys stripped; the server provides no write endpoints.
