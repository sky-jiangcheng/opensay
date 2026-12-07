import { describe, expect, it } from 'vitest';
import { de } from './de';
import { en } from './en';
import { es } from './es';
import { familyDe, familyEn, familyEs, familyJa, familyZh } from './family';
import { ja } from './ja';
import { zh } from './zh';

/** 取出文案里的 `{name}` 占位符，排序后拼成字符串，便于逐条比对。 */
const vars = (text: string): string =>
  [...text.matchAll(/\{(\w+)\}/g)]
    .map((m) => m[1])
    .sort()
    .join(',');

describe('i18n 字典', () => {
  it('五种语言的占位符与中文一致', () => {
    const dicts: Array<[string, Record<keyof typeof zh, string>]> = [
      ['en', en],
      ['ja', ja],
      ['de', de],
      ['es', es],
    ];
    for (const key of Object.keys(zh) as Array<keyof typeof zh>) {
      for (const [lang, dict] of dicts) {
        // 占位符写错一个，界面上就会露出 {msg} 这样的原文。
        expect(vars(dict[key]), `${lang}:${key}`).toBe(vars(zh[key]));
      }
    }
  });

  it('家族文案的占位符也逐条对齐', () => {
    const dicts = [familyEn, familyJa, familyDe, familyEs];
    for (const key of Object.keys(familyZh)) {
      for (const dict of dicts) {
        expect(dict[key], `缺少 ${key}`).toBeTruthy();
        expect(vars(dict[key]), key).toBe(vars(familyZh[key]));
      }
    }
  });
});
