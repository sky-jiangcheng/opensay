# Architecture · OpenSay

> **English** · [简体中文](ARCHITECTURE.zh-CN.md)

> Status: v0.3.0 as-built (Phases 0–3 landed) + target architecture (to-be).
> This document describes **why it is layered this way**, the **key decisions**, and the **migration process**. Implementation details are in [`README.md`](../README.md) / [`FEATURES.md`](FEATURES.md).

---

## 0. Summary

The current code is **hexagonal + Actor**: UI / CLI → `opensay-app` (`CoachService` + `CoachActor`) → `opensay-core`, with `model` and `store` attached outside the app as adapters. Core logic has zero GUI dependencies, and the 73 tests in `core` can be verified in seconds.

Phases 0–3 have all landed: model client, SQLite persistence, Actor serialization, unified error domain, evaluation CLI, TTS / ASR, and read-only LAN sync. The original migration plan is kept below as the design basis; where it differs from the implementation, the code is authoritative.

---

## 1. Current State (as-built)

### 1.1 Layering

```text
Desktop App (Tauri + TS) / CLI (TUI / line mode)
        │ invoke / slash commands
src-tauri/commands.rs (thin shell) · cli/commands.rs
        │
opensay-app: CoachService + CoachActor (mpsc serialization)
        ├── opensay-model: OpenAI-compatible + SSE + retry
        ├── opensay-store: SQLite
        └── opensay-core: config / scoring / state machine / ports
```

### 1.2 Module Responsibilities

| Module | Responsibility | Should not own |
|---|---|---|
| `core/` | Config contract, score parsing, state machine, ASR / TTS ports, export | GUI, network, persistence details |
| `model/` | OpenAI-compatible client, SSE, retry, TTS / ASR engines | Business verdicts |
| `store/` | SQLite repository: sessions / turns / messages / scores | State advancement |
| `app/` | `CoachService` orchestration, `CoachActor` exclusive state, persistence rollback | UI copy, command parsing |
| `src-tauri/` | Command forwarding, event push, read-only LAN service | Business rules |
| `cli/` | Slash commands, TUI / line-mode rendering | Business rules |
| `frontend/` | Rendering, input, command invocation, type mirror | Deciding business state |

### 1.3 Dependency Direction

`frontend → src-tauri → app`; `cli → app`; `app → model / store / core`; `model` / `store` depend only on `core`'s ports and types. **core does not depend on any upper layer in reverse** — this is the most important constraint of the current architecture.

---

## 2. Architecture Decision Records (ADR)

### ADR-1: Single Rust implementation, frontend only mirrors

**Decision**: Business rules are implemented only in `opensay-core`; the frontend TS is a type and presentation mirror.

**Rationale**: Avoid drift between "one set of ifs in the frontend, another in the backend". Core logic can be tested without the UI.

**Cost**: The frontend mirror needs manual synchronization. **Mitigation**: The frontend does not participate in verdicts and only renders `MachineSnapshot`; verdict results always come from Rust.

### ADR-2: Explicit state machine, not scattered conditionals

**Decision**: `Idle / AwaitingScore / NeedsCorrection / TurnComplete` as an enum; illegal transitions return an error directly.

**Rationale**: The timing of one practice turn is this product's core asset; it must be testable, replayable, and animation-drivable.

**Cost**: Adding states requires syncing frontend types. Acceptable — the state machine shouldn't change often anyway.

### ADR-3: Config contract first

**Decision**: `config.schema.json` is the single contract for PC and iOS; `to_client_snapshot()` strips secrets.

**Rationale**: The essence of cross-device sync is the contract, not HTTP. Nail down the data format first; the sync method (file / LAN) can be swapped later.

### ADR-4: Voice later, but leave the interface first

**Decision**: Phase 1 is text-only; `submit_answer` is the only entry point, and future ASR only needs to feed text in.

**Rationale**: The state machine doesn't care whether input comes from the keyboard or the microphone. If this abstraction isn't upheld now, wiring ASR later would require rewriting the timing.

**Current state (v0.3.0)**: Landed this way — browser recognition and `asr_transcribe` only produce text and fill the input box; `submit_answer` remains the only entry point.

---

## 3. Gaps → Landing Status

