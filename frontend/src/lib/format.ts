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

/** 会话分组的日期：中文用「M月D日」，英文用「MMM D」。 */
export function monthDayLabel(d: Date, lang: Lang): string {
  if (lang === 'en') {
    return new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(d);
  }
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}

/**
 * 会话分组的短日期：英文用 M/D，中文沿用 M/D。
 * 英文下不再复用 monthDayLabel 的「Mar 5」，否则长短两版完全一样。
 */
export function monthDayShort(d: Date, lang: Lang): string {
  if (lang === 'en') {
    return new Intl.DateTimeFormat('en', { month: 'numeric', day: 'numeric' }).format(d);
  }
  return `${d.getMonth() + 1}/${d.getDate()}`;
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
