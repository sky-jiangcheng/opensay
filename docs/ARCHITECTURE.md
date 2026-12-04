# 架构设计 · 开口 OpenSay

> 状态：Phase 1 基线（as-built）+ 目标架构（to-be）。
> 本文描述**为什么这样分层**、**现在缺什么**、**按什么顺序补**。实现细节见 `README.md`。

---

## 0. 摘要

当前代码是一个干净的三层结构：**UI → Tauri 命令 → opensay-core**。依赖方向单一，核心逻辑零 GUI 依赖、27 个测试可秒级验证。

但它只是**闭环的一半**：没有模型客户端、没有持久化、没有并发模型设计。本文的核心结论是——**先补 P0 的两块（ModelClient + Session/Turn 持久化），再用 Actor 替换 Mutex，最后收口错误域与观测性**。

---

## 1. 现状（as-built）

### 1.1 分层

```
┌──────────────────────────────────────────┐
│ 前端（React/Vue + TS）                    │
│ types/config.ts · config/schema.ts        │
│ state/scoring.ts · state/machine.ts       │  ← 与 Rust 平行的镜像
└──────────────────┬───────────────────────┘
                   │ invoke（11 个命令）
┌──────────────────▼───────────────────────┐
│ src-tauri/commands.rs（薄壳）              │
│ AppState { Mutex<Config>, Mutex<Machine> }│
└──────────────────┬───────────────────────┘
                   │ 直接函数调用
┌──────────────────▼───────────────────────┐
│ opensay-core（纯 Rust，零 GUI 依赖）       │
│ config.rs · scoring.rs · state.rs         │
└──────────────────────────────────────────┘
```

### 1.2 模块职责

| 模块 | 职责 | 不应承担 |
|---|---|---|
| `core/config.rs` | 配置契约、字段级校验、密钥混淆 | 读写磁盘以外的 IO |
| `core/scoring.rs` | 解析模型打分、按 rubric 重算总分、判定 | 发请求 |
| `core/state.rs` | 练习状态机、阈值与次数控制 | 持久化、UI 文案 |
| `src-tauri/commands.rs` | 命令转发、锁管理 | 业务规则 |
| `frontend/*` | 渲染、输入、调用命令 | 判定业务状态 |

### 1.3 依赖方向

`frontend → src-tauri → core`，**core 不反向依赖任何东西**。这是当前架构最重要的约束，必须继续保持。

---

## 2. 架构决策记录（ADR）

### ADR-1：Rust 单一实现，前端只做镜像

**决策**：业务规则只在 `opensay-core` 实现；前端 TS 是类型与展示镜像。

**理由**：避免"前端一套 if、后端一套 if"的漂移。核心逻辑可脱离 UI 测试。

**代价**：前端镜像需要人工同步。**缓解**：前端不参与判定，只渲染 `MachineSnapshot`；判定结果一律由 Rust 返回。

### ADR-2：显式状态机，而非散落的条件分支

**决策**：`Idle / AwaitingScore / NeedsCorrection / TurnComplete` 作为枚举，非法转移直接返回错误。

**理由**：一轮练习的时序是本产品的核心资产，必须可测、可回放、可动画驱动。

**代价**：状态增加时需要同步前端类型。可接受——状态机本来就不该频繁变。

### ADR-3：配置契约先行

**决策**：`config.schema.json` 是 PC 与 iOS 的唯一契约；`to_client_snapshot()` 剥离密钥。

**理由**：跨端同步的本质是契约，不是 HTTP。先把数据格式钉死，同步方式（文件 / 局域网）可以后换。

### ADR-4：语音后置，但接口先留

**决策**：Phase 1 只做文字；`submit_answer` 是唯一入口，未来 ASR 把文本喂进来即可。

**理由**：状态机不关心输入来自键盘还是麦克风。这个抽象如果现在不守住，后期接 ASR 要重写时序。

---

## 3. 缺口分析

