/**
 * 桌面 UI 的语言切换与文案查表。
 * 只负责界面文案，不含业务规则；后端返回的 message 不经过这里。
 */
import { de } from './de';
import { en } from './en';
import { es } from './es';
import { ja } from './ja';
import { zh } from './zh';
import { familyDe, familyEn, familyEs, familyJa, familyZh } from './family';
import type { Lang } from '../lib/types';

export type { Lang };

const LANG_KEY = 'opensay.uiLang';

let current: Lang = 'zh';

/** 家族文案单独成表，合并进来即可，不污染主字典。 */
const zhAll: Record<string, string> = { ...zh, ...familyZh };
const enAll: Record<string, string> = { ...en, ...familyEn };
const jaAll: Record<string, string> = { ...ja, ...familyJa };
const deAll: Record<string, string> = { ...de, ...familyDe };
const esAll: Record<string, string> = { ...es, ...familyEs };

/** 一种界面语言一张表；键缺失时按「当前语言 → 英文 → 中文 → 键名」回退。 */
const DICTS: Record<Lang, Record<string, string>> = {
  zh: zhAll,
  en: enAll,
  ja: jaAll,
  de: deAll,
  es: esAll,
};

/** 读取本地存储；无存储环境（单元测试）时返回 null。 */
function readStored(key: string): string | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** 写入本地存储；无存储环境时静默跳过。 */
function writeStored(key: string, value: string): void {
  try {
    if (typeof localStorage !== 'undefined') localStorage.setItem(key, value);
  } catch {
    // 隐私模式下写入会抛错，忽略即可。
  }
}

export function loadLang(): Lang {
  const raw = readStored(LANG_KEY);
  if (raw === 'zh' || raw === 'en' || raw === 'ja' || raw === 'de' || raw === 'es') return raw;
  const lang = typeof navigator === 'undefined' ? '' : navigator.language.toLowerCase();
  if (lang.startsWith('zh')) return 'zh';
  if (lang.startsWith('ja')) return 'ja';
  if (lang.startsWith('de')) return 'de';
  if (lang.startsWith('es')) return 'es';
  return 'en';
}

export function setLang(lang: Lang): void {
  current = lang;
  writeStored(LANG_KEY, lang);
  if (typeof document === 'undefined') return;
  document.documentElement.lang = {
    zh: 'zh-CN',
    en: 'en',
    ja: 'ja',
    de: 'de',
    es: 'es',
  }[lang];
  document.title = t('app.title');
}

export function getLang(): Lang {
  return current;
}

/** 支持 `{name}` 插值；键缺失时回退英文，再回退中文，最后回退键名。 */
export function t(key: string, vars: Record<string, string | number> = {}): string {
  const dict = DICTS[current] ?? enAll;
  const template = dict[key] ?? enAll[key] ?? zhAll[key] ?? key;
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    Object.prototype.hasOwnProperty.call(vars, name) ? String(vars[name]) : match,
  );
}

/**
 * 目标语言在界面上的名字（按界面语言）。
 *
 * 「作答语言」这类文案不能写死：界面是中文、目标是日语时，
 * 写成「用英文作答」就是错的。这里把 `app.language` 翻成当前界面语言的词。
 */
export function languageName(code?: string | null): string {
  const key = String(code ?? 'en');
  const dict = DICTS[current] ?? enAll;
  return dict[`language.${key}`] ?? dict[`language.${key.split('-')[0]}`] ?? key;
}

/**
 * 界面语言（母语）在界面上的名字。
 *
 * 翻译模式要说「用中文写」，这里把 `app.ui_language` 翻成当前界面语言的词。
 * 与 [`languageName`] 分开：一个是「要学的语言」，一个是「你读得最顺的语言」，
 * 两者在翻译模式下同时出现，用同一个函数取会混。
 */
export function uiLanguageName(code?: string | null): string {
  const key = String(code ?? 'zh-CN');
  const dict = DICTS[current] ?? enAll;
  return dict[`uilang.${key}`] ?? dict[`uilang.${key.split('-')[0]}`] ?? key;
}

/** 把带 `data-i18n*` 属性的静态节点填充为当前语言。 */
export function applyI18n(root: ParentNode = document): void {
  root.querySelectorAll<HTMLElement>('[data-i18n]').forEach((node) => {
    const key = node.dataset.i18n;
    if (key) node.textContent = t(key);
  });

  const attrs: Array<[string, string]> = [
    ['data-i18n-title', 'title'],
    ['data-i18n-placeholder', 'placeholder'],
    ['data-i18n-aria-label', 'aria-label'],
  ];
  for (const [dataAttr, attr] of attrs) {
    root.querySelectorAll<HTMLElement>(`[${dataAttr}]`).forEach((node) => {
      const key = node.getAttribute(dataAttr);
      if (key) node.setAttribute(attr, t(key));
    });
  }
}
