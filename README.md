# 开口 OpenSay · AI 表达陪练（Phase 1 核心）

> 品牌定义见 [`brand/BRAND.md`](brand/BRAND.md)，图标见 [`brand/opensay-icon.svg`](brand/opensay-icon.svg)，架构设计见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)。

英语 / 雅思口语表达陪练桌面端。本仓库是路线图 **Phase 1** 的落地代码：配置契约 + 打分解析 + 练习状态机。

> 语音输入已接通：默认在 WebView 内识别，也可切 HTTP ASR；识别文本回填输入框，仍走原有提交与状态机。

## 目录结构

```
opensay/
├── config.schema.json        # 权威配置契约（JSON Schema 2020-12）
├── core/                     # 纯 Rust 核心，无 GUI / 网络依赖
│   ├── src/
│   │   ├── config.rs         # 配置类型 / 校验 / 密钥混淆 / 端点解析
│   │   ├── providers.rs      # 供应商预设（本地 + 三方）
│   │   ├── prompt.rs         # 打分与对话的提示词构建
│   │   ├── scoring.rs        # 模型打分解析 + 判定
│   │   ├── state.rs          # 练习状态机
│   │   ├── tts.rs            # TTS 请求与引擎端口
│   │   └── lib.rs
│   └── tests/integration.rs
├── model/                    # OpenAI 兼容客户端（reqwest + SSE）
│   ├── src/
│   │   ├── client.rs         # score（非流式） / chat_stream（流式/降级）
│   │   ├── request.rs        # DTO 与 URL 规整
│   │   ├── sse.rs            # SSE 增量解析
│   │   ├── retry.rs          # 退避重试
│   │   ├── tts.rs           # 三方 TTS 引擎（/audio/speech）
│   │   └── error.rs          # 可重试 / 不可重试分类
│   └── tests/http.rs         # 本地假服务，验证真实请求链路
├── store/                    # SQLite 持久化适配器
│   ├── src/sqlite.rs         # sessions / turns / messages / scores
│   └── tests/sqlite.rs       # 落库、恢复、错题本
├── app/                      # Actor：练习状态的唯一所有者
│   ├── src/actor.rs          # CoachActor + CoachHandle（mpsc 串行）
│   └── tests/actor.rs        # 串行、恢复、阈值更新
├── eval/                     # 金标集回归 CLI
│   ├── src/{dataset,scorer,runner,report}.rs
│   └── tests/eval.rs         # 统计量、方差、期望判定
├── examples/
│   ├── config.example.json   # 本地 Ollama 示例（provider 预设）
│   ├── config.deepseek.example.json  # 第三方模型示例
│   ├── goldset.example.json  # 金标集
│   └── model-matrix.example.json     # 多模型实测清单
├── scripts/
│   └── measure_scoring.py    # 多模型打分实测，产出对比报告
├── docs/
│   ├── ARCHITECTURE.md       # 架构与迁移计划
│   └── PHASE0-MEASUREMENT.md # 打分稳定性实测方法与决策标准
├── src-tauri/                # Tauri v2 接入层（薄壳，不含业务规则）
│   └── src/{main,lib,commands}.rs
└── frontend/                 # 前端 TS 镜像（类型 / 校验 / 状态机）
    └── src/
        ├── types/{config,tts}.ts
        ├── config/schema.ts
        ├── state/{scoring,machine}.ts
        └── tts/browser.ts     # Web Speech API 朗读
```

**设计原则：业务规则只有一份。** Rust core 是唯一实现，Tauri 只做转发，前端镜像保证类型与时序一致；任何规则改动都必须落在 `core/`。

## 安装与运行

### CLI（opencode 风格全屏 TUI）

```bash
./scripts/install-cli.sh              # 一键安装到 ~/.local/bin
opensay                               # 首次运行引导配置三方 provider
opensay --topic "Describe your weekend"
opensay --no-tui                      # 轻量行模式（管道/CI 自动使用）
./scripts/install-cli.sh --uninstall  # 卸载
```

