/**
 * 奖牌与等级：把练习成绩变成看得见的成长。
 *
 * 规则只有三条，但必须写死在这里，前后端与界面共用同一份口径：
 * - **奖牌**看单次得分：达到放行线给皇冠，之后按分数档给金 / 银 / 铜；
 * - **等级**看累计总分：每 100 分升一级；
 * - **通关**指这一轮被放行（自动放行或达标），拿到的是皇冠。
 */
import type { ProgressScore, Verdict } from '../types/desktop';

/** 奖牌档位。皇冠最高，其次金、银、铜。 */
export type MedalTier = 'crown' | 'gold' | 'silver' | 'bronze' | 'none';

export interface Medal {
  tier: MedalTier;
  score: number;
}

/** 每一级需要的累计总分。 */
export const LEVEL_STEP = 100;

/** 各奖牌档位的分数下界（皇冠下界由达标线决定，动态）。 */
export const MEDAL_MIN = {
  gold: 80,
  silver: 70,
  bronze: 60,
} as const;

/**
 * 单次得分对应的奖牌。
 *
 * `passLine` 是本轮的达标线：够线即通关，给皇冠；
 * 没够线但分数不低，也给一枚按分数算的奖牌——练了就有反馈。
 */
export function medalFor(score: number, passLine = 85): MedalTier {
  if (score >= passLine) return 'crown';
  return medalBelowPass(score);
}

/** 不看达标线、只按分数档给奖牌（不含皇冠）。 */
export function medalBelowPass(score: number): Exclude<MedalTier, 'crown' | 'none'> | 'none' {
  if (score >= MEDAL_MIN.gold) return 'gold';
  if (score >= MEDAL_MIN.silver) return 'silver';
  if (score >= MEDAL_MIN.bronze) return 'bronze';
  return 'none';
}

/**
 * 这一轮算不算通关（拿皇冠）。
 *
 * 以后端给出的判定为准：自动放行与确认达标都算通关，
 * 判定缺失时才退回「分数够达标线」。
 */
export function isCleared(
  verdict: Verdict | null | undefined,
  score: number,
  passLine = 85,
): boolean {
  if (verdict === 'auto_passed' || verdict === 'confirmed') return true;
  if (verdict === 'needs_correction') return false;
  return score >= passLine;
}

/** 累计总分换算成等级：从 1 级起，每 {@link LEVEL_STEP} 分升一级。 */
export function levelFor(totalScore: number): number {
  if (!Number.isFinite(totalScore) || totalScore <= 0) return 1;
  return Math.floor(totalScore / LEVEL_STEP) + 1;
}

/** 距离下一级还差多少分；已经是当前最高级时返回 0。 */
export function toNextLevel(totalScore: number): number {
  const inLevel = totalScore % LEVEL_STEP;
  return inLevel === 0 ? LEVEL_STEP : LEVEL_STEP - inLevel;
}

/** 一次练习的战绩：等级、奖牌收集、最好成绩。 */
export interface Awards {
  level: number;
  /** 每一档奖牌拿到几次，按 crown → bronze 排列。 */
  medals: Record<Exclude<MedalTier, 'none'>, number>;
  /** 历史最高分。 */
  best: number;
  /** 拿到过皇冠的次数，也就是通关次数。 */
  crowns: number;
  total: number;
}

const EMPTY_MEDALS: Record<Exclude<MedalTier, 'none'>, number> = {
  crown: 0,
  gold: 0,
  silver: 0,
  bronze: 0,
};

/**
 * 从历史打分汇总奖牌与等级。
 *
 * 通关数用落库的判定（`verdict`）来数，不用分数反推：
 * 达标线会随配置变动，早期的分数拿现在的线去比会算错。
 */
export function awardsFrom(
  scores: ProgressScore[],
  passLine = 85,
): Awards {
  const medals = { ...EMPTY_MEDALS };
  let total = 0;
  let best = 0;
  for (const s of scores) {
    total += s.total;
    if (s.total > best) best = s.total;
    const tier: MedalTier = isCleared(s.verdict, s.total, passLine)
      ? 'crown'
      : medalBelowPass(s.total);
    if (tier !== 'none') medals[tier] += 1;
  }
  return {
    level: levelFor(total),
    medals,
    best,
    crowns: medals.crown,
    total,
  };
}

/** 奖牌档位从高到低的顺序，界面按这个顺序摆。 */
export const MEDAL_ORDER: Array<Exclude<MedalTier, 'none'>> = [
  'crown',
  'gold',
  'silver',
  'bronze',
];
