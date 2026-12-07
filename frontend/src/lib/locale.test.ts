import { describe, expect, it } from 'vitest';
import { localeOf } from './locale';

describe('localeOf', () => {
  it('把四种目标语言映射到 BCP-47', () => {
    expect(localeOf('en')).toBe('en-US');
    expect(localeOf('ja')).toBe('ja-JP');
    expect(localeOf('de')).toBe('de-DE');
    expect(localeOf('es')).toBe('es-ES');
  });

  it('保留英语口音变体', () => {
    expect(localeOf('en-GB')).toBe('en-GB');
    expect(localeOf('en-US')).toBe('en-US');
  });

  it('未知代码返回 undefined，由调用方兜底', () => {
    expect(localeOf('fr')).toBeUndefined();
  });
});