| Level | Original gap | Current state | Landing point |
|---|---|---|---|
| **P0** | No ModelClient | ✅ Landed | `model/`: score non-streaming, chat_stream streaming |
| **P0** | No Session/Turn persistence | ✅ Landed | `store/`: SQLite four tables |
| **P1** | Mutex + long IO | ✅ Replaced | `app/`: Actor + mpsc serialization |
| **P1** | Frontend dual implementation | ⚠️ Ongoing constraint | Frontend does not participate in verdicts, only renders snapshot |
| **P1** | Keys only obfuscated | ✅ Landed | OS keychain (macOS / Windows / Linux) with `master.key` 0600 fallback + OS entropy source |
| **P2** | No unified error domain and retry | ✅ Landed | `CoachError` + `score_with_retry` |
| **P2** | No observability | ✅ Landed | `tracing` + `RUST_LOG` |
| **P2** | No CLI evaluation entry | ✅ Landed | `eval/`: gold set, variance, exit codes |

### Two Architectural Facts That Are Easy to Overlook

**① One practice turn is two model calls, not one.**

- Scoring call: **non-streaming**, low temperature, must return strict JSON;
- Reply call: **streaming**, per Persona, can be lenient.

So the model client must support both modes; in config, `model` handles scoring and `model.chat` overrides chat.

**② Scoring quality decides the product's fate; a local 7B model may not meet the bar.**

A 4-dimension rubric, a 0–100 score, and the requirement that repeated scoring of the same sentence has controlled variance — small models are generally unstable at this. **This is a product risk and an architectural risk**: the architecture must allow a mixed configuration of "remote strong model for scoring, local model for replies".

---

## 4. Target Architecture (landed in v0.3.0)

> The following is the design blueprint; v0.3.0 implements it this way. It is kept to explain "why it is layered this way". Where it differs from the code, the code is authoritative.

### 4.1 Hexagonal + Actor

```text
UI (renders snapshot only, makes no business judgment)
  │  invoke / event (streaming tokens)
  ▼
src-tauri: wiring only — command → CoachCommand → mpsc
  ▼
opensay-app (use-case orchestration + port traits)
  CoachActor: exclusive state, processes commands serially
  ports: SessionRepo · ModelClient · TtsPort
  ├── opensay-core: pure domain (config / scoring / state)
  └── opensay-infra (adapters): SQLite · reqwest + SSE · Keychain · TTS
```

### 4.2 New Modules

| Module | Responsibility | Status |
|---|---|---|
| `opensay-model` | OpenAI-compatible client: non-streaming scoring / streaming SSE chat / third-party TTS | ✅ Created |
| `opensay-store` | SQLite repository, implements `SessionRepo` | ✅ Created |
| `opensay-app` | Use-case orchestration + Actor (serial state, command channel) | ✅ Created |
| `opensay-eval` | CLI: gold-set regression, runs without the UI | ✅ Created |

### 4.3 Ports (trait draft)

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

### 4.4 Sequence of One Practice Turn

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

Key: **scoring is persisted as soon as it completes**; a streaming reply failure does not affect this turn's record.

---

## 5. Data Model

### 5.1 Table Structure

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

### 5.2 Design Principles

- **One scoring = one immutable record**, never overwritten. Mistakes notebook = query low scores; A/B = group by `model_id`.
- **The state machine's `attempts` / `last_report` are projections of the DB**, not the only in-memory truth. After an app restart, state is restored from `turns` + `scores`.
- `config_version` is stored on the session, so "records scored with an old config" remain explainable.

---

## 6. Concurrency Model

### Problem

It is currently `Mutex<PracticeMachine>`. That is fine today because all commands are short synchronous operations. But once an LLM is involved:

```rust
let mut m = state.machine.lock()?;   // acquire the lock
let report = llm.score(...).await;   // ❌ long-running, the lock is held
m.apply_score(report)?;
```

All other commands queue on `lock()`, and the UI freezes.