| 级别 | 缺口 | 后果 | 归属 |
|---|---|---|---|
| **P0** | 无 ModelClient | 闭环跑不起来，UI 是空壳 | 本阶段 |
| **P0** | 无 Session/Turn 持久化 | 崩溃丢数据；错题本/打卡/回归无从谈起 | 本阶段 |
| **P1** | Mutex + 未来长 IO | 接入 LLM 后易在锁内 await，阻塞所有命令 | 下一步 |
| **P1** | 前端双实现 | 规则改动漂移 | 持续 |
| **P1** | 密钥仅混淆 | 无完整性保护；主密钥硬编码即失效 | 发布前 |
| **P2** | 无统一错误域与重试 | 网络/超时/解析/越界混在 String | 收口阶段 |
| **P2** | 无观测性 | 线上问题不可定位 | 收口阶段 |
| **P2** | 无 CLI 评测入口 | 金标集只能写成测试 | 收口阶段 |

### 两个容易被忽略的架构事实

**① 一轮练习是两次模型调用，不是一次。**

- 打分调用：**非流式**、低温、必须返回严格 JSON；
- 回复调用：**流式**、按 Persona、可宽松。

因此 `ModelClient` 必须同时支持两种模式；配置也应拆成 `model.scoring` 与 `model.chat`。

**② 打分质量决定产品生死，本地 7B 模型可能不达标。**

4 维 rubric、0–100 分、要求同句多次打分方差可控——小模型在这项上普遍不稳。**这是产品风险，也是架构风险**：架构必须允许"打分用远端强模型、回复用本地模型"的混合配置。

---

## 4. 目标架构（to-be）

### 4.1 六边形 + Actor

```
┌─────────────────────────────────────────────┐
│ UI（只渲染 snapshot，不做业务判断）           │
└───────────────┬─────────────────────────────┘
                │ invoke / event（流式 token）
┌───────────────▼─────────────────────────────┐
│ src-tauri：只做 wiring                       │
│   命令 → CoachCommand → mpsc                 │
└───────────────┬─────────────────────────────┘
┌───────────────▼─────────────────────────────┐
│ opensay-app（用例编排 + 端口 trait）          │
│ CoachActor：独占状态，串行处理命令            │
│ ports: SessionRepo · ModelClient · TtsPort   │
└───────┬───────────────────────┬─────────────┘
        │                       │
┌───────▼────────┐   ┌──────────▼────────────┐
│ opensay-core   │   │ opensay-infra（适配器） │
│ 纯领域：        │   │ SQLite · reqwest+SSE   │
│ config/scoring │   │ Keychain · TTS         │
│ state          │   └───────────────────────┘
└────────────────┘
```

### 4.2 新增模块

| 模块 | 职责 | 状态 |
|---|---|---|
| `opensay-model` | OpenAI 兼容客户端：打分非流式 / 对话流式 SSE / 三方 TTS | ✅ 已建 |
| `opensay-store` | SQLite 仓储，实现 `SessionRepo` | ✅ 已建 |
| `opensay-app` | 用例编排 + Actor（串行状态、命令通道） | ✅ 已建 |
| `opensay-eval` | CLI：金标集回归，脱离 UI 运行 | ✅ 已建 |

### 4.3 端口（trait 草案）

```rust
#[async_trait]
pub trait SessionRepo: Send + Sync {
    async fn create_session(&self, topic: &str) -> Result<SessionId>;
    async fn save_turn(&self, turn: &TurnRecord) -> Result<()>;
    async fn load_turn(&self, id: TurnId) -> Result<Option<TurnRecord>>;
    async fn low_score_turns(&self, limit: usize) -> Result<Vec<TurnRecord>>;
}

#[async_trait]
pub trait ModelClient: Send + Sync {
    async fn score(&self, req: ScoreRequest) -> Result<ScoreReport>;
    fn chat_stream(&self, req: ChatRequest) -> Result<ChatStream>;
}

pub trait TtsPort: Send + Sync {
    fn speak(&self, text: &str, cfg: &TtsConfig) -> Result<()>;
}
```

### 4.4 一次练习的时序

```
UI          Actor            Repo           Model          Core
 │  submit    │                │               │              │
 ├───────────▶│                │               │              │
 │            ├─ state.submit ─┼───────────────┼─────────────▶│
 │            │                │               │              │
 │            ├─ score(req) ───┼──────────────▶│              │
 │            │                │               │              │
 │            │◀─ raw json ────┼───────────────┤              │
 │            ├─ parse_report ─┼───────────────┼─────────────▶│
 │            │◀─ ScoreReport ─┼───────────────┼──────────────┤
 │            ├─ state.apply ──┼───────────────┼─────────────▶│
 │            ├─ save_turn ────▶│               │              │
 │◀─ snapshot ┤                │               │              │
 │            │                │               │              │
 │            ├─ chat_stream ──┼──────────────▶│              │
 │◀─ token ───┤ (event)        │               │              │
```

