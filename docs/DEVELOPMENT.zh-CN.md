# 开发与发布

> **简体中文** · [English](DEVELOPMENT.md)

面向贡献者：目录结构、测试矩阵、评测、发版与已知边界。

> 返回 [README](../README.zh-CN.md) · 架构见 [ARCHITECTURE.md](ARCHITECTURE.zh-CN.md)

---

## 1. 目录结构

```text
opensay/
├── config.schema.json          # 权威配置契约（JSON Schema 2020-12）
├── core/                       # 纯 Rust 核心，零 GUI / 网络依赖
│   ├── src/
│   │   ├── config.rs           # 配置类型 / 校验 / 密钥混淆 / 配对码
│   │   ├── providers.rs        # 供应商预设（本地 + 三方）
│   │   ├── prompt.rs           # 打分与对话提示词
│   │   ├── scoring.rs          # 打分解析 + 判定
│   │   ├── state.rs            # 练习状态机
│   │   ├── asr.rs / tts.rs     # 语音端口与请求
│   │   └── session.rs / export.rs
│   └── tests/integration.rs
├── model/                      # OpenAI 兼容客户端
│   ├── src/
│   │   ├── client.rs           # score（非流式） / chat_stream（流式/降级）
│   │   ├── request.rs          # DTO 与 URL 规整
│   │   ├── sse.rs              # SSE 增量解析
│   │   ├── retry.rs            # 退避重试
│   │   ├── tts.rs / asr.rs     # 三方 TTS / ASR
│   │   └── error.rs
│   └── tests/http.rs           # 本地假服务，验证真实请求链路
├── store/                      # SQLite 持久化适配器
│   ├── src/sqlite.rs           # sessions / turns / messages / scores
│   └── tests/sqlite.rs
├── app/                        # Actor：练习状态的唯一所有者
│   ├── src/actor.rs            # CoachActor + CoachHandle（mpsc 串行）
│   ├── src/service.rs          # CoachService：编排模型与 Actor
│   └── tests/
├── eval/                       # 金标集回归 CLI
│   ├── src/{dataset,scorer,runner,report}.rs
│   └── tests/eval.rs
├── cli/                        # opensay TUI / 行模式
│   └── src/commands.rs         # 斜杠命令解析 + 渲染 + 单元测试
├── src-tauri/                  # Tauri v2 接入层（薄壳）
│   ├── src/{main,lib,commands}.rs
│   ├── src/lan_server.rs       # 局域网只读服务
│   └── tests/lan_sync_e2e.rs   # 真实 TCP 端到端
├── frontend/                   # 桌面 UI
│   └── src/
│       ├── app.ts              # UI 与流程
│       ├── bridge.ts           # 命令 / 事件薄封装
│       ├── types/              # 配置与命令返回类型
│       ├── state/              # 评分与状态机镜像
│       ├── tts/browser.ts      # 浏览器朗读
│       └── asr/                # 浏览器识别 + MediaRecorder
├── examples/                   # 配置 / 金标集 / 多模型清单
├── scripts/                    # 安装、构建、对齐检查、Phase 0 实测
└── docs/                       # 架构、配置、功能、开发文档
```

**设计原则：业务规则只有一份。** Rust core 是唯一实现，Tauri 只做转发，前端镜像只保证类型与时序一致；任何规则改动都必须落在 `core/`。

---

## 2. 环境要求

- Rust stable（`rustup`）；
- Node.js 20+；
- Tauri 系统依赖：
  - macOS：Xcode 命令行工具；
  - Linux：`libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`、`librsvg2-dev`、`patchelf`、`xdg-utils`、`libssl-dev`；
  - Windows：WebView2（Win10+ 通常自带）。

---

## 3. 构建

```bash
# 桌面端
./scripts/build-desktop.sh --check
./scripts/build-desktop.sh
./scripts/build-desktop.sh --no-bundle

# CLI
cargo build --release -p opensay-cli
```

前端单独构建：

```bash
npm --prefix frontend ci
npm --prefix frontend run check   # tsc --noEmit
npm --prefix frontend run build   # vite build
```

**lock 文件必须用 npm 10 生成**（CI 的 Node 20 自带版本）。npm 11 会把其他平台的
esbuild 可选依赖写成 `"extraneous": true`，npm 10 读到这种条目会当普通依赖安装，
直接在 `npm ci` 阶段报 `EBADPLATFORM`：

```bash
npx --yes npm@10 install --package-lock-only   # 在 frontend/ 下执行
```

