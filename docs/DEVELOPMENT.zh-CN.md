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
├── cli/                        # opensay 行模式（非交互 / 管道）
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
cd cli   && cargo test --offline   # 13：命令解析 / 列表 / 历史 / 轨迹渲染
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

### iOS（TestFlight / App Store）

[release.yml](../.github/workflows/release.yml) 的 `ios` 作业在每次打 `v*` 标签时构建 IPA：无签名 secrets 时仍产出归档（用于提前发现白屏 / 权限问题），签名材料齐备时才签名、导出并上传。

配置文件：`src-tauri/tauri.ios.conf.json`（bundle id `app.opensay.desktop.ios`）与 `src-tauri/Info.ios.plist`（`NSMicrophoneUsageDescription` —— 语音输入必需，缺失会被 iOS 直接杀进程）。

需要的仓库 Secrets（按用到的先后顺序）：

| Secret | 来源 | 用途 |
|---|---|---|
| `IOS_APPLE_CERTIFICATE` | Apple Developer → Certificates → Apple Distribution（`.p12`，base64） | 归档签名 |
| `APPLE_CERTIFICATE_PASSWORD` | 导出 `.p12` 时设置的密码 | 导入钥匙串 |
| `APPLE_KEYCHAIN_PASSWORD` | 任意随机字符串 | CI 临时钥匙串 |
| `APPLE_TEAM_ID` | Apple Developer 会员信息 → Team ID | `DEVELOPMENT_TEAM`、导出 plist |
| `IOS_PROVISIONING_PROFILE` | App Store Connect → App ID + App Store 描述文件（`.mobileprovision`，base64） | `PROVISIONING_PROFILE` |
| `APP_STORE_CONNECT_API_KEY` | App Store Connect → 用户和访问 → API 密钥（`.p8`，base64） | 上传 IPA |
| `APP_STORE_CONNECT_KEY_ID` | 同一 API 密钥页 | altool `--apiKey` |
| `APP_STORE_CONNECT_ISSUER` | 同一 API 密钥页 | altool `--apiIssuer` |

生成 base64：`base64 -i certificate.p12 | tr -d '\n'`（macOS）。

导出 `.p12` 必须用 legacy 算法 —— macOS 的 `security import` 读不了 OpenSSL 3+ 默认生成的 PBES2/PBKDF2 文件：

```bash
openssl pkcs12 -export -legacy -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1 \
  -out certificate.p12 -inkey key.pem -in certificate.cer -passout pass:你的密码
```

五个实战踩坑，workflow 里都做了处理：

- 1024 大图标（`AppIcon-512@2x.png`）必须无 alpha 通道，否则 App Store 拒收（错误 90717）。它以扁平形式存放在 `src-tauri/icons/ios/`，workflow 会在它重新带上 alpha 时立刻失败。
- 其余 iOS 图标必须是 RGBA：Tauri 的 `generate_context!` 宏会校验图标色彩类型，遇到 RGB 直接 panic（`icon .../AppIcon-20x20@1x.png is not RGBA`）。两条规则是互补的 —— 内容满幅不透明、但要带 alpha 通道，1024 那张除外。workflow 对两个方向都做了校验。
- iOS 包里不能嵌进 macOS 的编译产物。基础配置 `bundle.resources` 里的 `icons/Assets.car` 是 macOS 资产目录（Platform `macosx`），iOS 构建会把它当资源注入 `gen/apple/assets/`，Xcode 又把该目录作为 folder reference 整体拷进 `.app`，结果 App Store Connect 以 ITMS-90562 拒绝（Invalid Bundle: nested bundle built for a different platform）。iOS 配置用 `"resources": []` 覆盖基础配置（JSON merge patch 里数组整体替换 map），workflow 也会逐个检查归档内 `Assets.car` 的平台，不是 ios 就直接失败。
- Rust 入口函数需要 `#[cfg_attr(mobile, tauri::mobile_entry_point)]`。缺失时静态库不导出 `start_app` 符号，Tauri 会在归档前中止：does not include required runtime symbols。
- workflow 用 `node <cli>/tauri.js` 而不是 `npx tauri` 调用 Tauri CLI。`npx` 会让 CLI 把 `npx tauri ios xcode-script` 写进 Xcode 的「Build Rust Code」脚本阶段，而该阶段的工作目录是 `src-tauri/gen/apple`（没有 package.json，也没有 node_modules），npx 在那里必然失败。改成 `node` 直调后，CLI 会写入 node 绝对路径加一段相对 `gen/apple` 的 CLI 路径，任何工作目录都能解析。

`CFBundleVersion`（构建号）与 `CFBundleShortVersionString`（展示版本号）是两回事：前者由 `bundle.iOS.bundleVersion` 决定，后者取自 `version`。重发同一个版本号时必须抬高构建号，否则 App Store Connect 会拒绝重复的构建号。

`Info.plist` 必须在生成的 `.xcarchive` 里校验，而不是只看仓库源文件 —— 否则缺失的权限声明会一路绿灯走到 TestFlight。workflow 会在导出前检查归档内的 `.app/Info.plist`。

打标签前先本地验证（需要 Xcode，Tauri CLI 装在全局）：

```bash
npm install --global @tauri-apps/cli@^2
node "$(npm root -g)/@tauri-apps/cli/tauri.js" ios build --target aarch64 \
  --config src-tauri/tauri.ios.conf.json --ci --archive-only
```

注意 Tauri 调 `xcodebuild` 时带 `-quiet`，归档步骤只会打印一行 `** ARCHIVE FAILED **` —— 真正的原因在它上面的作业日志里，或在本地去掉 `-quiet` 重跑看完整报错。

---

## 7. 已知边界

- 安装包默认未签名；正式分发前需配置 macOS 签名 / 公证与 Windows 代码签名。
- 密钥混淆不提供完整性保护，仅防明文；主密钥当前从 `master.key` / `OPENSAY_MASTER_KEY` 读取，生产环境应接系统钥匙串。
- 浏览器 ASR / TTS 取决于 WebView 能力；不支持时分别回退到 HTTP 引擎。
- `edge` TTS 尚未实现（需要 WebSocket 客户端）。
- 前端尚未接入测试运行器，`tsc` + `vite build` + Rust 测试是当前验收基线。