关键：**打分完成即落库**，回复流式失败不影响本轮记录。

---

## 5. 数据模型

### 5.1 表结构

```sql
CREATE TABLE sessions (
  id            TEXT PRIMARY KEY,
  topic         TEXT NOT NULL,
  config_version TEXT NOT NULL,
  started_at    INTEGER NOT NULL
);

CREATE TABLE turns (
  id            TEXT PRIMARY KEY,
  session_id    TEXT NOT NULL REFERENCES sessions(id),
  ordinal       INTEGER NOT NULL,
  state         TEXT NOT NULL,      -- idle/awaiting_score/needs_correction/turn_complete
  attempts      INTEGER NOT NULL,
  created_at    INTEGER NOT NULL
);

CREATE TABLE messages (
  id            TEXT PRIMARY KEY,
  turn_id       TEXT NOT NULL REFERENCES turns(id),
  role          TEXT NOT NULL,      -- user/assistant
  content       TEXT NOT NULL,
  created_at    INTEGER NOT NULL
);

CREATE TABLE scores (
  id            TEXT PRIMARY KEY,
  turn_id       TEXT NOT NULL REFERENCES turns(id),
  attempt       INTEGER NOT NULL,
  total         INTEGER NOT NULL,
  verdict       TEXT NOT NULL,
  dimensions_json TEXT NOT NULL,
  model_id      TEXT NOT NULL,
  created_at    INTEGER NOT NULL
);
```

### 5.2 设计原则

- **一次打分 = 一条不可变记录**，永不覆盖。错题本 = 查低分 score；A/B = 按 `model_id` 分组。
- **状态机的 `attempts` / `last_report` 是 DB 的投影**，不是内存里唯一的真相。应用重启后从 `turns` + `scores` 恢复。
- `config_version` 落在 session 上，保证"用旧配置跑的记录"可解释。

---

## 6. 并发模型

### 问题

现在是 `Mutex<PracticeMachine>`。今天没问题，因为命令都是同步短操作。但一旦接入 LLM：

```rust
let mut m = state.machine.lock()?;   // 拿到锁
let report = llm.score(...).await;   // ❌ 长耗时，锁被占住
m.apply_score(report)?;
```

所有其他命令会在 `lock()` 上排队，UI 直接卡死。

### 方案：Actor

```rust
enum CoachCommand {
    Submit { reply: oneshot::Sender<MachineSnapshot> },
    ApplyScore { report: ScoreReport, reply: oneshot::Sender<MachineSnapshot> },
    // ...
}

struct CoachActor { machine: PracticeMachine, repo: Box<dyn SessionRepo> }

impl CoachActor {
    async fn run(mut self, mut rx: mpsc::Receiver<CoachCommand>) {
        while let Some(cmd) = rx.recv().await {
            // 串行处理：状态转移顺序天然确定
        }
    }
}
```

**收益**：无锁竞争、状态转移顺序确定、长 IO 不阻塞其他命令、天然支持"一次只处理一条"的语义。

---

## 7. 模型接入层设计

### 7.1 双客户端

| 用途 | 模式 | 温度 | 输出约束 |
|---|---|---|---|
| 打分 | 非流式 | 0.1–0.3 | JSON Schema 强约束 + 校验重试 |
| 对话回复 | 流式 SSE | 0.7 左右 | 自由文本 |

### 7.2 错误域

```rust
pub enum CoachError {
    Config(ConfigError),      // 不可重试
    Storage(RepoError),       // 不可重试
    State(StateError),        // 不可重试
    Scoring(ScoringError),    // 可重试（模型输出不合规）
    Network { message: String, retryable: bool },
    Model { message: String, retryable: bool },
    Internal(String),
}
```

对外通过 `ErrorPayload { code, message, retryable }` 序列化，前端按 `code` 分支、
按 `retryable` 决定是否给「重试」。

重试策略（已实现于 `opensay-model::score_with_retry`）：

- 网络 / 超时 / 5xx / 429 / 打分格式：指数退避（150ms → 300ms → 600ms），默认 3 次；
- 401 / 4xx / 响应缺字段：立即失败，重试无意义。

### 7.3 流式边界

