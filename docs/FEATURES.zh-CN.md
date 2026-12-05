# 功能说明

> **简体中文** · [English](FEATURES.md)

从一轮练习到会话管理、语音与局域网同步的完整行为说明。

> 返回 [README](../README.zh-CN.md) · 配置见 [CONFIGURATION.md](CONFIGURATION.zh-CN.md) · 实现见 [ARCHITECTURE.md](ARCHITECTURE.zh-CN.md)

---

## 1. 练习闭环

1. **设定话题**：新建会话或输入话题；
2. **提交回答**：文字输入或语音转文本后发送；
3. **模型打分**：按 rubric 输出四维分数、总分与评语；
4. **判定**：
   - `total ≥ auto_pass_score` → 自动放行，进入下一轮；
   - `confirm_score ≤ total < auto_pass_score` → 达标确认；
   - `total < confirm_score` → 需要修改，可再次提交；
5. **下一轮**：清零尝试次数，保留话题与上下文。

达到 `max_attempts` 仍未达标时，系统会「按最佳努力放行」到 `turn_complete`，避免用户卡死——注意这是**放行**，不是通过。

### 状态机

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

规则：

1. `Idle → SubmitAnswer → AwaitingScore`，首次提交计 `attempts = 1`；
2. `NeedsCorrection` 下可再次提交，`attempts += 1`；
3. 每次转移记录 `Transition`（seq / 动作 / 目标状态 / 分数 / 判定 / 说明），可驱动 UI 动画与调试回放；
4. 非法转移直接返回错误，不会悄悄改状态。

实现：`core/src/state.rs`；桌面与 CLI 都只消费 `MachineSnapshot`，不自行判定。

---

## 2. 评分卡

老师消息包含：

- 总分与判定标签（自动放行 / 达标确认 / 需要修改）；
- 与达标线的差距；
- 每个维度的分数、权重、进度条与评语；
- 改进建议；
- 复制、朗读与时间。

维度与权重来自 `correction.rubric`，默认语法 / 用词地道性 / 句式多样性 / 连贯性。模型返回的分数会按权重重新计算总分，避免模型自报总分与维度不一致。

---

## 3. 会话管理

| 能力 | 说明 |
| :--- | :--- |
| 搜索 | 按话题关键词搜索，可与筛选组合 |
| 筛选 | 全部 / 置顶 / 有低分 / 最近 7 天 |
| 排序 | 最近 / 最早 / 名称，置顶始终优先 |
| 置顶 | 置顶 / 取消置顶 |
| 重命名 | 修改话题名称 |
| 删除 | 删除会话及其轮次、消息、评分 |
| 导出 | Markdown / JSON |
| 恢复 | 从库重建状态机并重放对话、评分卡与轨迹 |

桌面端在左侧栏操作；CLI 对应 `/sessions` `/pick` `/pin` `/rename` `/delete` `/export` `/restore`。

---

## 4. 错题本

- 聚合低于达标线的轮次，默认阈值为 `confirm_score`；
- 每条显示话题、轮次、状态、分数与最近一次判定；
- 点击可打开原会话，从历史中继续练习；
- 数据来源是只追加的 `scores` 表，不会因后续重试覆盖历史。

命令：`list_mistakes` / `low_score_turns`；CLI：`/review`。

---

## 5. 自由对话

- 只聊天、不打分、不推进状态机；
- 与陪练模式共用对话上下文，保证多轮连贯；
- 用户与老师消息都会落库，可随会话恢复；
- 适合热身、即兴表达或纯口语陪练。

桌面输入区切换「陪练 / 自由对话」；CLI 使用 `/chat`。

---

## 6. 语音

### TTS 朗读

| 引擎 | 行为 |
| :--- | :--- |
| `browser` | Rust 发 `opensay://tts` 事件，前端用 `SpeechSynthesis` 朗读 |
| `openai` / `azure` | Rust 调 `/audio/speech`，音频以 `opensay://tts-audio` 事件推送播放 |
| `edge` | 预留，返回明确错误 |

设置弹窗或输入区的「自动朗读」控制是否在老师回复后自动朗读。

### ASR 输入

| 引擎 | 行为 |
| :--- | :--- |
| `browser` | WebView `SpeechRecognition`，实时识别，结果回填输入框 |
| `http` / `custom` | 录音 → base64 → `asr_transcribe` → `/audio/transcriptions` |