- TTY 下默认全屏 TUI：Enter 提交、↑↓/PgUp/PgDn 滚动、Esc 退出；支持 `/sessions` `/restore` `/topic` `/pin` `/rename` `/delete` `/export` `/review` `/trail` `/pick` `/chat` 等会话命令。
- 对话式配置：选供应商（内置 8 家预设）→ 填模型名与 API Key → 加密落盘到 `~/.config/opensay/config.json`。主密钥自动生成并保存到 `~/.config/opensay/master.key`（权限 600），也可用 `OPENSAY_MASTER_KEY` 覆盖。
- 轻量模式命令：`/quit` `/sessions` `/topic` `/restore` `/pin` `/unpin` `/rename` `/delete` `/export` `/chat` `/review` `/trail` `/pick` `/configure` `/config` `/help`。`/sessions` 支持关键词以及 `--pinned` / `--low` / `--recent` / `--sort` / `--limit`；`/review` 是错题本，`/chat` 进入自由对话。

### 桌面 App（Tauri v2 · macOS / Windows / Linux）

```bash
./scripts/build-desktop.sh --check    # 检查依赖
./scripts/build-desktop.sh            # 构建 + 打包，产物在 src-tauri/target/release/bundle/
./scripts/build-desktop.sh --no-bundle # 只编译不打包
```

脚本会自动安装 tauri-cli（首次）与前端依赖。macOS 需 Xcode 命令行工具；Linux 需 webkit2gtk 等系统库（脚本内有提示）。若 macOS 上 tauri 的 dmg 脚本与新版 hdiutil 不兼容，脚本会自动回退到 hdiutil 生成 dmg。

### 发版（GitHub Releases）

```bash
# 1. 更新 src-tauri/tauri.conf.json 的 version
# 2. 提交后打 tag 并推送
git tag v0.1.0
git push origin v0.1.0
```

推送 `v*` tag 后，[release.yml](.github/workflows/release.yml) 会在 macOS / Windows / Linux 上并行构建，自动创建 GitHub Release，并把 dmg、msi / setup.exe、AppImage / deb 挂到 Release 的 Assets，下载链接即发布页中的安装包列表。也可以在 Actions 页面手动触发 `Release` 工作流并填写 tag。

安装包默认未签名：macOS 首次打开需右键「打开」或执行 `xattr -cr`；Windows SmartScreen 需选择「仍要运行」；Linux AppImage 需 `chmod +x`。如需 macOS 签名/公证，在仓库 Secrets 配置 Apple 证书与账号信息，并在 workflow 构建步骤中启用对应环境变量。

界面为经典对话布局，视觉参考 Agnes Code 的取向：深色低饱和、弱化边框，靠留白与层级建立结构。

- **左侧栏**：品牌与版本、新对话（⌘T）、对话记录 / 练习轨迹 / 模型设置三个入口；会话按「今天 / 昨天 / 日期」分组，底部是使用者信息与当前数据边界提示。
- **顶部**：当前话题 + 副标题（第几轮、达标线、模型、会话 id），右侧可在「对话 / 轨迹」两个视图间切换，并显示当前状态。
- **对话视图**：用户气泡右对齐；老师消息带四维评分卡——总分、判定标签（自动放行 / 达标确认 / 需要修改）、与达标线的差距、每个维度的分数与权重、进度条与逐项评语、改进建议；消息下方是复制、朗读与时间。
- **轨迹视图**：按序号列出每一步动作（开始会话、提交回答、模型打分、进入下一轮）、状态与得分，达标与否用颜色区分。
- **输入区**：上方是本轮目标条（用英文作答、达标线、评分维度、已尝试次数）；输入框下方是话题模板、**陪练 / 自由对话** 模式切换、当前模型、自动朗读与发送。自由对话模式只聊天、不打分、不推进状态机。

**桌面端与 CLI 共用同一份配置**（`~/.config/opensay/config.json`）：桌面端保存后立即落盘，CLI 下次启动即生效；反之亦然。API Key 加密后存盘，主密钥放在 `master.key`，进程启动时自动读取，无需手动 export。设置弹窗里 API Key 留空表示沿用原有密钥，不会被清掉。

