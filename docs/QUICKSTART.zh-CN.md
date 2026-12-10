# 快速开始

> **简体中文** · [English](QUICKSTART.md)

从零安装 OpenSay，配置一个模型，然后完成第一轮练习。

> 返回 [README](../README.zh-CN.md) · 配置细节见 [CONFIGURATION.md](CONFIGURATION.zh-CN.md) · 功能说明见 [FEATURES.md](FEATURES.zh-CN.md)

---

## 1. 选择入口

| 入口 | 适合 | 安装方式 |
| :--- | :--- | :--- |
| 桌面 App | 日常练习、看评分卡 | 下载安装包，或从源码构建 |
| CLI | 键盘流、远程 / 无 GUI 环境 | `./scripts/install-cli.sh` |

桌面端和 CLI 共用同一份配置与 SQLite 会话库，可以随时切换。

---

## 2. 环境要求

- **运行桌面 App**：macOS 12+ / Windows 10+ / 主流 Linux 发行版。
- **从源码构建**：Rust stable、Node.js 20+。
  - macOS：Xcode 命令行工具。
  - Linux：`libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf` 等。
- **模型**：本地 [Ollama](https://ollama.com)，或任意 OpenAI 兼容服务（DeepSeek / OpenAI / Moonshot / 智谱 / DashScope / 自建）。

---

## 3. 安装

### 3.1 下载桌面安装包

前往 [GitHub Releases](https://github.com/sky-jiangcheng/opensay/releases)：

| 平台 | 文件 |
| :--- | :--- |
| macOS（Apple Silicon / Intel） | `OpenSay_<version>_universal.dmg` |
| Windows | `OpenSay_<version>_x64-setup.exe` 或 `*.msi` |
| Linux | `OpenSay_<version>_amd64.AppImage` / `*.deb` |

安装包默认未签名：

- macOS：右键「打开」，或 `xattr -cr /Applications/OpenSay.app`；
- Windows：SmartScreen 选择「更多信息 → 仍要运行」；
- Linux：`chmod +x OpenSay*.AppImage`。

### 3.2 从源码构建桌面端

```bash
./scripts/build-desktop.sh --check     # 检查依赖
./scripts/build-desktop.sh             # 构建 + 打包
./scripts/build-desktop.sh --no-bundle # 只编译不打包
```

产物在 `src-tauri/target/release/bundle/`。脚本会自动安装 Tauri CLI 与前端依赖；macOS 上若 dmg 脚本与新版 hdiutil 不兼容，会自动回退。

### 3.3 安装 CLI

```bash
./scripts/install-cli.sh              # 安装到 ~/.local/bin
opensay                               # 首次运行会引导配置
opensay --topic "Describe your weekend"
opensay --no-tui                      # 轻量行模式
./scripts/install-cli.sh --uninstall  # 卸载
```

---

## 4. 首次配置

### 4.1 向导

CLI 首次运行、或桌面端打开「模型设置」，按提示填写：

1. 选择供应商（内置 8 家预设）；
2. 填模型名；
3. 填 API Key（本地 Ollama 不需要）；
4. 保存。

配置写入 `~/.config/opensay/config.json`。API Key 只存密文；主密钥自动生成到 `~/.config/opensay/master.key`（权限 600），也可用 `OPENSAY_MASTER_KEY` 覆盖。

### 4.2 本地 Ollama 示例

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

### 4.3 三方模型示例

```jsonc
{
  "model": {
    "provider": "deepseek",
    "model_id": "deepseek-chat",
    "temperature": 0.3
  }
}
```

完整字段与混合配置见 [CONFIGURATION.md](CONFIGURATION.zh-CN.md)。

---

## 5. 开始练习

### 5.1 桌面端

1. 新建对话，输入一个话题（或点「话题模板」）；
2. 用英文回答，点发送；
3. 查看四维评分卡与改进建议；
4. 未达标则修改后重发；达标后进入下一轮；
5. 左侧可搜索 / 筛选 / 置顶会话，或打开「错题本」回练低分轮次。

输入区还提供：

- **陪练 / 助力 / 翻译** 切换：助力只聊天、不打分，每句在气泡下给出更优表达；翻译模式你用母语写，系统在气泡下给出目标语言译文，对方直接用目标语言接话，也不用先会写目标语言；
- **自动朗读**：用 TTS 朗读老师反馈；
- **语音输入**：识别结果回填输入框，确认后再发送；
- **设置 → 局域网同步**：让 iOS 端读取只读配置。

### 5.2 CLI

TTY 下默认全屏 TUI（交互参考 opencode）：

| 按键 | 作用 |
| :--- | :--- |
| `Enter` | 提交回答 / 运行选中的命令 |
| `↑` `↓` / `PgUp` `PgDn` | 滚动对话；命令面板中移动选择 |
| `/` + `Tab` | 命令面板：模糊搜索命令，补全会话 id（`/restore` `/pin` 等） |
| `F1` / `?` | 打开键位与命令帮助浮层（`?` 仅在输入为空时生效），`Esc` 关闭 |
| `Ctrl+C` | 忙时中断当前请求，空闲时退出 |
| `Ctrl+P` / `Ctrl+N` | 上一条 / 下一条输入 |
| `Esc` | 退出 |

常用斜杠命令：

| 命令 | 作用 |
| :--- | :--- |
| `/sessions` | 列出会话；支持关键词与 `--pinned` / `--low` / `--recent` / `--sort` / `--limit` |
| `/restore` | 恢复某个会话 |
| `/topic` | 切换话题 |
| `/pin` / `/unpin` | 置顶 / 取消置顶 |
| `/rename` / `/delete` | 重命名 / 删除 |
| `/export` | 导出 Markdown / JSON |
| `/review` | 错题本 |
| `/trail` | 练习轨迹 |
| `/pick` | 交互式选择会话 |
| `/chat` | 助力 |
| `/configure` / `/config` | 配置 / 查看配置 |
| `/quit` | 退出 |

行模式（`--no-tui`）提供同一组命令，适合管道与 CI。

---

## 6. 常见问题

| 现象 | 原因与处理 |
| :--- | :--- |
| `HTTP 401: Token not provided` | 请求没带 Authorization：API Key 没填、没保存成功，或主密钥与密文不匹配。重新在设置里填一次 API Key。 |
| `HTTP 401` 且 Key 明明填了 | 确认 `~/.config/opensay/master.key` 存在且权限 600；删除该文件后重新配置会生成新主密钥。 |
| 换服务后 404 | 检查 `base_url` 是否以 `/v1` 结尾、模型名与服务商控制台一致。 |
| macOS 提示无法验证开发者 | 未签名版本：右键「打开」，或 `xattr -cr /Applications/OpenSay.app`。 |
| 麦克风无反应 | 浏览器识别依赖 WebView 的 SpeechRecognition；不支持时在配置中把 `asr.engine` 改为 `http` 并填写 `base_url`。 |
| 局域网地址打不开 | 确认手机与电脑在同一网段、服务已开启、配对码正确；服务只接受私有地址。 |

更多排查见 [DEVELOPMENT.md](DEVELOPMENT.zh-CN.md#7-已知边界)。
