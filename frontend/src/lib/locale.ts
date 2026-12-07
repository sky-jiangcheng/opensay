/**
 * 目标语种 → BCP-47 的唯一映射。
 *
 * TTS 与 ASR 都要用：朗读设 `utterance.lang`，识别设 `SpeechRecognition.lang`。
 * 两张表分开写迟早会漂（一边有 ja 一边没有），所以只留一份。
 *
 * 界面语言（`Lang`）与配置里的 `ui_language`（BCP-47）也在这里对表：
 * 前者只决定前端字典，后者要写进共享配置，多一处手写就会多一处错。
 */

import type { UiLanguage } from '../types/config';
import type { Lang } from './types';

/** 配置里的 `app.language` → 朗读/识别用的 BCP-47。 */
export const LANG_BY_CODE: Record<string, string> = {
  en: 'en-US',
  'en-US': 'en-US',
  'en-GB': 'en-GB',
  ja: 'ja-JP',
  de: 'de-DE',
  es: 'es-ES',
};

/** 把语种代码归一成 BCP-47；未知代码返回 undefined，由调用方决定兜底。 */
export function localeOf(code: string): string | undefined {
  return LANG_BY_CODE[code];
}

/** 界面语言 → 配置里的 `app.ui_language`。 */
export const UI_LANGUAGE_BY_LANG: Record<Lang, UiLanguage> = {
  zh: 'zh-CN',
  en: 'en-US',
  ja: 'ja-JP',
  de: 'de-DE',
  es: 'es-ES',
};

/** 配置里的 `app.ui_language` → 界面语言；带地区后缀也认（`en-GB` → `en`）。 */
export function langOfUiLanguage(code: string | null | undefined): Lang | undefined {
  if (!code) return undefined;
  const base = code.split('-')[0];
  const hit = (Object.keys(UI_LANGUAGE_BY_LANG) as Lang[]).find((lang) => lang === base);
  return hit;
}