## 常见问题

| 现象 | 原因与处理 |
|---|---|
| `HTTP 401: Token not provided` | 请求没带上 Authorization 头：API Key 没填、没保存成功，或主密钥与密文不匹配。重新在设置里填一次 API Key 即可（会重新加密落盘）。 |
| `HTTP 401` 且 Key 明明填了 | 确认 `~/.config/opensay/master.key` 存在且权限 600；删除该文件后重新配置会让主密钥重新生成。 |
| 换了服务返回 404 | 检查 `base_url` 是否以 `/v1` 结尾、模型名与服务商控制台一致。 |

## 快速验证

```bash
cd core  && cargo test --offline   # 73 个测试：68 单元 + 5 集成（含主密钥熵源/0600/配对码/状态机回滚）
cd model && cargo test --offline   # 34 个测试：23 单元 + 11 集成（含重试、流式降级、TTS/ASR、连接池、真实 HTTP 往返）
cd store && cargo test --offline   # 21 个测试：落库 / 恢复 / 搜索 / 排序 / 置顶 / 错题本筛选
cd app   && cargo test --offline   # 22 个测试：Actor 串行、会话管理、错题本、失败撤销、落库回滚
cd eval  && cargo test --offline   #  9 个测试：统计量、方差识别、期望判定
cd cli   && cargo test --offline   # 12 个测试：会话命令解析、列表/历史/轨迹渲染
cd src-tauri && cargo test       #  9 个测试：3 单元 + 6 局域网端到端（健康检查/配对码/快照/热更新/启停）
node scripts/check-parity.mjs      # CLI / App 功能对齐检查（15 项能力，三端覆盖）
```

## 模型接入（双模型 + 供应商预设）

一轮练习是**两次模型调用**，配置里可以分开指定。**模型可以是本地的，也可以是第三方**——
只需选供应商预设，或直接填 OpenAI 兼容端点。

```jsonc
"model": {
  "provider": "ollama",             // 供应商：ollama/deepseek/openai/azure/moonshot/zhipu/dashscope/custom
  "model_id": "qwen2.5:7b",         // 打分：小模型、低温、求稳
  "temperature": 0.3,
  "chat": {                         // 对话：可覆盖任意字段，未写的继承顶层
    "model_id": "qwen2.5:14b",
    "temperature": 0.7
  }
}
```

第三方模型示例（直接可用）：[`examples/config.deepseek.example.json`](examples/config.deepseek.example.json)

### 供应商预设

`provider` 提供**确定**的默认值，显式字段永远优先：

| provider | 默认 base_url | 需要 API Key | 流式 |
|---|---|---|---|
| `ollama` | `http://127.0.0.1:11434/v1` | 否 | 是 |
| `deepseek` | `https://api.deepseek.com/v1` | 是 | 是 |
| `openai` | `https://api.openai.com/v1` | 是 | 是 |
| `moonshot` | `https://api.moonshot.cn/v1` | 是 | 是 |
| `zhipu` | `https://open.bigmodel.cn/api/paas/v4` | 是 | 是 |
| `dashscope` | `https://dashscope.aliyuncs.com/compatible-mode/v1` | 是 | 是 |
| `azure` | 无（需自填 deployment 路径） | 是 | 是 |
| `custom` | 无（任意 OpenAI 兼容服务） | 否 | 是 |

要点：

- **只填确定信息**：默认端点、鉴权要求、流式能力；不确定的（如 Azure 部署路径）不猜，交给显式覆盖；
- **校验前置**：`provider` 要求 API Key 但没填，会直接在 `Config::validate()` 阶段报错，不会等到运行时才失败；
- **流式降级**：供应商不支持流式时（`streaming: false`），对话自动退化为一次普通请求，前端照常拿到全文，不报错；
- **可独立覆盖**：`chat` 里可以单独换供应商，实现「打分用远端、对话用本地」或反之。

- `model.scoring_endpoint()`：打分端点，顶层字段优先、供应商预设兜底；
- `model.chat_endpoint()`：对话端点，`chat` 覆盖优先、缺失回落。


