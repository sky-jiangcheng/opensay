<p align="right"><b>简体中文</b> · <a href="README.en.md">English</a></p>

<p align="center">
  <a href="https://github.com/sky-jiangcheng/opensay"><img src="brand/opensay-icon.svg" width="96" alt="OpenSay" /></a>
</p>

<h1 align="center">OpenSay 开口</h1>

<p align="center">
  <b>本地优先的英语 / 雅思口语表达陪练。</b><br/>
  设定一个话题 → 开口回答 → 模型按四维 rubric 打分 → 未达标就改到过为止。<br/>
  桌面 App 与 CLI 共用同一份本地配置和 SQLite 会话库；模型可以跑在 Ollama，也可以接任意 OpenAI 兼容服务。
</p>

<p align="center">
  <a href="https://github.com/sky-jiangcheng/opensay/releases"><img src="https://img.shields.io/github/v/release/sky-jiangcheng/opensay?color=6366f1" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Platforms-macOS%20%7C%20Windows%20%7C%20Linux-111827" alt="macOS | Windows | Linux" />
  <img src="https://img.shields.io/badge/Storage-Local%20SQLite%20%2B%20Ollama-003B57" alt="Local SQLite + Ollama" />
  <img src="https://img.shields.io/badge/Stack-Rust%20%2B%20Tauri%20v2-DEA584" alt="Rust + Tauri v2" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-22c55e" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/PRs-welcome-brightgreen" alt="PRs welcome" />
</p>

<p align="center">
  <a href="#快速开始">快速开始</a> ·
  <a href="#核心能力">核心能力</a> ·
  <a href="#架构一眼">架构</a> ·
  <a href="#文档">文档</a> ·
  <a href="#路线图">路线图</a> ·
  <a href="#许可证">许可证</a>
</p>

---

## 为什么是 OpenSay？

大多数口语工具停在「看和听」，真正缺的是**被逼着说、被具体纠正、再说到过**的闭环。

| 今天的问题 | OpenSay 的做法 |
| :--- | :--- |
| 🗣️ **只输入不输出**：背单词、看范文，临场还是开不了口。 | **强制输出闭环**：每轮必须提交回答，未达标就进入纠错，直到达标或达到最大尝试次数。 |
| 🎯 **评分是黑盒**：只给一个总分，不知道错在哪、怎么改。 | **可解释打分**：语法 / 用词地道性 / 句式多样性 / 连贯性四维 rubric，带权重、评语与改进建议。 |
| 🔒 **数据默认上云**：练习记录、口音、API Key 都交给第三方。 | **本地优先**：默认 Ollama + SQLite；API Key 加密落盘；局域网同步只返回剥离密钥的只读快照。 |
| 🧩 **桌面和 CLI 各一套**：配置、会话、判定规则到处漂移。 | **一套内核**：业务规则只在 `core/`，桌面 App、CLI、评测 CLI 共用同一份实现与配置。 |

---

## 三个入口，一套内核

| 入口 | 适合 | 能做什么 |
| :--- | :--- | :--- |
| **桌面 App** | 日常练习 | 对话 / 轨迹双视图、四维评分卡、会话搜索与置顶、错题本、自由对话、TTS 朗读、语音输入、局域网只读同步。 |
| **CLI** | 键盘流 / 远程环境 | 全屏 TUI 与轻量行模式，`/sessions` `/restore` `/review` `/trail` `/chat` 等会话命令，与桌面共用配置。 |
| **评测 CLI** | 模型选型 / 回归 | 金标集回放、均分与方差报告、期望判定、CI 退出码。 |

---

## 界面一览

| 练习与四维评分卡 | 模型与语音设置 |
| :---: | :---: |
| <img src="docs/assets/practice.png" alt="练习界面与四维评分卡" width="420" /> | <img src="docs/assets/settings.png" alt="模型与语音设置" width="420" /> |

> 深色、低干扰的桌面界面；评分卡直接给出每个维度的分数、权重与修改建议。

---

## 快速开始

### 方式 A：下载桌面安装包（推荐）

