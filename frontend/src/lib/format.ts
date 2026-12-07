/** 时间格式化。全部是纯函数：不读 DOM，便于单测。 */
import type { Lang } from './types';

/** 当前时刻的 HH:MM。 */
export function clock(now: Date = new Date()): string {
  return `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
}

/** 时间戳对应的 HH:MM；时间戳非法时返回空串。 */
export function clockOf(ts: number): string {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return '';
  return clock(d);
}

/** 界面语言 → 日期格式用的 locale。少写一种语言就会掉回中文「12月4日」。 */
const DATE_LOCALE: Record<Lang, string> = {
  zh: 'zh-CN',
  en: 'en-US',
  ja: 'ja-JP',
  de: 'de-DE',
  es: 'es-ES',
};

/** 会话分组的日期：按界面语言的惯用格式（中文「3月5日」、英文「Mar 5」、德语「5. März」）。 */
export function monthDayLabel(d: Date, lang: Lang): string {
  if (Number.isNaN(d.getTime())) return '';
  return new Intl.DateTimeFormat(DATE_LOCALE[lang] ?? 'en-US', {
    month: 'short',
    day: 'numeric',
  }).format(d);
}

/**
 * 短日期（折线图坐标）：同样跟着界面语言走，不再固定成「M/D」。
 */
export function monthDayShort(d: Date, lang: Lang): string {
  if (Number.isNaN(d.getTime())) return '';
  return new Intl.DateTimeFormat(DATE_LOCALE[lang] ?? 'en-US', {
    month: 'numeric',
    day: 'numeric',
  }).format(d);
}

/** 本地时区的日期分组键，用于把同一天的记录放进同一个桶。 */
export function dayKey(d: Date): string {
  return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`;
}

/** 是否同一天（本地时区）。 */
export function isSameDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}