识别文本不会自动提交；用户确认后照常发送，因此状态机与打分链路完全不变。

---

## 7. 局域网同步

用途：让 iOS 等客户端读取桌面端的只读配置。

```bash
curl "http://<局域网IP>:<端口>/health"
curl "http://<局域网IP>:<端口>/snapshot?code=<6位配对码>"
```

- 设置弹窗手动开启 / 关闭，默认关闭；
- 每次启动生成新的 6 位配对码；
- 只接受私有地址；公网来源直接 403；
- 只返回 `Config::to_client_snapshot()`，所有 `api_key` 已剥离；
- 只有 `GET`；未知路径 404，非 GET 405；
- 保存配置后无需重启服务，快照自动读到新值。

实现：`src-tauri/src/lan_server.rs`；端到端测试：`src-tauri/tests/lan_sync_e2e.rs`。

---

## 8. 错误与重试

所有命令统一返回：

```json
{ "code": "network", "message": "请求超时", "retryable": true }
```

- `code`：`config` / `storage` / `state` / `scoring` / `network` / `model` / `internal`；
- `retryable` 决定 UI 是否显示「重试」；
- **退避重试**：网络 / 超时 / 5xx / 429 / 打分格式错误，按 150ms → 300ms → 600ms 重试，默认 3 次；
- **立即失败**：401、参数错误、响应缺字段——重试只浪费额度。

流式对话的超时语义：连接 / 空闲（读）超时设在客户端级；非流式请求另套 `timeout_secs` 总时长。流式请求不受总时长约束，只有模型长时间不吐字（空闲 60s）才判超时。

日志走 `tracing`，`RUST_LOG` 可控，默认 `opensay=info,warn`。

---

## 9. 桌面界面

- **左侧栏**：品牌与版本、新对话（⌘T）、对话记录 / 练习轨迹 / 错题本 / 模型设置；会话按「今天 / 昨天 / 日期」分组；底部显示数据边界提示。
- **顶部**：当前话题 + 第几轮 / 达标线 / 模型 / 会话 id；右侧切换「对话 / 轨迹」。
- **对话视图**：用户气泡右对齐；老师消息带四维评分卡与操作按钮。
- **轨迹视图**：按序号列出开始会话、提交回答、模型打分、进入下一轮等动作及得分。
- **输入区**：目标条、话题模板、陪练 / 自由对话、当前模型、自动朗读、语音输入与发送。

---

## 10. Tauri 命令

| 命令 | 作用 |
| :--- | :--- |
| `get_config` / `save_config` | 读写内存配置（保存前校验） |
| `validate_config` | 仅校验 |
| `save_config_file` / `load_config_file` | 落盘 / 从盘加载并重置状态机 |
| `configure_provider` | 配置向导：更新模型并落盘 |
| `get_snapshot` | 当前状态机快照 |
| `submit_answer` | 提交回答 |
| `apply_score` / `apply_raw_score` | 应用结构化 / 原始打分 |
| `score_answer` | 完整链路：Prompt → 模型 → 解析 → 状态机 |
| `chat_stream` | 流式对话，逐 token 发 `opensay://token` |
| `next_turn` / `reset_practice` | 下一轮 / 重置 |
| `start_session` / `restore_session` | 新建 / 恢复会话 |
| `get_session` / `get_session_history` | 会话 / 完整历史 |
| `list_sessions` / `search_sessions` | 列表 / 搜索；支持排序与筛选 |
| `set_session_pinned` | 置顶 / 取消置顶 |
| `rename_session` / `delete_session` | 重命名 / 删除 |
| `export_session` | 导出 Markdown / JSON |
| `low_score_turns` / `list_mistakes` | 错题本 |
| `tts_speak` | 朗读（事件分流） |
| `asr_transcribe` | base64 音频 → 文本 |
| `lan_start` / `lan_stop` / `lan_status` | 局域网只读服务 |

`AppState` 托管 `Arc<Mutex<Config>>`、`CoachService` 与局域网服务；练习状态机与仓储由 `CoachActor` 独占，状态命令走同一条 mpsc 串行执行，模型调用在 Actor 之外完成，不占串行通道。
