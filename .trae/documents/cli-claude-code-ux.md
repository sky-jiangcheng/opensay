# CLI 交互重构：Claude Code 风格（初始化 + 对话）

## Context

当前 CLI 有两套体验：TTY 下进入 ratatui 全屏（alternate screen）对话界面，非 TTY/`--no-tui` 走逐行问答。全屏界面看不到终端历史，命令只有少数几个、没有补全/历史/中断；首启配置是纯逐行问答，密钥明文回显。这与 Claude Code 的「内联滚动 + 底部输入区 + 斜杠面板 + 可中断」体验差距明显。

本次目标：保留 `CoachService` 业务层不动，重写 CLI 的表现层，让初始化与对话都接近 Claude Code，同时保留非 TTY 行模式作为 CI/管道回退。

## 目标体验

**启动**
- 内联打印 banner：品牌、版本、provider/model、配置文件路径、两条 tips。
- 首次运行（或 `opensay init`）进入向导：↑↓ 选供应商（`❯` 高亮）、模型名、掩码 API Key（回显 `*`）、base_url、温度；校验失败就地提示并重试；Esc/q 取消。
- 已有配置直接进入对话；`--topic` 可跳过话题询问。

**对话**
- 历史消息直接写入终端 scrollback，底部固定输入区 + 状态行，不使用 alternate screen。
- 用户输入 `> ...`；打分结果紧凑展示；老师反馈逐 token 流式输出。
- 忙碌时显示 `✻ 正在评分/老师反馈… 1.2s (Esc 中断)`。

**键盘**
- Enter 提交；↑↓ 历史（palette 打开时改为选择）；←/→/Home/End 编辑；Backspace/Delete；Ctrl+U 清行；Ctrl+W 删词。
- 输入 `/` 弹出命令面板：↑↓ 选择、Tab 补全、Enter 执行（无参命令）或补全为 `name `（有参命令）、Esc 关闭。
- Esc：闲置时清空输入；忙碌时中断模型调用。
- Ctrl+C：忙碌时中断；非忙碌清空输入；空输入连按两次退出。Ctrl+D 空输入退出。
- 支持 bracketed paste（换行替换为空格）。

## 模块划分

```
cli/src/
├── main.rs        # 参数解析、配置装配、TTY 判定、启动编排
├── line_mode.rs   # 现有非 TTY 行模式循环（抽离）
├── command.rs     # 斜杠命令：解析、元数据、格式化、共享执行
├── editor.rs      # LineEditor：光标、编辑键、历史、掩码、粘贴
├── palette.rs     # 命令过滤与选择状态
├── terminal.rs    # TerminalGuard + LiveRegion 内联渲染器
├── init.rs        # 首启/`init` 向导（箭头选择 + 掩码输入）
├── configure.rs   # 保留行式向导，作为非 TTY 回退；改为路径参数化
└── repl.rs        # 内联对话事件循环、turn 任务、取消对账、spinner
```

删除 `tui.rs` 与 `ratatui` 依赖。

## 关键设计

### 1. 内联渲染（terminal.rs）

- `TerminalGuard`：进入 raw mode + bracketed paste，`Drop` 恢复；注册 panic hook 兜底恢复。
- `LiveRegion { prev_rows, width }`：只负责底部活区（输入行 + 状态行 + palette 行）。
- 重绘：`MoveUp(prev_rows)` → `MoveToColumn(0)` → `Clear(FromCursorDown)` → 输出新帧 → 按光标位置 `MoveUp/MoveToColumn`。
- 每行按终端宽度与 `unicode_width::UnicodeWidthChar` 硬折行（CJK 宽 2、组合符宽 0），据此计算总行数与光标坐标；`prev_rows` 必须 clamp 到 `height-1`。
- `print_above(block)`：先清活区，打印已完成消息（确保换行进 scrollback），再重绘活区。
- 窗口 resize 时 `Clear(All)` 并重算宽度；palette 行数变化只改变 `prev_rows`。
- 颜色/样式统一用 `crossterm::style`，每行结束 `ResetColor`。

### 2. 对话事件流（repl.rs）

```rust
enum Phase { Submitting, Scoring, Streaming, Finishing }
enum Tone { User, Coach, System, Error, Dim }

struct TurnEvent { id: u64, kind: TurnEventKind }
enum TurnEventKind {
    Phase(Phase),
    Report(ScoreReport),
    Tokens(String),
    Block(Tone, String),
    Done,
    Failed(String),
}

struct ActiveTurn {
    id: u64,
    join: tokio::task::JoinHandle<()>,
    started: Instant,
    phase: Phase,
    pending_tokens: String,
    answer: String,
}
```

- turn 任务复刻现有 `run_turn` 链路：`submit → score_answer → chat_stream → next_turn`，只通过 `mpsc` 发事件，不直接写 stdout。
- 主循环 `tokio::select!`：crossterm `event::poll(80ms)`（spawn_blocking）+ `rx.recv()` + 100ms tick。
- 所有事件带 `TurnId`；`abort` 后迟到的旧事件直接丢弃。
- 流式：评分阶段在活区显示 spinner；首个 token 到达后清活区、打印老师消息头，之后直接写 token（按 50ms 节流 flush），结束后换行并恢复输入区。
- 忙碌时不接受输入；键盘只响应 Esc / Ctrl+C。