## 供应商预设（三方模型）

**默认是本地模型**（provider `ollama`），但三方模型只改配置、不改代码：

```jsonc
"model": {
  "provider": "ollama",          // 本地 Ollama（默认）
  "model_id": "qwen2.5:7b",

  "chat": {                          // 对话也可用本地
    "provider": "ollama",
    "model_id": "qwen2.5:14b",
    "temperature": 0.7
  }
}
```

想改成第三方，把 `provider` 换成供应商即可——`base_url`、鉴权要求、流式能力都由预设提供，
**不需要改代码**：

```jsonc
"model": {
  "provider": "deepseek",            // 三方 DeepSeek
  "model_id": "deepseek-chat",
  "temperature": 0.3,
  "chat": {
    "provider": "ollama",           // 对话仍用本地 Ollama
    "model_id": "qwen2.5:14b",
    "temperature": 0.7
  }
}
```

供应商预设覆盖**本地和三方**，清单见 README 供应商表。规则：

- 只填**确定**的信息：默认端点、是否需 Key、能否流式；不确定的不猜；
- 显式配置**永远优先**于预设；
- 供应商要求 Key 但没填，`Config::validate()` 阶段即报错，不等到运行时。

主密钥目前从环境变量 `OPENSAY_MASTER_KEY` 读取（开发期过渡），生产环境应换成系统钥匙串。

## 配置契约

字段定义以 [`config.schema.json`](config.schema.json) 为准，示例见 [`examples/config.example.json`](examples/config.example.json)。

| 字段 | 说明 |
|---|---|
| `version` | SemVer；读取方遇到更高主版本拒绝加载 |
| `app.persona` | `encouraging` 鼓励型 / `strict` 严谨纠错 |
| `model.source` | `local`(Ollama) / `remote` / `third-party` |
| `model.provider` | 供应商预设；留空则按 `source` 推断 |
| `model.base_url` | OpenAI 兼容接口地址；留空则取供应商预设（`custom`/`azure` 必须填写） |
| `model.api_key` | **只存密文**，导出给 iOS 时被剥离 |
| `model.temperature` | 打分类建议固定低温度 |
| `correction.rubric` | 评分维度与权重，权重和须为 1.0（容差 0.01） |
| `correction.thresholds` | `confirm_score` ≤ `auto_pass_score` |
| `persistence.db_path` | SQLite 路径 |

校验入口：`Config::validate()`（Rust）与 `validateConfig()`（TS），规则一一对应。

### 密钥处理

- `Secret` 的 `Debug` 输出 `Secret(<redacted>)`，不会泄露。
- 落盘与 `to_client_snapshot()` 都只写密文；快照额外剥掉 `api_key` 字段。
- 加密是带主密钥的流混淆，用于防明文泄露；**生产环境应把主密钥放进 macOS Keychain / Windows Credential Manager**，不要硬编码。
- 主密钥由操作系统随机源生成（`getrandom`，不可预测），不再用「时间戳 + PID」这类可推算的熵；OS 随机源不可用时才回退。
- `master.key` 与含 API Key 密文的 `config.json` 都以 0600 落盘（仅属主可读写），权限口径一致。

## 持久化

SQLite 仓储（`opensay-store`）实现 `opensay_core::SessionRepo` 端口，四张表：

| 表 | 作用 |
|---|---|
| `sessions` | 一次连续练习，记录 `topic` 与 `config_version` |
| `turns` | 一轮练习，保存 `state` / `attempts`（恢复依据） |
| `messages` | 用户与 AI 的消息 |
| `scores` | 每次打分，**只追加不覆盖** |

三条设计约束：

1. **一次打分 = 一条不可变记录**。错题本 = 查 `total < 阈值`，A/B = 按 `model_id` 分组；
2. **状态可恢复**。应用重启后 `restore_session` 从 `turns` + 最新 `scores` 重建状态机；
3. **配置版本可追溯**。`config_version` 记在 session 上，旧记录不会因改配置而失真；
4. **状态机与数据库一致**。`apply_score` 先推进状态机再落库；若落库失败（如 SQLite 异常），状态机与上下文一并回滚——对调用方而言这次打分等于没有发生过，该轮仍可重新打分推进。

