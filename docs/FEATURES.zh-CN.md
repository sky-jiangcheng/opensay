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

这一轮里有两个角色：**对方角色**（老师 / 同学 / 家人 / 鹦鹉）负责用**英语**跟你对话，**小译**负责用**中文**给你一句提示——把这一轮讲成中文道理，并给出可以直接照着说的更地道版本。两人分工明确，互不替代。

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

评分卡还带一块「**升级表达**」：

- `upgrade`：把这一句改写成更地道、更自然的英语——保留原意，但用词更准、句式更顺；
- `alternatives`：1–2 个不同风格的备选说法（更口语 / 更正式 / 更高级）。

两者都随打分一起落库，所以**旧记录也能照抄**。「照抄这句」按钮会把句子填进输入框，直接改写后再发。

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
| 复盘 | `analyze_session`：把整段对话拆开看，给出亮点、问题（带更好的说法）与下一步建议 |
| 模式徽标 | 每段会话标明是「陪练」还是「自由对话」；点开会话自动切回对应模式 |
| 分数 | 每段会话带出最后一次打分（`last_score`），列表第二行显示「分数 · 跟谁练 · 时间」；CLI `/sessions` 同步显示 |

桌面端在左侧栏操作；CLI 对应 `/sessions` `/pick` `/pin` `/rename` `/delete` `/export` `/restore`。

---

## 4. 洞察：错题 / 进步 / 评估

三个 sub-tab 合在主区的「洞察」视图里（顶栏切换，不再各占一个弹层）：

- **错题**：聚合有过低于达标线那一次的轮次，默认阈值为 `confirm_score`；每条显示话题、轮次、提交次数与该轮最近一次打分；点击打开原会话继续练。数据来源是只追加的 `scores` 表，后续重试不会覆盖历史。
- **进步**：练习会话数、打分次数、平均分、最高分、达标率；最近 14 天的日均分柱状图；四个维度的平均分；最近的小译提示（可照抄进输入框）。支持「备份全部会话」与刷新。
- **评估**：水平评估卡，默认折叠成一行，可手动刷新（按间隔自动刷新，启动时静默失败），推荐角色与话题可一键应用。

命令：`list_mistakes` / `low_score_turns` / `progress_overview` / `assess_level`；CLI：`/review`。

---

## 5. 复盘与水平评估

| 能力 | 命令 | 说明 |
| :--- | :--- | :--- |
| 对话复盘 | `analyze_session` | 把整段对话（每句话 + 那一轮的分数）交给模型，给出总体评价、亮点、问题与「更好的说法」、下一步建议与推荐话题 |
| 水平评估 | `assess_level` | 用最近的真实表达与分数判断当前水平，给出等级、分数区间、判断依据、优势 / 薄弱项，以及推荐陪练角色与话题 |

- 复盘入口在会话行菜单「复盘这段对话」；
- 水平评估在「洞察 → 评估」里，默认折叠成一行，可手动刷新（按间隔自动刷新，启动时静默失败）；
- 两者都由模型产出，后端只负责组装材料与容错解析；
- 推荐的陪练角色只认产品里真实存在的那几个（teacher / classmate / mum / dad / friend）。

---

## 6. 两种模式

| | 陪练 | 自由对话 |
| :--- | :--- | :--- |
| 做什么 | 打分 → 未达标就改到过 | 只聊天 |
| 状态机 | 走完整的状态机 | 不推进 |
| 小译的中文提示 | 有 | 无（没有分数就没有可讲的内容） |
| 落库 | 会话 / 轮次 / 消息 / 打分 | 会话 / 消息 |

**两种模式是两段独立的对话**：模式落在会话上（`sessions.mode`），切换模式会恢复该模式最近的那一段，上一段的上下文不会带过来。会话列表里每行都带模式徽标。

桌面输入区切换「陪练 / 自由对话」；CLI 使用 `/chat`。

---

## 7. 对话语言：对方讲英语，小译讲中文

这一版的硬规则：**对方角色一律用英语回复**。

- 角色的说话方式（persona）与开场白在 `core/src/roles.rs` 里本来就是英文写的；
- 对话 system prompt 带 `Always reply in English` 硬约束；
- 给模型的上下文种子也是英文（`Topic: …`），不给模型中文暗示；
- 打分侧的中文（维度名、点评）是**评分标签**，只用于判分，不进对话指令。

**兜底**：模型偶尔仍会滑回中文。后端检测到回复里中文占比超过 20%（且至少 2 个汉字）就作废这一段、明确要求重来一次，并通过 `opensay://chat-reset` 事件让界面把半句中文清掉。判定口径只有一份，在 `core/src/language.rs`。

**小译的中文提示**（陪练模式）：

- 打分一落库就并行发起，不额外增加等待；
- 素材取自刚落库的那一轮分数与升级说法，由后端从库里取，不经界面转手；
- 提示以独立消息角色 `hint` 落库，恢复会话时按 `user` / `assistant` 过滤——**中文永远不会进英语对话的上下文**；
- 界面上是独立的一种气泡（冷色左边框 + 自己的形象 + 复制按钮），与老师的英语气泡一眼能分开。

---

## 8. 语音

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

## 9. 局域网同步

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

## 10. 错误与重试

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

## 11. 桌面界面

- **左侧栏**：新对话（⌘T）、会话搜索 / 排序 / 筛选、会话列表（按「今天 / 昨天 / 日期」分组，置顶优先；每行两行——话题，和「分数 · 跟谁练 · 时间」）、底部的个人信息区（等级、奖牌、最高分）与数据边界提示。侧栏宽度可拖动并记住偏好，窄窗口自动收窄但不改写偏好。
- **顶栏**：当前话题、「谁在陪你 · 第几轮」；右侧是「对话 / 轨迹 / 洞察」三个视图 tab 与设置入口。
- **欢迎页**：先选今天跟谁练（五个角色，带关系说明），再从角色的话题或示例话题开始。
- **对话视图**：用户气泡右对齐；老师消息带四维评分卡（含升级表达）与操作按钮；小译的中文提示是另一种气泡，夹在英语对话旁边；恢复会话时在对话流末尾给一张「当前问题」卡。
- **轨迹视图**：轮次 / 均分 / 最高 / 最新四个统计，得分折线图（达标虚线、点亮点跳明细），以及可折叠的状态机明细。
- **洞察视图**：错题 / 进步 / 评估三个 sub-tab（见第 4 节）。
- **输入区**：目标条、话题模板、查词、陪练 / 自由对话、语音输入、自动朗读与发送。

---

## 12. Tauri 命令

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
| `chat_stream` | 流式对话，逐 token 发 `opensay://token`；模型说成中文时补发 `opensay://chat-reset` 作废 |
| `coach_feedback_message` | 给老师的反馈消息（带这一轮的评分，措辞由 core 统一生成） |
| `coach_hint` | 小译的中文提示 |
| `chat_opening` | 角色开口的第一句话（英文，带话题） |
| `analyze_session` / `assess_level` | 复盘 / 水平评估 |
| `define_word` | 查词：一条英汉词典条目 |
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