前往 [GitHub Releases](https://github.com/sky-jiangcheng/opensay/releases) 下载对应平台安装包：

| 平台 | 安装包 |
| :--- | :--- |
| macOS（Apple Silicon / Intel） | `*.dmg`（universal） |
| Windows | `*.msi` 或 `*-setup.exe` |
| Linux | `*.AppImage` 或 `*.deb` |

安装包默认未签名：macOS 首次打开需右键「打开」或执行 `xattr -cr /Applications/OpenSay.app`；Windows SmartScreen 选择「更多信息 → 仍要运行」；Linux AppImage 先 `chmod +x`。

### 方式 B：安装 CLI

```bash
./scripts/install-cli.sh              # 安装到 ~/.local/bin
opensay                               # 首次运行引导配置 provider
opensay --topic "Describe your weekend"
opensay --no-tui                      # 轻量行模式（管道 / CI 自动使用）
./scripts/install-cli.sh --uninstall  # 卸载
```

### 方式 C：从源码构建

需要 Rust stable、Node.js 20+；macOS 需 Xcode 命令行工具，Linux 需 webkit2gtk 等系统库。

```bash
./scripts/build-desktop.sh --check    # 检查依赖
./scripts/build-desktop.sh            # 构建 + 打包，产物在 src-tauri/target/release/bundle/
./scripts/build-desktop.sh --no-bundle # 只编译不打包
```

桌面端与 CLI 共用 `~/.config/opensay/config.json`：任一端保存后，另一端下次启动即生效。开发与测试命令见 [DEVELOPMENT.md](docs/DEVELOPMENT.md)。

---

## 一次练习的闭环

```mermaid
flowchart LR
    T["设定话题"] --> A["开口回答 / 语音输入"]
    A --> S["模型四维打分"]
    S -->|"未达标"| C["看评语 · 修改后重答"]
    C --> S
    S -->|"达标"| N["进入下一轮"]
    N --> A
```

状态机只有四个状态：`idle → awaiting_score → needs_correction / turn_complete`。每次提交计一次尝试，达到最大次数仍未达标会「按最佳努力放行」，避免卡死。完整规则见 [FEATURES.md](docs/FEATURES.md#状态机)。

---

## 核心能力

| 能力 | 说明 | 状态 |
| :--- | :--- | :--- |
| **练习闭环** | 话题 → 回答 → 打分 → 纠错 / 下一轮，状态机可恢复、可回放。 | ✅ |
| **可解释评分** | 四维 rubric、权重、逐项评语、达标线；判定分为自动放行 / 达标确认 / 需要修改。 | ✅ |
| **会话管理** | 搜索、筛选、排序、置顶、重命名、删除、Markdown / JSON 导出。 | ✅ |
| **错题本** | 聚合低于达标线的轮次，一键回到原会话重练。 | ✅ |
| **自由对话** | 只聊天、不打分、不推进状态机，适合热身或即兴表达。 | ✅ |
| **语音朗读（TTS）** | `browser` 零配置；`openai` / `azure` 走 `/audio/speech`。 | ✅（`edge` 待实现） |
| **语音输入（ASR）** | `browser` 在 WebView 内识别；`http` 录音后调 `/audio/transcriptions`，文本回填输入框。 | ✅ |
| **局域网同步** | 手动开启只读服务，6 位配对码 + 仅私有地址，返回剥离密钥的配置快照。 | ✅ |
| **模型评测** | 金标集回归、方差与通过率报告，支持桩 / 回放 / 真实模型。 | ✅ |

模型可本地可三方：打分与对话可以分开配置，例如「打分用 DeepSeek，对话用本地 Ollama」。详见 [CONFIGURATION.md](docs/CONFIGURATION.md)。

---

## 架构一眼

```mermaid
flowchart TB
    UI["桌面 App<br/>Tauri v2 + TypeScript"] --> CMD["Tauri commands<br/>薄壳转发"]
    CLI["CLI<br/>TUI + 行模式"] --> SVC["app::CoachService"]
    CMD --> SVC
    SVC --> ACT["CoachActor<br/>mpsc 串行 · 状态唯一所有者"]
    ACT --> CORE["opensay-core<br/>状态机 / 打分 / 配置契约"]
    SVC --> MODEL["opensay-model<br/>OpenAI 兼容 + SSE + 重试"]
    SVC --> STORE["opensay-store<br/>SQLite 持久化"]
```

**设计原则：业务规则只有一份。** Rust core 是唯一实现，Tauri 只做转发，前端镜像只保证类型与时序一致；任何规则改动都必须落在 `core/`。

```text
opensay/
├── core/        # 纯 Rust：配置 / 打分 / 状态机 / ASR·TTS 端口
├── model/       # OpenAI 兼容客户端：非流式、流式、TTS / ASR、重试
├── store/       # SQLite：sessions / turns / messages / scores
├── app/         # CoachActor + CoachService：串行状态与落库编排
├── eval/        # 金标集回归 CLI
├── cli/         # opensay TUI / 行模式
├── src-tauri/   # Tauri v2 接入层 + 局域网只读服务
├── frontend/    # 桌面 UI：TS 类型镜像、评分卡、语音
├── examples/    # 配置 / 金标集 / 多模型清单示例
├── docs/        # 架构、配置、功能、开发文档
└── scripts/     # 安装、构建、对齐检查、Phase 0 实测
```

更完整的分层、ADR、数据模型与并发设计见 [ARCHITECTURE.md](docs/ARCHITECTURE.md)。

---

## 文档

| 文档 | 内容 | English |
| :--- | :--- | :--- |
| [QUICKSTART.md](docs/QUICKSTART.md) | 安装、首次配置、桌面 / CLI 用法、常见问题 | [QUICKSTART.en.md](docs/QUICKSTART.en.md) |
| [CONFIGURATION.md](docs/CONFIGURATION.md) | 配置契约、供应商预设、双模型、密钥、TTS / ASR | [CONFIGURATION.en.md](docs/CONFIGURATION.en.md) |
| [FEATURES.md](docs/FEATURES.md) | 练习闭环、状态机、会话 / 错题本、语音、局域网、命令表 | [FEATURES.en.md](docs/FEATURES.en.md) |
| [DEVELOPMENT.md](docs/DEVELOPMENT.md) | 目录结构、测试矩阵、金标回归、发版流程 | [DEVELOPMENT.en.md](docs/DEVELOPMENT.en.md) |
| [ARCHITECTURE.md](docs/ARCHITECTURE.md) | 分层、ADR、数据模型、Actor 并发、迁移记录 | [ARCHITECTURE.en.md](docs/ARCHITECTURE.en.md) |
| [PHASE0-MEASUREMENT.md](docs/PHASE0-MEASUREMENT.md) | 多模型打分稳定性实测方法与决策标准 | [PHASE0-MEASUREMENT.en.md](docs/PHASE0-MEASUREMENT.en.md) |

---

## 开发与验证

```bash
cd core && cargo test --offline        # 73：配置 / 状态机 / 打分 / 密钥
cd model && cargo test --offline       # 34：重试 / 流式 / TTS / ASR / 真实 HTTP
cd store && cargo test --offline       # 21：落库 / 恢复 / 搜索 / 错题本
cd app && cargo test --offline         # 22：Actor 串行 / 回滚
cd eval && cargo test --offline        #  9：统计量 / 方差 / 判定
cd cli && cargo test --offline         # 12：命令解析 / 渲染
cd src-tauri && cargo test             #  9：局域网单元 + 端到端
node scripts/check-parity.mjs          # CLI / App 功能对齐（15 项）
```

前端类型检查与构建：

```bash
npm --prefix frontend run check
npm --prefix frontend run build
```

发版只需更新 `src-tauri/tauri.conf.json` 的版本并推送 `v*` tag，[release.yml](.github/workflows/release.yml) 会在三个平台并行构建并创建 GitHub Release。完整说明见 [DEVELOPMENT.md](docs/DEVELOPMENT.md#6-发版)。

---

## 路线图

| 阶段 | 内容 | 状态 |
| :--- | :--- | :--- |
| Phase 0 | 多模型打分实测与决策标准 | ✅ |
| Phase 1 | 配置契约、打分解析、练习状态机 | ✅ |
| Phase 2 | TTS 朗读（browser / openai / azure） | ✅ |
| Phase 2.5 | 语音输入（browser / http ASR） | ✅ |
| Phase 3 | 局域网只读配置同步 + 配对码 | ✅ |
| 后续 | Edge TTS、iOS 客户端、系统钥匙串、前端测试运行器 | ⏳ |

---

## 已知边界

- 安装包默认未签名；正式分发前需配置 macOS 签名 / 公证与 Windows 代码签名。
- 密钥当前是带主密钥的流混淆，防止明文泄露但不提供完整性保护；生产环境应把主密钥放进系统钥匙串。
- 浏览器语音识别取决于 WebView 是否实现 SpeechRecognition；不支持时改用 `http` ASR。
- 模型调用需要可用的 OpenAI 兼容端点；集成测试使用本地假服务，不依赖外网。

---

## 参与贡献

- 如果 OpenSay 对你有帮助，欢迎点一个 **Star**，或分享给正在练口语的朋友。
- 遇到问题请开 Issue；提交 PR 前建议跑一遍 `cargo test` 与 `node scripts/check-parity.mjs`。
- 贡献代码即表示同意以 MIT 许可发布。

---

## 许可证

OpenSay 以 [MIT License](LICENSE) 发布。简单说：

| 你可以 | 你需要 | 你不必 |
| :--- | :--- | :--- |
| 商用、修改、分发、私有部署、再授权 | 保留版权声明与 MIT 许可文本 | 公开修改后的源码 |
| 个人或团队内部使用 | 在分发副本中附上许可证 | 提供担保或技术支持 |

- **公司内部培训、商业产品集成**都可以免费使用。
- **二次开发可以闭源**，只要保留原始版权与许可声明。
- 第三方依赖分别遵循各自许可证；完整条款以 [LICENSE](LICENSE) 为准。

Copyright © 2026 OpenSay contributors.

---

<p align="center">
  品牌规范见 <a href="brand/BRAND.md">brand/BRAND.md</a> · 架构决策见 <a href="docs/ARCHITECTURE.md">docs/ARCHITECTURE.md</a> · 许可证 <a href="LICENSE">MIT</a>
</p>