数据库路径取 `persistence.db_path`（`~` 自动展开）；打不开时回退内存库，保证应用仍能启动。

## 错误与重试

所有命令统一返回线格式：

```json
{ "code": "network", "message": "请求超时", "retryable": true }
```

- `code` 取值：`config` / `storage` / `state` / `scoring` / `network` / `model` / `internal`；
- `retryable` 决定 UI 是否显示「重试」；
- **退避重试**：网络 / 超时 / 5xx / 429 / 打分格式错误，按 150ms → 300ms → 600ms 重试，默认 3 次；
- **立即失败**：401、参数错误、响应缺字段——重试只会浪费额度。

实现分布：`opensay-core::CoachError`（统一错误 + `is_retryable`）、`opensay-model::score_with_retry`（退避）。

**流式对话的超时语义**：连接/空闲（读）超时设在客户端级；非流式请求另套 `timeout_secs` 总时长，流式请求不再受总时长约束——长回复不会被整体时长截断，只有模型长时间不吐字（空闲 60s）才判超时。

日志走 `tracing`，`RUST_LOG` 可控，默认 `opensay=info,warn`。

## 状态机

```
           SubmitAnswer                ApplyScore(pass)
  Idle ─────────────────▶ AwaitingScore ─────────────────▶ TurnComplete
   ▲                          │                                 │
   │                          │ ApplyScore(fail)                │ NextTurn
   │                          ▼                                 │
   │                    NeedsCorrection ──────SubmitAnswer──────┘
   │                          │
   └──────── Reset ───────────┘
```

规则：

1. `Idle → SubmitAnswer → AwaitingScore`，首次提交计 `attempts = 1`。
2. `ApplyScore` 按 `total` 判定：≥ `auto_pass_score` 自动放行；≥ `confirm_score` 确认通过；否则进入 `NeedsCorrection`。
3. `NeedsCorrection` 下可再次 `SubmitAnswer`，`attempts += 1`。
4. `attempts >= max_attempts` 且仍未达标时，**按最佳努力放行到 `TurnComplete`**，避免用户卡死——注意这是「放行」不是「通过」。
5. 每次转移都记录 `Transition`（含 seq / 方向 / 分数 / 判定 / 说明），可直接驱动 UI 动画与调试回放。

## 接入 Tauri

```bash
cd src-tauri
cargo tauri dev      # 需要先有 frontend/dist（npm run build）
```

前端通过 `invoke` 调用命令：

| 命令 | 作用 |
|---|---|
| `get_config` / `save_config` | 读写内存配置（保存前自动校验） |
| `validate_config` | 仅校验，返回错误列表 |
| `save_config_file` / `load_config_file` | 落盘 / 从盘加载并重置状态机 |
| `get_snapshot` | 取当前状态机快照 |
| `submit_answer` | 提交回答 |
| `apply_score` | 应用结构化打分结果 |
| `apply_raw_score` | 传入模型原始输出，内部按 rubric 解析 |
| **`score_answer`** | **完整链路：组装 Prompt → 调模型 → 解析 → 应用到状态机** |
| **`chat_stream`** | **流式对话，逐 token 发 `opensay://token` 事件** |
| `next_turn` / `reset_practice` | 下一轮 / 重置 |
| **`start_session`** | **新建会话并清空状态机** |
| **`restore_session`** | **从库恢复某会话最新一轮** |
| **`list_sessions` / `search_sessions`** | **会话列表 / 按话题搜索；`sort` 支持 `recent` / `oldest` / `topic`，`filter` 支持 `all` / `pinned` / `low_score` / `recent`（7 天），置顶优先** |
| `set_session_pinned` | 置顶 / 取消置顶 |
| `rename_session` / `delete_session` | 重命名 / 删除会话 |
| `export_session` | 导出 Markdown / JSON |
| **`low_score_turns`** | **错题本：低于阈值的轮次** |

