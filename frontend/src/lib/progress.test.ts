import { describe, expect, it } from 'vitest';
import { dailyAverages, dimensionAverages } from './progress';
import type { ProgressScore } from '../types/desktop';

function score(at: Date, total: number, dimensions: ProgressScore['dimensions'] = []): ProgressScore {
  return { at: at.getTime(), total, dimensions, verdict: 'confirmed' };
}

describe('dailyAverages', () => {
  it('同一天的打分合并成一个平均分', () => {
    const rows = [
      score(new Date(2024, 2, 5, 9, 0), 60),
      score(new Date(2024, 2, 5, 20, 0), 80),
    ];
    const days = dailyAverages(rows, 'zh');
    expect(days).toHaveLength(1);
    expect(days[0].count).toBe(2);
    expect(days[0].avg).toBe(70);
  });

  it('按时间升序排列', () => {
    const rows = [
      score(new Date(2024, 2, 6, 9, 0), 90),
      score(new Date(2024, 2, 5, 9, 0), 50),
    ];
    const days = dailyAverages(rows, 'zh');
    expect(days.map((d) => d.avg)).toEqual([50, 90]);
  });

  it('最多保留最近 14 天', () => {
    const rows = Array.from({ length: 20 }, (_, i) =>
      score(new Date(2024, 2, 1 + i, 9, 0), 50 + i),
    );
    const days = dailyAverages(rows, 'zh');
    expect(days).toHaveLength(14);
    expect(days[0].avg).toBe(56);
    expect(days[13].avg).toBe(69);
  });

  it('标题与短日期跟随语言', () => {
    const rows = [score(new Date(2024, 2, 5, 9, 0), 70)];
    expect(dailyAverages(rows, 'zh')[0].label).toBe('3月5日');
    expect(dailyAverages(rows, 'en')[0].label).toBe('Mar 5');
    expect(dailyAverages(rows, 'en')[0].short).toBe('3/5');
  });

  it('没有打分时返回空数组', () => {
    expect(dailyAverages([], 'zh')).toEqual([]);
  });
});

describe('dimensionAverages', () => {
  it('按维度名聚合平均分', () => {
    const rows = [
      score(new Date(2024, 2, 5), 80, [{ name: '语法', score: 60, weight: 0.5 }]),
      score(new Date(2024, 2, 6), 80, [{ name: '语法', score: 80, weight: 0.5 }]),
    ];
    expect(dimensionAverages(rows)).toEqual([{ name: '语法', avg: 70 }]);
  });

  it('没有维度时返回空数组', () => {
    expect(dimensionAverages([])).toEqual([]);
  });
});
