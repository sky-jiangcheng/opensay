/** 打分结果解析与判定，镜像 core/src/scoring.rs。 */

import type { Rubric, Thresholds } from '../types/config';

export interface DimensionScore {
  name: string;
  score: number;
  weight: number;
  /** Rust 侧是 Option<String>，序列化为 null 或省略。 */
  comment?: string | null;
}

export interface ScoreReport {
  dimensions: DimensionScore[];
  total: number;
  comments: string[];
}

export type Verdict = 'needs_correction' | 'confirmed' | 'auto_passed';

export function isPass(verdict: Verdict): boolean {
  return verdict !== 'needs_correction';
}

export function verdictOf(report: ScoreReport, thresholds: Thresholds): Verdict {
  if (report.total >= thresholds.auto_pass_score) return 'auto_passed';
  if (report.total >= thresholds.confirm_score) return 'confirmed';
  return 'needs_correction';
}

function clampScore(value: number): number {
  return Math.max(0, Math.min(100, Math.round(value)));
}

function stripCodeFence(raw: string): string {
  let s = raw.trim();
  if (s.startsWith('```')) s = s.slice(3).trimStart();
  if (s.startsWith('json')) s = s.slice(4).trimStart();
  if (s.endsWith('```')) s = s.slice(0, -3).trimEnd();
  return s;
}

export function weightedTotal(dimensions: DimensionScore[]): number {
  const weightSum = dimensions.reduce((acc, d) => acc + d.weight, 0);
  if (weightSum > 0) {
    const acc = dimensions.reduce((sum, d) => sum + d.weight * d.score, 0);
    return clampScore(acc / weightSum);
  }
  if (dimensions.length === 0) return 0;
  const acc = dimensions.reduce((sum, d) => sum + d.score, 0);
  return clampScore(acc / dimensions.length);
}

/**
 * 解析模型输出。容忍 markdown 代码块、`dimensions` / `scores` 字段差异与裸数组。
 * 权重一律以 rubric 为准。
 */
export function parseReport(raw: string, rubric: Rubric): ScoreReport {
  const parsed: unknown = JSON.parse(stripCodeFence(raw));

  let items: unknown[] = [];
  if (Array.isArray(parsed)) {
    items = parsed;
  } else if (parsed && typeof parsed === 'object') {
    const obj = parsed as Record<string, unknown>;
    const arr = obj.dimensions ?? obj.scores;
    if (Array.isArray(arr)) items = arr;
  }

  if (items.length === 0) {
    throw new Error('打分结果中没有任何评分维度');
  }

  const weightFor = (name: string): number =>
    rubric.dimensions.find((d) => d.name === name)?.weight ?? 0;

  const dimensions: DimensionScore[] = items.map((item) => {
    const rec = (item ?? {}) as Record<string, unknown>;
    const name = typeof rec.name === 'string' ? rec.name.trim() : '未命名维度';
    const score = clampScore(typeof rec.score === 'number' ? rec.score : 0);
    const comment = typeof rec.comment === 'string' ? rec.comment : undefined;
    return { name, score, weight: weightFor(name), comment };
  });

  return { dimensions, total: weightedTotal(dimensions), comments: [] };
}