`AppState` 只托管 `Mutex<Config>`、无锁复用的 `OpenAiClient` 与 `CoachHandle`。练习状态机与仓储由 `CoachActor` 独占，所有状态命令走同一条 mpsc 队列串行执行；模型调用在 Actor 之外完成，不会占住串行通道。

## 金标回归

`opensay-eval` 是脱离 UI 的评测 CLI，回答「改了 Prompt / 换了模型之后，打分还稳不稳」。

```bash
cd eval

# 确定性桩：无需模型与网络，CI 冒烟
cargo run --offline -- --gold ../examples/goldset.example.json --stub

# 固定回放：验证方差与判定逻辑
cargo run --offline -- --gold ../examples/goldset.example.json --fixture fixtures.json

# 真实模型
cargo run --offline -- --gold ../examples/goldset.example.json --config config.json --json-out report.json
```

报告给出每条用例的均值、标准差、区间、判定，以及通过率与最大标准差：

```
ID                   均值      标准差         区间  判定(最近)           结果
hometown-weak      70.0     0.00      70-70  needs_correction ✓
hometown-strong    78.0     0.00      78-78  needs_correction ✗
                  └─ 均分 78.0 偏离期望 90（容差 ±8）；判定不一致，期望 auto_passed
```

判定规则：

- 给了 `expect_total`：均分偏差需在 `tolerance` 内；
- 给了 `expect_verdict`：多数判定需一致；
- 标准差超过 `--stability`：判为不稳定。

退出码：`0` 通过、`1` 未通过、`2` 参数/IO 错误，可直接接 CI。

### 多模型对比（Phase 0 实测）

在写 UI 之前，先回答「本地 7B 打分能不能用」：

```bash
python3 scripts/measure_scoring.py \
  --matrix examples/model-matrix.example.json \
  --out out/phase0
```

脚本对每个候选模型跑同一份金标集，产出 `REPORT.md`（对比表 + 结论）。决策标准见 [docs/PHASE0-MEASUREMENT.md](docs/PHASE0-MEASUREMENT.md)：

- 标准差 ≤ 3 且通过率 ≥ 90% → 本地可用；
- 3–5 且 ≥ 80% → 本地可用，但需固定低温 + few-shot；
- 否则 → 打分切远端，本地只做对话（改配置即可，无需改代码）。

## TTS（Phase 2）

让 AI 回复能被朗读。三种引擎，配置里选，**不需要改代码**：

| 引擎 | 实现位置 | 成本 | 状态 |
|---|---|---|---|
| `browser` | 前端 WebView，`frontend/src/tts/browser.ts` | 零配置 | ✅ 可用 |
| `openai` / `azure` | Rust 侧，`model/src/tts.rs` | 按 token 计 | ✅ 可用 |
| `edge` | 需要 WebSocket 客户端（tungstenite） | 免费 | ⏳ 待实现 |

```jsonc
"tts": {
  "engine": "browser",   // 或 "openai" / "azure"
  "enabled": true,
  "voice": null,
  "rate": 1.0,
  "pitch": 1.0
}
```

### 引擎分流

- **`browser`**：Rust 侧只做参数校验，然后把请求以 `opensay://tts` 事件推给前端，
  由 `SpeechSynthesis` 合成。适合零成本起步；
- **`openai` / `azure`**：Rust 侧调用 `/audio/speech`，合成出的音频以 `opensay://tts-audio`
  事件（base64）推给前端播放。音色、语速直接透传；
- **`edge`**：当前返回明确错误 `引擎 Edge 暂不支持服务端合成`，避免半截实现。

### 前端接线

```ts
import { createBrowserTts } from './tts/browser';

const tts = createBrowserTts(config.app.language);
tts.listen();                       // 监听 opensay://tts
// 纠错卡片上的「喇叭」按钮：
await invoke('tts_speak', { text: 'Your corrected sentence.' });
```

### 说明

