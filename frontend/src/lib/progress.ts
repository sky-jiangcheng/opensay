/** 长期进步的聚合逻辑：纯函数，不碰 DOM，便于单测。 */
import { dayKey, monthDayLabel, monthDayShort } from './format';
import type { Lang } from './types';
import type { ProgressScore } from '../types/desktop';

export interface DailyAverage {
  /** 分组标题用的完整日期。 */
  label: string;
  /** 柱状图下方用的短日期。 */
  short: string;
  /** 当天平均分。 */
  avg: number;
  /** 当天打分次数。 */
  count: number;
}

/** 按本地时区分日聚合；只取最近 14 个有数据的日子。 */
export function dailyAverages(scores: ProgressScore[], lang: Lang): DailyAverage[] {
  const buckets = new Map<
    string,
    { at: number; label: string; short: string; sum: number; count: number }
  >();
  for (const score of scores) {
    const date = new Date(score.at);
    const key = dayKey(date);
    const bucket = buckets.get(key) ?? {
      at: score.at,
      label: monthDayLabel(date, lang),
      short: monthDayShort(date, lang),
      sum: 0,
      count: 0,
    };
    bucket.sum += score.total;
    bucket.count += 1;
    bucket.at = Math.min(bucket.at, score.at);
    buckets.set(key, bucket);
  }
  return Array.from(buckets.values())
    .sort((a, b) => a.at - b.at)
    .slice(-14)
    .map((b) => ({ label: b.label, short: b.short, avg: b.sum / b.count, count: b.count }));
}

/** 各评分维度的平均分。 */
export function dimensionAverages(
  scores: ProgressScore[],
): Array<{ name: string; avg: number }> {
  const map = new Map<string, { sum: number; count: number }>();
  for (const score of scores) {
    for (const dimension of score.dimensions) {
      const cur = map.get(dimension.name) ?? { sum: 0, count: 0 };
      cur.sum += dimension.score;
      cur.count += 1;
      map.set(dimension.name, cur);
    }
  }
  return Array.from(map.entries()).map(([name, v]) => ({ name, avg: v.sum / v.count }));
}
