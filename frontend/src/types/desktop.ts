/** 桌面端命令返回类型。字段与 core/src 的 Rust 结构一一对应（snake_case）。 */

export type PracticeState = 'idle' | 'awaiting_score' | 'needs_correction' | 'turn_complete';

/** 练习状态机的动作，镜像 core/src/state.rs 的 `PracticeAction`。 */
export type PracticeAction = 'submit_answer' | 'apply_score' | 'next_turn' | 'reset';

/** 打分判定，镜像 core/src/scoring.rs 的 `Verdict`。判定由后端给出，前端不重算。 */
export type Verdict = 'needs_correction' | 'confirmed' | 'auto_passed';

export interface DimensionScore {
  name: string;
  score: number;
  weight: number;
  comment?: string | null;
}

export interface ScoreReport {
  dimensions: DimensionScore[];
  total: number;
  comments: string[];
}

/** 一次状态转移的记录，镜像 core/src/state.rs 的 `Transition`。 */
export interface Transition {
  seq: number;
  from: PracticeState;
  action: PracticeAction;
  to: PracticeState;
  attempts: number;
  total?: number | null;
  verdict?: Verdict | null;
  note: string;
}

export interface MachineSnapshot {
  state: PracticeState;
  round: number;
  /** 当前轮要回答的问题；首轮为话题，后续为老师追问。 */
  prompt: string;
  attempts: number;
  max_attempts: number;
  attempts_remaining: number;
  last_report: ScoreReport | null;
  history: Transition[];
}

export interface Session {
  id: string;
  topic: string;
  config_version: string;
  started_at: number;
  pinned: boolean;
}

/** 会话列表排序方式；置顶会话始终优先。 */
export type SessionSort = 'recent' | 'oldest' | 'topic';

/** 会话列表筛选条件，可与关键词搜索组合。 */
export type SessionFilter = 'all' | 'pinned' | 'low_score' | 'recent';

export interface TurnRecord {
  id: string;
  session_id: string;
  ordinal: number;
  prompt: string;
  state: PracticeState;
  attempts: number;
  created_at: number;
}

export interface MessageRecord {
  id: string;
  turn_id: string;
  role: 'user' | 'assistant';
  content: string;
  created_at: number;
}

export interface ScoreRecord {
  id: string;
  turn_id: string;
  attempt: number;
  total: number;
  /** 后端落库的权威判定。 */
  verdict: Verdict;
  dimensions: DimensionScore[];
  model_id: string;
  created_at: number;
}

/** 错题本条目：低分轮次、最近一次打分与所属话题。 */
export interface MistakeItem {
  turn: TurnRecord;
  score: ScoreRecord | null;
  topic: string;
}

/** 长期进步视图里的单次打分。 */
export interface ProgressScore {
  at: number;
  total: number;
  dimensions: DimensionScore[];
}

/** 跨会话的长期进步数据；scores 按时间升序。 */
export interface ProgressOverview {
  sessions: number;
  turns: number;
  scores: ProgressScore[];
}

export interface SessionHistory {
  turns: TurnRecord[];
  messages: MessageRecord[];
  scores: ScoreRecord[];
}

/** 导出结果：推荐文件名 + 内容（Markdown 或 JSON 文本）。 */
export interface SessionExport {
  filename: string;
  content: string;
}

export interface ErrorPayload {
  code: string;
  message: string;
  retryable: boolean;
}

/** 一次语音识别结果。 */
export interface AsrResult {
  text: string;
  confidence?: number | null;
  engine: string;
}

/** 局域网只读服务状态。 */
export interface LanStatus {
  running: boolean;
  url: string | null;
  code: string | null;
}

export interface ChatMessage {
  role: 'system' | 'user' | 'assistant';
  content: string;
}