### Solution: Actor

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
            // Serial processing: state transition order is naturally deterministic
        }
    }
}
```

**Benefits**: no lock contention, deterministic state transition order, long IO does not block other commands, and it naturally supports the "one at a time" semantics.

---

## 7. Model Integration Layer Design

### 7.1 Dual Clients

| Purpose | Mode | Temperature | Output constraint |
|---|---|---|---|
| Scoring | Non-streaming | 0.1–0.3 | JSON Schema strict constraint + validation retry |
| Chat reply | Streaming SSE | around 0.7 | Free text |

### 7.2 Error Domain

```rust
pub enum CoachError {
    Config(ConfigError),      // not retryable
    Storage(RepoError),       // not retryable
    State(StateError),        // not retryable
    Scoring(ScoringError),    // retryable (model output non-compliant)
    Network { message: String, retryable: bool },
    Model { message: String, retryable: bool },
    Internal(String),
}
```

Externally serialized via `ErrorPayload { code, message, retryable }`; the frontend branches on `code` and uses `retryable` to decide whether to offer a "Retry".

Retry strategy (implemented in `opensay-model::score_with_retry`):

- Network / timeout / 5xx / 429 / scoring format: exponential backoff (150ms → 300ms → 600ms), 3 attempts by default;
- 401 / 4xx / missing response fields: fail immediately, retry is pointless.

### 7.3 Streaming Boundary

SSE must be consumed **on the Rust side** and then pushed to the frontend via Tauri events. Do not let the frontend `fetch` the model API — that would expose the API key to the WebView and introduce CORS issues.

### 7.4 Provider Presets

The model is not necessarily local. `opensay-core::providers` maintains a provider registry that fixes "certain" information (default endpoints, auth requirements, streaming capability), and **explicit configuration always wins**:

```rust
"model": {
  "provider": "deepseek",
  "model_id": "deepseek-chat",
  "api_key": "<cipher>",
  "chat": { "provider": "ollama", "model_id": "qwen2.5:14b" }
}
```

Design principles:

- **Don't guess uncertain information**: Azure deployment paths and `custom` endpoints have no defaults and must be filled explicitly;
- **Validate early**: if a provider requires an API key and none is provided, error at the `Config::validate()` stage instead of discovering it at runtime;
- **Streaming degradation**: when the endpoint has `streaming: false`, chat degrades to a single normal request and the frontend still gets the full text;
- **Independently overridable**: `chat` can switch providers on its own, enabling a mixed config of "remote for scoring / local for chat".

### 7.5 TTS

Speech has three paths; the engine is chosen in config with no code changes:

| Engine | Synthesis location | Notes |
|---|---|---|
| `browser` | Frontend WebView | Zero cost; Rust only validates parameters and pushes the `opensay://tts` event, which `SpeechSynthesis` executes |
| `openai` / `azure` | Rust side | Calls `/audio/speech`, pushes the result to the frontend as `opensay://tts-audio` (base64) |
| `edge` | To be implemented | Requires a WebSocket client (tungstenite); currently returns an explicit error rather than a half-baked implementation |

Key points:

- **Independent TtsRequest validation**: empty text and out-of-range rate/pitch are rejected before reaching the engine, without relying on each engine's own checks;
- **Reuse the chat endpoint**: TTS and chat usually share the same provider's address and credentials; `tts_speak` uses `chat_endpoint()` directly;
- **Frontend only displays and synthesizes**: the `browser` engine's synthesis logic lives in the WebView; Rust is not involved, avoiding coupling the Web Speech API into the core.

---

## 8. Risk Register

| Risk | Impact | Response |
|---|---|---|
| Local 7B scoring unstable | Core experience collapses | Measure variance with the gold set first; allow separate models for scoring/chat and switching providers (`provider`) without code changes |
| Frontend mirror drift | Inconsistent behavior | Frontend renders snapshot only, does not judge |
| Await inside lock | UI freezes | Switch to Actor; check in code review |
| Hardcoded keys | Leakage | Master key goes into Keychain; config stores only ciphertext |
| LAN sync freeloading | Config leakage | Pairing code + LAN-only + read-only snapshot |
| iOS TestFlight white screen | Release blocked | Must verify with `tauri ios build` (release) |
| Edge TTS depends on WebSocket | Free voices unavailable | Introduce a tungstenite client; currently `browser` / third-party engines cover it |

---

## 9. Migration Record (completed)

| Step | Content | Acceptance | Status |
|---|---|---|---|
| 1 | `ModelClient` trait + OpenAI-compatible implementation (non-streaming scoring / streaming chat) | One real call path works end to end; the gold set can be scored | ✅ Landed (`model/` crate, 34 tests) |
| 2 | `SessionRepo` + SQLite, state machine restored from DB | State not lost after restart | ✅ Landed (`store/` crate, 21 tests) |
| 3 | Mutex → Actor | Other commands do not block during long IO | ✅ Landed (`app/` crate, 22 tests) |
| 4 | Unified `CoachError` + retry + tracing | Errors classifiable and observable | ✅ Landed (`ErrorPayload` wire format + backoff retry + tracing) |
| 5 | `opensay-eval` CLI | One-click gold-set regression | ✅ Landed (`eval/` crate, 9 tests) |

**The order cannot be reversed**: without 1, the UI is an empty shell; without 2, state is an illusion; do 1 and 2 first so that the change in 3 is minimal.

---

## 10. Non-Goals (explicitly out of scope)

- No cloud sync / multi-device real-time collaboration — the PC is the only write end.
- No course system or question bank — only the "speak — score — fix — speak again" loop.
- No account system — local-first; config is identity.
- Do not let voice bypass the state machine — ASR only produces text; `submit_answer` remains the only entry point.
