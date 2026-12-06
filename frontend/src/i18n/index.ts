/**
 * 桌面 UI 的语言切换与文案查表。
 * 只负责界面文案，不含业务规则；后端返回的 message 不经过这里。
 */
import { en } from './en';
import { zh } from './zh';
import { familyEn, familyZh } from './family';
import type { Lang } from '../lib/types';

export type { Lang };

const LANG_KEY = 'opensay.uiLang';

let current: Lang = 'zh';

/** 家族文案单独成表，合并进来即可，不污染主字典。 */
const zhAll: Record<string, string> = { ...zh, ...familyZh };
const enAll: Record<string, string> = { ...en, ...familyEn };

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
  if (raw === 'zh' || raw === 'en') return raw;
  const lang = typeof navigator === 'undefined' ? '' : navigator.language.toLowerCase();
  return lang.startsWith('zh') ? 'zh' : 'en';
}

export function setLang(lang: Lang): void {
  current = lang;
  writeStored(LANG_KEY, lang);
  if (typeof document === 'undefined') return;
  document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
  document.title = t('app.title');
}

export function getLang(): Lang {
  return current;
}

/** 支持 `{name}` 插值；键缺失时回退中文，再回退键本身。 */
export function t(key: string, vars: Record<string, string | number> = {}): string {
  const dict = current === 'en' ? enAll : zhAll;
  const template = dict[key] ?? zhAll[key] ?? key;
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    Object.prototype.hasOwnProperty.call(vars, name) ? String(vars[name]) : match,
  );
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