### 3. 中断与状态对账

- Esc / Ctrl+C 中断：`join.abort()` 并 `await` 确认结束，然后以 `service.snapshot()` 为准对账：
  - `AwaitingScore`：保留上次回答，提示 `/retry` 或 `/reset`；
  - `TurnComplete`（反馈流中被中断）：调用 `service.next_turn()`，提示「已中断反馈，进入下一轮」；
  - `NeedsCorrection` / `Idle`：回到输入。
- 不信任本地 phase，也不假设 abort 发生在哪个 await 点。

### 4. 输入与命令面板（editor.rs / palette.rs / command.rs）

- `LineEditor`：逻辑单行 buffer + 字符光标 + 历史游标；掩码模式按显示宽度回显 `*`；粘贴换行转空格。
- 历史：内存 + 文件（默认与配置文件同目录 `history`，上限 500 行），启动读取，提交时追加；跳过空行和密钥输入，读写失败静默降级。
- `command.rs` 增加 `CommandSpec { name, args, desc, takes_args }` 与 `COMMANDS` 表，供 palette 前缀/子序列过滤。
- 统一执行层：`execute(cmd, ctx) -> CmdOutcome`，`cmd` 携带参数，`ctx` 含 service/config/topic/thresholds/config_path，返回 `Lines(Vec<(Tone, String)>)/Quit/NewTopic/ConfigureRequested/ConfigUpdated` 等；行模式与 REPL 共用，避免两套命令实现漂移。
- 保留并补齐命令：`/help /quit /topic /sessions /restore /low /retry /reset /status /config /configure`，新增 `/init`（重跑向导）。

### 5. 初始化向导（init.rs / configure.rs）

- `init::run_at(base, path) -> Option<Config>`：供应商箭头选择 → 文本字段（复用 `LineEditor`）→ `build_provider_config` 校验（失败就地重试）→ `save_config_file_at`。
- 主密钥：TTY 向导直接 `core_ensure_master_key()` 自动生成并提示，不再打断问答；非 TTY 保留现有询问逻辑。
- `configure.rs` 保留行式实现，仅把保存改为路径参数化，供非 TTY 使用。
- `/configure` 在 REPL 中暂停活区、复用同一向导，成功后 `set_thresholds` 并更新内存配置。

### 6. 主流程（main.rs）

- 参数：保留 `--config/--topic/--no-tui/-h/--help/-V/--version`；新增位置子命令 `init`。
- TTY：banner → 缺配置则向导 → 加载配置 → 无 `--topic` 则内联询问话题 → `start_session` → REPL。
- 非 TTY 或 `--no-tui`：沿用抽离后的行模式，行为与现在一致。
- 所有保存/历史路径都以实际加载的配置路径为基准（`--config` 不再写回默认路径）。

## 实施步骤

1. `cli/Cargo.toml`：移除 `ratatui`；新增 `unicode-width = "0.2"`；tokio features 增加 `time`、`sync`。
2. `core/src/config.rs` 新增 `save_config_file_at(config, path)`，`save_config_file` 委托之；`core/src/lib.rs` 导出。
3. 抽取 `command.rs`（解析 + 元数据 + 格式化 + execute）与 `line_mode.rs`，先保证行模式回归通过。
4. 新建 `editor.rs`、`palette.rs` 与单元测试（编辑、历史、掩码、过滤、折行与光标）。
5. 新建 `terminal.rs`：guard、活区、折行/行数、`print_above`。
6. 新建 `repl.rs`：事件循环、turn 任务、节流、spinner、中断对账。
7. 新建 `init.rs`，改造 `configure.rs` 为路径参数化。
8. 改 `main.rs` 接入 banner、`init` 子命令、TTY/非 TTY 分支；删除 `tui.rs`。
9. 更新 README 的 CLI 使用说明与命令列表。
10. 构建、测试与手工验收。

## 验证

- `cd cli && cargo test`：新增 editor/palette/wrap/command 单测。
- `cd core && cargo test`：确认 `save_config_file_at` 不破坏现有行为。
- 非 TTY 冒烟：
  `printf 'my topic\n/status\n/help\n/quit\n' | cargo run -- --no-tui --config /tmp/opensay-test.json`
- PTY 手工清单：首启选供应商、掩码 Key、`/` 面板与 Tab/Enter、↑↓ 历史、长 CJK 折行、resize、评分中 Esc 后 `/retry`、反馈中 Esc 自动 `next_turn`、`opensay init`、`--config` 路径下配置与历史落盘。
- 回归：现有 `chat_stream/score_answer/next_turn` 行为与错误提示保持一致。

## 风险

- `MoveUp` 不会自动滚动，活区行数必须 clamp；resize 后 `prev_rows` 归零。
- 宽字符与 ANSI 样式需分开计宽。
- `abort` 只是 drop future，可能已推进状态机，必须以 `snapshot()` 对账。
- raw mode 必须由 `Drop` 守卫 + panic hook 恢复，否则终端会残留异常状态。
- 流式输出与活区不能同时占用同一行；采用「流式时隐藏活区、结束后恢复」规避。
- 历史文件可能损坏或无权限，需静默降级且绝不记录密钥。
