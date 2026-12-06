import { describe, expect, it } from 'vitest';
import {
  authoritativeVerdict,
  lastScoreTransition,
  reportFromScore,
  wasReleased,
} from './verdict';
import type { MachineSnapshot, ScoreRecord, Transition } from '../types/desktop';

function transition(over: Partial<Transition> = {}): Transition {
  return {
    seq: 1,
    from: 'awaiting_score',
    action: 'apply_score',
    to: 'turn_complete',
    attempts: 1,
    total: 90,
    verdict: 'confirmed',
    note: '达到确认线，本轮完成',
    ...over,
  };
}

function snapshot(history: Transition[]): MachineSnapshot {
  return {
    state: 'turn_complete',
    round: 1,
    prompt: '',
    attempts: 1,
    max_attempts: 3,
    attempts_remaining: 2,
    last_report: null,
    history,
  };
}

describe('authoritativeVerdict', () => {
  it('history 为空时没有判定', () => {
    expect(authoritativeVerdict(snapshot([]))).toBeNull();
  });

  it('没有 apply_score 转移时没有判定', () => {
    const history = [
      transition({ seq: 1, action: 'reset', to: 'idle', verdict: null, total: null }),
      transition({ seq: 2, action: 'submit_answer', to: 'awaiting_score', verdict: null, total: null }),
    ];
    expect(authoritativeVerdict(snapshot(history))).toBeNull();
  });

  it('取最后一次 apply_score 转移的 verdict', () => {
    const history = [
      transition({ seq: 1, verdict: 'needs_correction', to: 'needs_correction' }),
      transition({ seq: 2, verdict: 'confirmed' }),
    ];
    expect(authoritativeVerdict(snapshot(history))).toBe('confirmed');
  });

  it('后一次打分覆盖前一次', () => {
    const history = [
      transition({ seq: 1, verdict: 'needs_correction', to: 'needs_correction' }),
      transition({ seq: 2, verdict: 'auto_passed' }),
    ];
    expect(authoritativeVerdict(snapshot(history))).toBe('auto_passed');
  });

  it('转移上没有 verdict 时返回 null', () => {
    expect(authoritativeVerdict(snapshot([transition({ verdict: null })]))).toBeNull();
  });

  it('快照为空时返回 null', () => {
    expect(authoritativeVerdict(null)).toBeNull();
    expect(authoritativeVerdict(undefined)).toBeNull();
  });
});

describe('lastScoreTransition', () => {
  it('找到最后一次打分转移', () => {
    const last = transition({ seq: 7 });
    const history = [transition({ seq: 1 }), last];
    expect(lastScoreTransition(snapshot(history))?.seq).toBe(7);
  });

  it('没有打分转移时返回 null', () => {
    expect(lastScoreTransition(snapshot([]))).toBeNull();
  });
});

describe('wasReleased', () => {
  it('已放行到本轮完成但判定仍是需要修改', () => {
    const history = [transition({ to: 'turn_complete', verdict: 'needs_correction' })];
    expect(wasReleased(snapshot(history))).toBe(true);
  });

  it('达标放行不算最佳努力放行', () => {
    const history = [transition({ to: 'turn_complete', verdict: 'confirmed' })];
    expect(wasReleased(snapshot(history))).toBe(false);
  });

  it('仍在待修改状态时不算放行', () => {
    const history = [transition({ to: 'needs_correction', verdict: 'needs_correction' })];
    expect(wasReleased(snapshot(history))).toBe(false);
  });

  it('没有打分转移时不算放行', () => {
    expect(wasReleased(snapshot([]))).toBe(false);
  });
});

describe('reportFromScore', () => {
  it('保留后端落库的判定', () => {
    const score: ScoreRecord = {
      id: 'score-1',
      turn_id: 'turn-1',
      attempt: 2,
      total: 72,
      verdict: 'needs_correction',
      dimensions: [{ name: '语法', score: 72, weight: 1, comment: null }],
      model_id: 'test-model',
      created_at: 0,
    };
    const { report, verdict } = reportFromScore(score);
    expect(verdict).toBe('needs_correction');
    expect(report.total).toBe(72);
    expect(report.dimensions).toHaveLength(1);
    expect(report.comments).toEqual([]);
  });
});
