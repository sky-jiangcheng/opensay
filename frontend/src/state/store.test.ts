import { describe, expect, it } from 'vitest';
import { isSnapshot, thresholds } from './store';
import type { Config } from '../types/config';
import type { MachineSnapshot } from '../types/desktop';

/** 造一份只关心阈值的配置；其余字段与阈值读取无关。 */
function configWith(confirm: number, auto: number, max: number): Config {
  return {
    version: 'test',
    app: { name: 'opensay', persona: 'encouraging', language: 'en' },
    model: {
      source: 'local',
      base_url: '',
      model_id: 'test-model',
      temperature: 0.3,
      max_tokens: 1024,
      timeout_secs: 60,
    },
    tts: { engine: 'browser', enabled: true, voice: null, rate: 1, pitch: 1 },
    asr: { engine: 'browser', enabled: true, language: null },
    correction: {
      persona: 'encouraging',
      rubric: { dimensions: [{ name: '语法', weight: 1 }] },
      thresholds: { confirm_score: confirm, auto_pass_score: auto, max_attempts: max },
    },
    persistence: { db_path: '', history_limit: 50 },
  };
}

describe('thresholds', () => {
  it('无配置时回退到 Rust Thresholds::default() 的 85 / 90 / 1', () => {
    expect(thresholds(null)).toEqual({ confirm: 85, auto: 90, max: 1 });
  });

  it('读取配置里的阈值', () => {
    expect(thresholds(configWith(70, 80, 5))).toEqual({ confirm: 70, auto: 80, max: 5 });
  });

  it('兜底值与 Rust core/src/config.rs 的默认值一致', () => {
    const fallback = thresholds(null);
    expect(fallback.confirm).toBe(85);
    expect(fallback.auto).toBe(90);
    expect(fallback.max).toBe(1);
  });
});

/**
 * 快照校验。
 *
 * 这条守卫挡住的是一类真实的卡死：IPC 回传 null 或结构不对的值时，
 * 下一行读 `last_report` 会抛未捕获异常，整个回合静默停住。
 */
describe('isSnapshot', () => {
  function snapshot(): MachineSnapshot {
    return {
      state: 'needs_correction',
      round: 1,
      prompt: 'hello',
      attempts: 1,
      max_attempts: 3,
      attempts_remaining: 2,
      last_report: null,
      history: [],
    };
  }

  it('正常快照通过校验', () => {
    expect(isSnapshot(snapshot())).toBe(true);
  });

  it('null 与 undefined 不通过', () => {
    expect(isSnapshot(null)).toBe(false);
    expect(isSnapshot(undefined)).toBe(false);
  });

  it('非对象不通过', () => {
    expect(isSnapshot(42)).toBe(false);
    expect(isSnapshot('state')).toBe(false);
  });

  it('结构不对不通过', () => {
    expect(isSnapshot({})).toBe(false);
    expect(isSnapshot({ state: 'idle' })).toBe(false);
    expect(isSnapshot({ state: 'idle', history: 'nope' })).toBe(false);
  });
});
