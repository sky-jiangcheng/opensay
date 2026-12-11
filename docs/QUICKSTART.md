# Quick Start

> **English** · [简体中文](QUICKSTART.zh-CN.md)

Install OpenSay from scratch, configure a model, then complete your first practice turn.

> Back to [README](../README.md) · For configuration details see [CONFIGURATION.md](CONFIGURATION.md) · For feature descriptions see [FEATURES.md](FEATURES.md)

---

## 1. Choose an entry point

| Entry | Best for | Installation |
| :--- | :--- | :--- |
| Desktop app | Daily practice, viewing scorecards | Download the installer, or build from source |
| CLI | Pipelines, scripts, headless environments | `cargo run -p opensay-cli` |

The desktop app and the CLI share the same configuration and SQLite session database, so you can switch between them at any time.

---

## 2. Requirements

- **Running the desktop app**: macOS 12+ / Windows 10+ / mainstream Linux distributions.
- **Building from source**: Rust stable, Node.js 20+.
  - macOS: Xcode Command Line Tools.
  - Linux: `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, etc.
- **Model**: local [Ollama](https://ollama.com), or any OpenAI-compatible service (DeepSeek / OpenAI / Moonshot / Zhipu / DashScope / self-hosted).

---

## 3. Installation

### 3.1 Download the desktop installer

Go to [GitHub Releases](https://github.com/sky-jiangcheng/opensay/releases):

| Platform | File |
| :--- | :--- |
| macOS (Apple Silicon / Intel) | `OpenSay_<version>_universal.dmg` |
| Windows | `OpenSay_<version>_x64-setup.exe` or `*.msi` |
| Linux | `OpenSay_<version>_amd64.AppImage` / `*.deb` |

Installers are unsigned by default:

- macOS: right-click "Open", or `xattr -cr /Applications/OpenSay.app`;
- Windows: in SmartScreen, choose "More info → Run anyway";
- Linux: `chmod +x OpenSay*.AppImage`.

### 3.2 Build the desktop app from source

```bash
./scripts/build-desktop.sh --check     # Check dependencies
./scripts/build-desktop.sh             # Build + package
./scripts/build-desktop.sh --no-bundle # Compile only, no packaging
```

Build outputs are in `src-tauri/target/release/bundle/`. The script automatically installs the Tauri CLI and frontend dependencies; on macOS, if the dmg script is incompatible with a newer hdiutil, it falls back automatically.

### 3.3 Run the CLI from source (line mode)

```bash
cargo run -p opensay-cli --release    # First run walks you through configuration
cargo run -p opensay-cli -- --topic "Describe your weekend"
```

The CLI is line mode only, aimed at pipes and headless environments; use the desktop app for interactive practice.

---

## 4. First-time configuration

### 4.1 Wizard

On the first CLI run, or when you open "Model settings" in the desktop app, fill in the following as prompted:

1. Choose a provider (8 built-in presets);
2. Enter the model name;
3. Enter the API key (not needed for local Ollama);
4. Save.

Configuration is written to `~/.config/opensay/config.json`. The API key is stored only as ciphertext; the master key is generated automatically at `~/.config/opensay/master.key` (permissions 600), and can also be overridden with `OPENSAY_MASTER_KEY`.

### 4.2 Local Ollama example

```jsonc
{
  "model": {
    "provider": "ollama",
    "model_id": "qwen2.5:7b",
    "temperature": 0.3,
    "chat": {
      "model_id": "qwen2.5:14b",
      "temperature": 0.7
    }
  }
}
```

### 4.3 Third-party model example

```jsonc
{
  "model": {
    "provider": "deepseek",
    "model_id": "deepseek-chat",
    "temperature": 0.3
  }
}
```

For the full field reference and mixed configurations, see [CONFIGURATION.md](CONFIGURATION.md).

---

## 5. Start practicing

### 5.1 Desktop

1. Start a new conversation and enter a topic (or click "Topic templates");
2. Answer in English and click send;
3. Review the four-dimension scorecard and improvement suggestions;
4. If below the threshold, revise and resend; once it passes, proceed to the next turn;
5. In the left sidebar you can search / filter / pin sessions, or open the "Mistakes notebook" to re-practice low-scoring turns.

The input area also offers:

- **Coach / Boost / Translate** toggle: boost only chats, without scoring, and puts a polished expression under each line; in translate mode you write in your native language, the target-language version appears under your bubble, and the other side answers in the target language — no need to write it first;
- **Auto read-aloud**: reads teacher feedback aloud using TTS;
- **Voice input**: the recognition result is filled into the input box and sent after you confirm;
- **Settings → LAN sync**: lets the iOS client read the read-only configuration.

### 5.2 CLI (line mode)

The full-screen TUI has been removed; the CLI keeps line mode only: one input per line, input starting with `/` is a command, anything else is an answer.

Common slash commands:

| Command | Purpose |
| :--- | :--- |
| `/sessions` | List sessions; supports keywords and `--pinned` / `--low` / `--recent` / `--sort` / `--limit` |
| `/restore` | Restore a session |
| `/topic` | Switch topic |
| `/pin` / `/unpin` | Pin / unpin |
| `/rename` / `/delete` | Rename / delete |
| `/export` | Export Markdown / JSON |
| `/review` | Mistakes notebook |
| `/trail` | Practice trail |
| `/pick` | Interactively select a session |
| `/chat` | Boost |
| `/configure` / `/config` | Configure / view configuration |
| `/quit` | Quit |

Commands can be fed on stdin, which suits pipelines, scripts and CI; use the desktop app for interactive practice.

---

## 6. Common issues

| Symptom | Cause and resolution |
| :--- | :--- |
| `HTTP 401: Token not provided` | The request did not carry Authorization: the API key was not filled in or not saved successfully, or the master key does not match the ciphertext. Re-enter the API key once in settings. |
| `HTTP 401` even though the key is filled in | Confirm that `~/.config/opensay/master.key` exists with permissions 600; deleting that file and reconfiguring generates a new master key. |
| 404 after switching services | Check whether `base_url` ends with `/v1` and whether the model name matches the provider console. |
| macOS says the developer cannot be verified | Unsigned build: right-click "Open", or `xattr -cr /Applications/OpenSay.app`. |
| Microphone does not respond | Browser recognition relies on the WebView's SpeechRecognition; if unsupported, change `asr.engine` to `http` in the configuration and fill in `base_url`. |
| LAN address does not open | Confirm that the phone and computer are on the same subnet, the service is enabled, and the pairing code is correct; the service only accepts private addresses. |

For more troubleshooting, see [DEVELOPMENT.md](DEVELOPMENT.md#7-known-boundaries).
