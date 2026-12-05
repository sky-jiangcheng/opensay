# Features

> **English** · [简体中文](FEATURES.md)

A complete description of behavior, from a single practice turn to session management, voice, and LAN sync.

> Back to [README](../README.en.md) · For configuration see [CONFIGURATION.en.md](CONFIGURATION.en.md) · For implementation see [ARCHITECTURE.en.md](ARCHITECTURE.en.md)

---

## 1. Practice loop

1. **Set a topic**: start a new session or enter a topic;
2. **Submit an answer**: type text or convert speech to text, then send;
3. **Model scoring**: output four-dimension scores, a total score, and comments according to the rubric;
4. **Verdict**:
   - `total ≥ auto_pass_score` → auto-pass, proceed to the next turn;
   - `confirm_score ≤ total < auto_pass_score` → pass confirmation;
   - `total < confirm_score` → revision needed; you may submit again;
5. **Next turn**: reset attempts to zero, keeping the topic and context.

If the threshold is still not reached after `max_attempts`, the system "passes on a best-effort basis" to `turn_complete` to avoid trapping the user — note that this is a **pass-through**, not a pass.

### State machine

```text
           SubmitAnswer                ApplyScore(pass)
  Idle ─────────────────▶ AwaitingScore ─────────────────▶ TurnComplete
   ▲                          │                                 │
   │                          │ ApplyScore(fail)                │ NextTurn
   │                          ▼                                 │
   │                    NeedsCorrection ──────SubmitAnswer──────┘
   │                          │
   └──────── Reset ───────────┘
```

Rules:

1. `Idle → SubmitAnswer → AwaitingScore`; the first submission counts as `attempts = 1`;
2. Under `NeedsCorrection`, another submission is allowed, with `attempts += 1`;
3. Every transition records a `Transition` (seq / action / target state / score / verdict / description), which can drive UI animations and debug replay;
4. Illegal transitions return an error directly and never silently change state.

Implementation: `core/src/state.rs`; both the desktop app and the CLI only consume `MachineSnapshot` and never make verdicts on their own.

---

## 2. Scorecard

Teacher messages include:

- The total score and verdict label (auto-pass / pass confirmation / needs revision);
- The gap to the pass threshold;
- Each dimension's score, weight, progress bar, and comment;
- Improvement suggestions;
- Copy, read-aloud, and time.

Dimensions and weights come from `correction.rubric`, defaulting to grammar / word choice naturalness / sentence variety / coherence. Model-returned scores are re-weighted to recompute the total score, avoiding inconsistency between the model's self-reported total and the dimensions.

---

## 3. Session management

| Capability | Description |
| :--- | :--- |
| Search | Search by topic keyword; can be combined with filters |
| Filter | All / pinned / has low scores / last 7 days |
| Sort | Newest / oldest / name; pinned sessions always come first |
| Pin | Pin / unpin |
| Rename | Change the topic name |
| Delete | Delete the session and its turns, messages, and scores |
| Export | Markdown / JSON |
| Restore | Rebuild the state machine from the database and replay the conversation, scorecard, and trail |

The desktop app operates in the left sidebar; the CLI equivalents are `/sessions` `/pick` `/pin` `/rename` `/delete` `/export` `/restore`.

---

## 4. Mistakes notebook

- Aggregates turns below the pass threshold; the default threshold is `confirm_score`;
- Each entry shows the topic, turn, state, score, and latest verdict;
- Clicking opens the original session to continue practicing from history;
- The data source is the append-only `scores` table, so later retries never overwrite history.

Commands: `list_mistakes` / `low_score_turns`; CLI: `/review`.

---

## 5. Free chat

- Chat only; no scoring, no state machine advancement;
- Shares the chat context with practice-partner mode to keep multi-turn coherence;
- Both user and teacher messages are persisted and can be restored with the session;
- Suitable for warm-ups, impromptu expression, or pure speaking practice.

The desktop input area switches between "Practice partner / Free chat"; the CLI uses `/chat`.

---

## 6. Voice

### TTS read-aloud

| Engine | Behavior |
| :--- | :--- |
| `browser` | Rust emits an `opensay://tts` event; the frontend speaks using `SpeechSynthesis` |
| `openai` / `azure` | Rust calls `/audio/speech`; audio is pushed and played via `opensay://tts-audio` events |
| `edge` | Reserved; returns an explicit error |

"Auto read-aloud" in the settings dialog or input area controls whether teacher replies are read aloud automatically.