- 朗读前会自动 `cancel()` 上一句，避免叠加；
- `tts_speak` 复用**对话端点**的地址与密钥——同一家供应商的 TTS 与对话通常共用一套凭证；
- 三方 TTS 与 ASR 引擎共用一个进程级阻塞客户端（连接池只建一次），重复朗读/识别可复用连接，超时按请求设置；
- 文本为空或语速/音高越界，在进入引擎前就被 `TtsRequest::validate()` 拦下。

## ASR（Phase 2.5）

把「说」接到原有链路，状态机不感知语音：

| 引擎 | 实现位置 | 说明 |
|---|---|---|
| `browser` | `frontend/src/asr/browser.ts` | WebView 内 SpeechRecognition，零配置 |
| `http` / `custom` | `frontend/src/asr/recorder.ts` + `model/src/asr.rs` | 录一段音频，Rust 调 `/audio/transcriptions` |

```jsonc
"asr": {
  "engine": "browser",       // 或 "http" / "custom"
  "enabled": true,
  "language": null,          // 不填则跟随 app.language
  "base_url": null,          // http / custom 必填
  "model_id": "whisper-1",
  "api_key": null            // 留空复用对话端点密钥
}
```

识别结果只**回填输入框**，用户确认后照常发送；`submit_answer`、打分与纠错链路完全不变。
浏览器引擎依赖 WebView 是否实现 SpeechRecognition，不支持时改用 `http` 引擎。

## 局域网同步（Phase 3）

设置弹窗底部可手动开启只读服务。开启后显示 `http://<局域网IP>:<端口>` 与 6 位配对码：

```bash
curl "http://192.168.1.10:54321/health"
curl "http://192.168.1.10:54321/snapshot?code=123456"   # to_client_snapshot()，已剥离密钥
```

- 默认关闭，每次启动重新生成配对码；
- 仅接受私有地址（回环 / 10/8 / 172.16/12 / 192.168/16 / 链路本地 / IPv6 ULA）；
- 只有 `GET /snapshot?code=...` 返回配置，服务端不提供任何写接口。

## 下一步（对应架构迁移计划）

- ✅ **第 1 步：`ModelClient`** —— `model/` crate 已落地：`score` 非流式、`chat_stream` 流式。
- ✅ **第 2 步：`SessionRepo` + SQLite** —— `store/` crate 已落地：落库、恢复、错题本。
- ✅ **第 3 步：`Mutex` → Actor** —— `app/` crate 已落地：`CoachActor` 独占状态，mpsc 串行，落库失败自动回滚。
- ✅ **第 4 步：统一 `CoachError` + 重试 + tracing** —— 线格式错误、退避重试、结构化日志，均已接入。
- ✅ **第 5 步：`opensay-eval` CLI** —— 金标集回归、方差报告、CI 退出码。
- ✅ **配套：Phase 0 实测工具** —— 多模型对比脚本 + 决策标准文档。

路线图侧的后续：

- ✅ **Phase 2：TTS** —— `browser` / `openai` / `azure` 引擎已落地，`tts_speak` 命令与前端浏览器朗读已接通；`edge` 待 WebSocket 客户端。
- ✅ **Phase 2.5：语音输入** —— 麦克风按钮 + `语音→文本` 回填输入框，确认后走原有
  `submit_answer`；默认 `browser` 引擎在 WebView 内识别，`http` 引擎由 `asr_transcribe`
  调 `/audio/transcriptions`，状态机无需改动。
- ✅ **Phase 3：局域网同步** —— 设置里可手动开启只读服务：6 位配对码、仅接受私有地址、
  只返回 `to_client_snapshot()`（已剥离密钥），iOS 通过 `/snapshot?code=...` 拉取配置。

## 已知边界

- `src-tauri` 已通过 `cargo check`；完整运行仍需 `cargo tauri dev` 与前端产物。
- 模型调用需要可用的 OpenAI 兼容端点；`model/` 的集成测试用本地假服务，不依赖外网。
- 密钥混淆不提供完整性保护，仅防明文；主密钥当前读 `OPENSAY_MASTER_KEY` 环境变量，正式发布前接系统钥匙串。
- 前端未接测试运行器；`cargo test`（core + model）是当前的验收基线。
