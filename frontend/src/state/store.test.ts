import { describe, expect, it } from 'vitest';
import { thresholds } from './store';
import type { Config } from '../types/config';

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
  it('无配置时回退到 Rust Thresholds::default() 的 85 / 90 / 3', () => {
    expect(thresholds(null)).toEqual({ confirm: 85, auto: 90, max: 3 });
  });

  it('读取配置里的阈值', () => {
    expect(thresholds(configWith(70, 80, 5))).toEqual({ confirm: 70, auto: 80, max: 5 });
  });

  it('兜底值与 Rust core/src/config.rs 的默认值一致', () => {
    const fallback = thresholds(null);
    expect(fallback.confirm).toBe(85);
    expect(fallback.auto).toBe(90);
    expect(fallback.max).toBe(3);
  });
});