### ASR input

| Engine | Behavior |
| :--- | :--- |
| `browser` | WebView `SpeechRecognition`, real-time recognition; the result fills the input box |
| `http` / `custom` | Recording → base64 → `asr_transcribe` → `/audio/transcriptions` |

Recognized text is not submitted automatically; the user sends it as usual after confirming, so the state machine and scoring pipeline remain completely unchanged.

---

## 7. LAN sync

Purpose: let clients such as iOS read the desktop's read-only configuration.

```bash
curl "http://<LAN-IP>:<port>/health"
curl "http://<LAN-IP>:<port>/snapshot?code=<6-digit-code>"
```

- Manually enabled / disabled in the settings dialog; disabled by default;
- A new 6-digit pairing code is generated on every launch;
- Accepts only private addresses; public-network sources get a 403 directly;
- Returns only `Config::to_client_snapshot()`, with all `api_key`s stripped;
- `GET` only; unknown paths return 404, non-GET returns 405;
- After saving the configuration, no service restart is needed; the snapshot reads the new values automatically.

Implementation: `src-tauri/src/lan_server.rs`; end-to-end test: `src-tauri/tests/lan_sync_e2e.rs`.

---

## 8. Errors and retries

All commands return uniformly:

```json
{ "code": "network", "message": "request timed out", "retryable": true }
```

- `code`: `config` / `storage` / `state` / `scoring` / `network` / `model` / `internal`;
- `retryable` determines whether the UI shows "Retry";
- **Backoff retries**: network / timeout / 5xx / 429 / scoring format errors are retried after 150ms → 300ms → 600ms, 3 times by default;
- **Immediate failure**: 401, parameter errors, responses missing fields — retrying only wastes quota.

Timeout semantics for streaming chat: connect / idle (read) timeouts are set at the client level; non-streaming requests additionally apply `timeout_secs` for the total duration. Streaming requests are not bound by total duration; a timeout is declared only when the model produces no output for a long time (60s idle).

Logging uses `tracing`, controlled by `RUST_LOG`; the default is `opensay=info,warn`.

---

## 9. Desktop interface

- **Left sidebar**: brand and version, new conversation (⌘T), conversation history / practice trail / mistakes notebook / model settings; sessions are grouped by "Today / Yesterday / date"; a data-boundary notice is displayed at the bottom.
- **Top bar**: current topic + turn number / pass threshold / model / session id; on the right, switch between "Conversation / Trail".
- **Conversation view**: user bubbles are right-aligned; teacher messages include the four-dimension scorecard and action buttons.
- **Trail view**: lists actions such as starting a session, submitting an answer, model scoring, and entering the next turn in sequence, along with scores.
- **Input area**: goal bar, topic templates, practice partner / free chat, current model, auto read-aloud, voice input, and send.

---

## 10. Tauri commands

| Command | Purpose |
| :--- | :--- |
| `get_config` / `save_config` | Read/write the in-memory configuration (validated before saving) |
| `validate_config` | Validate only |
| `save_config_file` / `load_config_file` | Persist / load from disk and reset the state machine |
| `configure_provider` | Configuration wizard: update the model and persist |
| `get_snapshot` | Current state machine snapshot |
| `submit_answer` | Submit an answer |
| `apply_score` / `apply_raw_score` | Apply structured / raw scoring |
| `score_answer` | Full pipeline: Prompt → model → parse → state machine |
| `chat_stream` | Streaming chat; emits `opensay://token` per token |
| `next_turn` / `reset_practice` | Next turn / reset |
| `start_session` / `restore_session` | New / restore session |
| `get_session` / `get_session_history` | Session / full history |
| `list_sessions` / `search_sessions` | List / search; supports sorting and filtering |
| `set_session_pinned` | Pin / unpin |
| `rename_session` / `delete_session` | Rename / delete |
| `export_session` | Export Markdown / JSON |
| `low_score_turns` / `list_mistakes` | Mistakes notebook |
| `tts_speak` | Read aloud (event routing) |
| `asr_transcribe` | base64 audio → text |
| `lan_start` / `lan_stop` / `lan_status` | LAN read-only service |

`AppState` hosts `Arc<Mutex<Config>>`, `CoachService`, and the LAN service; the practice state machine and repository are owned exclusively by `CoachActor`, state commands run serially over the same mpsc channel, and model calls are made outside the actor, so they do not occupy the serial channel.