SSE 必须在 **Rust 侧**消费，再通过 Tauri event 推给前端。不要让前端 `fetch` 模型接口——那会把 API Key 暴露在 WebView，并引入 CORS 问题。

### 7.4 供应商预设

模型不一定在本地。`opensay-core::providers` 维护一个供应商注册表，
把「确定」的信息（默认端点、鉴权要求、流式能力）固化下来，**显式配置永远优先**：

```rust
"model": {
  "provider": "deepseek",
  "model_id": "deepseek-chat",
  "api_key": "<cipher>",
  "chat": { "provider": "ollama", "model_id": "qwen2.5:14b" }
}
```

设计原则：

- **不猜不确定信息**：Azure 的 deployment 路径、`custom` 的端点都无默认值，必须显式填；
- **校验前置**：供应商要求 API Key 而未填，在 `Config::validate()` 阶段就报错，而不是运行时才发现；
- **流式降级**：端点 `streaming: false` 时，对话退化为一次普通请求，前端仍拿到全文；
- **可独立覆盖**：`chat` 可单独换供应商，实现「打分用远端 / 对话用本地」的混合配置。

### 7.5 TTS

朗读分三条路径，配置里选引擎，无需改代码：

| 引擎 | 合成位置 | 说明 |
|---|---|---|
| `browser` | 前端 WebView | 零成本；Rust 只校验参数并推 `opensay://tts` 事件，由 `SpeechSynthesis` 执行 |
| `openai` / `azure` | Rust 侧 | 调 `/audio/speech`，结果以 `opensay://tts-audio`（base64）推给前端 |
| `edge` | 待实现 | 需要 WebSocket 客户端（tungstenite），当前返回明确错误而非半截实现 |

要点：

- **TtsRequest 独立校验**：空文本、语速/音高越界在进引擎前被拦下，不依赖各引擎各自检查；
- **复用对话端点**：TTS 与对话通常共用同一家供应商的地址与凭证，`tts_speak` 直接用 `chat_endpoint()`；
- **前端只做展示与合成**：`browser` 引擎的合成逻辑在 WebView，Rust 不参与，避免把 Web Speech API 耦合进核心。

---

## 8. 风险登记

| 风险 | 影响 | 应对 |
|---|---|---|
| 本地 7B 打分不稳定 | 核心体验崩塌 | 金标集先测方差；允许打分/对话分模型、换供应商（`provider`），无需改代码 |
| 前端镜像漂移 | 行为不一致 | 前端只渲染 snapshot，不判定 |
| 锁内 await | UI 卡死 | 切 Actor，code review 检查 |
| 密钥硬编码 | 泄露 | 主密钥进 Keychain，配置只存密文 |
| 局域网同步被蹭 | 配置泄露 | 配对码 + 仅限局域网 + 只读快照 |
| iOS TestFlight 白屏 | 发布受阻 | 必须 `tauri ios build`（release）验证 |
| Edge TTS 依赖 WebSocket | 免费音色不可用 | 引入 tungstenite 客户端；当前 `browser` / 三方引擎已覆盖 |

---

## 9. 迁移计划

| 步骤 | 内容 | 验收 | 状态 |
|---|---|---|---|
| 1 | `ModelClient` trait + OpenAI 兼容实现（打分非流式 / 对话流式） | 一条真实调用链路跑通，金标集可打分 | ✅ 已落地（`model/` crate，16 测试） |
| 2 | `SessionRepo` + SQLite，状态机从 DB 恢复 | 重启后状态不丢 | ✅ 已落地（`store/` crate，6 测试） |
| 3 | Mutex → Actor | 长 IO 期间其他命令不阻塞 | ✅ 已落地（`app/` crate，5 测试） |
| 4 | 统一 `CoachError` + 重试 + tracing | 错误可分类、可观测 | ✅ 已落地（`ErrorPayload` 线格式 + 退避重试 + tracing） |
| 5 | `opensay-eval` CLI | 金标集一键回归 | ✅ 已落地（`eval/` crate，8 测试） |

**顺序不可颠倒**：没有 1，UI 是空壳；没有 2，状态是幻觉；先做 1、2，3 的改动才最小。

---

## 10. 非目标（明确不做）

- 不做云同步 / 多端实时协作——PC 是唯一写端。
- 不做课程体系与题库——只做"说—评—改—再说"的循环。
- 不做账号系统——本地优先，配置即身份。
- 不在 Phase 1 做语音输入——接口预留，不实现。
