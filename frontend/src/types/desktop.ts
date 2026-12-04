/** 桌面端命令返回类型。字段与 core/src 的 Rust 结构一一对应（snake_case）。 */

export type PracticeState = 'idle' | 'awaiting_score' | 'needs_correction' | 'turn_complete';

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

export interface MachineSnapshot {
  state: PracticeState;
  attempts: number;
  max_attempts: number;
  attempts_remaining: number;
  last_report: ScoreReport | null;
  history: Array<{
    seq: number;
    action: string;
    to: PracticeState;
    attempts: number;
    total?: number | null;
    verdict?: string | null;
    note: string;
  }>;
}

export interface Session {
  id: string;
  topic: string;
  config_version: string;
  started_at: number;
}

export interface ErrorPayload {
  code: string;
  message: string;
  retryable: boolean;
}

export interface ChatMessage {
  role: 'system' | 'user' | 'assistant';
  content: string;
}
