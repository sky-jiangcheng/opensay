/** 练习状态机，镜像 core/src/state.rs。 */

import type { Thresholds } from '../types/config';
import { isPass, verdictOf, type ScoreReport, type Verdict } from './scoring';

export type PracticeState = 'idle' | 'awaiting_score' | 'needs_correction' | 'turn_complete';
export type PracticeAction = 'submit_answer' | 'apply_score' | 'next_turn' | 'reset';

export interface Transition {
  seq: number;
  from: PracticeState;
  action: PracticeAction;
  to: PracticeState;
  attempts: number;
  total?: number;
  verdict?: Verdict;
  note: string;
}

export interface MachineSnapshot {
  state: PracticeState;
  round: number;
  prompt: string;
  attempts: number;
  max_attempts: number;
  attempts_remaining: number;
  last_report: ScoreReport | null;
  history: Transition[];
}

export class StateError extends Error {
  readonly from: PracticeState;
  readonly action: PracticeAction;

  constructor(from: PracticeState, action: PracticeAction) {
    super(`非法状态转移：当前 ${from} 不接受动作 ${action}`);
    this.name = 'StateError';
    this.from = from;
    this.action = action;
  }
}

export class PracticeMachine {
  private state: PracticeState = 'idle';
  private attempts = 0;
  private lastReport: ScoreReport | null = null;
  private history: Transition[] = [];
  private seq = 0;

  constructor(private readonly thresholds: Thresholds) {}

  getState(): PracticeState {
    return this.state;
  }

  getAttempts(): number {
    return this.attempts;
  }

  getAttemptsRemaining(): number {
    return Math.max(0, this.thresholds.max_attempts - this.attempts);
  }

  getLastReport(): ScoreReport | null {
    return this.lastReport;
  }

  getHistory(): readonly Transition[] {
    return this.history;
  }

  snapshot(): MachineSnapshot {
    return {
      state: this.state,
      round: 1,
      prompt: '',
      attempts: this.attempts,
      max_attempts: this.thresholds.max_attempts,
      attempts_remaining: this.getAttemptsRemaining(),
      last_report: this.lastReport,
      history: [...this.history],
    };
  }

  submitAnswer(): Transition {
    if (this.state === 'idle') {
      this.attempts = 1;
      this.lastReport = null;
      return this.transition('submit_answer', 'awaiting_score', undefined, undefined, '首次提交，等待打分');
    }
    if (this.state === 'needs_correction') {
      this.attempts += 1;
      return this.transition(
        'submit_answer',
        'awaiting_score',
        undefined,
        undefined,
        `第 ${this.attempts} 次提交，等待重新打分`,
      );
    }
    throw new StateError(this.state, 'submit_answer');
  }

  applyScore(report: ScoreReport): Transition {
    if (this.state !== 'awaiting_score') {
      throw new StateError(this.state, 'apply_score');
    }

    const verdict = verdictOf(report, this.thresholds);
    this.lastReport = report;

    if (isPass(verdict)) {
      const note = verdict === 'auto_passed' ? '达到自动放行线，直接完成' : '达到确认线，本轮完成';
      return this.transition('apply_score', 'turn_complete', report.total, verdict, note);
    }

    if (this.attempts >= this.thresholds.max_attempts) {
      return this.transition(
        'apply_score',
        'turn_complete',
        report.total,
        verdict,
        '达到最大修改次数，按最佳努力放行',
      );
    }

    return this.transition(
      'apply_score',
      'needs_correction',
      report.total,
      verdict,
      `未达标，剩余 ${this.thresholds.max_attempts - this.attempts} 次修改机会`,
    );
  }

  nextTurn(): Transition {
    if (this.state !== 'turn_complete') {
      throw new StateError(this.state, 'next_turn');
    }
    this.attempts = 0;
    this.lastReport = null;
    return this.transition('next_turn', 'idle', undefined, undefined, '进入下一轮');
  }

  reset(): Transition {
    const from = this.state;
    this.state = 'idle';
    this.attempts = 0;
    this.lastReport = null;
    const record: Transition = {
      seq: ++this.seq,
      from,
      action: 'reset',
      to: 'idle',
      attempts: 0,
      note: '重置',
    };
    this.history.push(record);
    return record;
  }

  private transition(
    action: PracticeAction,
    to: PracticeState,
    total: number | undefined,
    verdict: Verdict | undefined,
    note: string,
  ): Transition {
    const from = this.state;
    this.state = to;
    const record: Transition = {
      seq: ++this.seq,
      from,
      action,
      to,
      attempts: this.attempts,
      total,
      verdict,
      note,
    };
    this.history.push(record);
    return record;
  }
}