改依赖后别忘了同步更新 `frontend/package-lock.json`，否则 CI 与发版作业都会挂在
「Install frontend dependencies」这一步。

---

## 4. 测试矩阵

```bash
cd core  && cargo test --offline   # 73：68 单元 + 5 集成
cd model && cargo test --offline   # 34：23 单元 + 11 集成
cd store && cargo test --offline   # 21：落库 / 恢复 / 搜索 / 排序 / 错题本
cd app   && cargo test --offline   # 22：Actor 串行 / 会话管理 / 失败撤销 / 回滚
cd eval  && cargo test --offline   #  9：统计量 / 方差 / 期望判定
cd cli   && cargo test --offline   # 12：命令解析 / 列表 / 历史 / 轨迹渲染
cd src-tauri && cargo test         #  9：3 单元 + 6 局域网端到端
```

集成测试使用本地假服务 / 本地 TCP，不依赖外网。

### 三端功能对齐

```bash
node scripts/check-parity.mjs
```

检查 Tauri 命令注册表、前端 bridge 方法与 CLI 斜杠命令是否覆盖同一组能力。新增命令或能力时同步扩展 `scripts/check-parity.mjs` 的 `capabilities`，否则 CI 会失败。

---

## 5. 金标回归与模型选型

`opensay-eval` 回答「改了 Prompt / 换了模型之后，打分还稳不稳」。

```bash
cd eval

# 确定性桩：无需模型与网络，CI 冒烟
cargo run --offline -- --gold ../examples/goldset.example.json --stub

# 固定回放：验证方差与判定逻辑
cargo run --offline -- --gold ../examples/goldset.example.json --fixture fixtures.json

# 真实模型
cargo run --offline -- --gold ../examples/goldset.example.json --config config.json --json-out report.json
```

判定规则：

- `expect_total`：均分偏差需在 `tolerance` 内；
- `expect_verdict`：多数判定需一致；
- 标准差超过 `--stability`：判为不稳定。

退出码：`0` 通过、`1` 未通过、`2` 参数 / IO 错误，可直接接 CI。

### 多模型对比（Phase 0）

```bash
python3 scripts/measure_scoring.py \
  --matrix examples/model-matrix.example.json \
  --out out/phase0
```

对每个候选模型跑同一份金标集，产出 `REPORT.md`（对比表 + 结论）。决策标准见 [PHASE0-MEASUREMENT.md](PHASE0-MEASUREMENT.zh-CN.md)：

- 标准差 ≤ 3 且通过率 ≥ 90% → 本地可用；
- 3–5 且 ≥ 80% → 本地可用，但需固定低温 + few-shot；
- 否则 → 打分切远端，本地只做对话。

---

## 6. 发版

版本号唯一来源是 `src-tauri/tauri.conf.json`；tag 必须与之一致。

```bash
# 1. 更新 src-tauri/tauri.conf.json 的 version
# 2. 提交后打 tag 并推送
git tag v0.3.0
git push origin v0.3.0
```

推送 `v*` tag 后，[release.yml](../.github/workflows/release.yml) 会在 macOS / Windows / Linux 上并行：

1. 运行 `node scripts/check-parity.mjs`；
2. 校验 tag 与 `tauri.conf.json` 版本一致；
3. 构建前端与 Tauri 安装包；
4. 创建 GitHub Release 并上传 dmg、msi / setup.exe、AppImage / deb。

也可以在 Actions 页面手动触发 `Release` 工作流并填写 tag。

安装包默认未签名：

- macOS 首次打开需右键「打开」或 `xattr -cr`；
- Windows SmartScreen 选择「仍要运行」；
- Linux AppImage 需 `chmod +x`。

如需 macOS 签名 / 公证，在仓库 Secrets 配置 Apple 证书与账号信息，并在 workflow 构建步骤中启用对应环境变量。

---

## 7. 已知边界

- 安装包默认未签名；正式分发前需配置 macOS 签名 / 公证与 Windows 代码签名。
- 密钥混淆不提供完整性保护，仅防明文；主密钥当前从 `master.key` / `OPENSAY_MASTER_KEY` 读取，生产环境应接系统钥匙串。
- 浏览器 ASR / TTS 取决于 WebView 能力；不支持时分别回退到 HTTP 引擎。
- `edge` TTS 尚未实现（需要 WebSocket 客户端）。
- 前端尚未接入测试运行器，`tsc` + `vite build` + Rust 测试是当前验收基线。
