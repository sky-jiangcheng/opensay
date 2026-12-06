/**
 * 奖牌与等级的单元测试。
 *
 * 这套规则会直接显示在用户面前（等级、奖牌、通关皇冠），
 * 口径必须稳定：改了规则就要同步改这里。
 */
import { describe, expect, it } from 'vitest';
import {
  LEVEL_STEP,
  awardsFrom,
  isCleared,
  levelFor,
  medalBelowPass,
  medalFor,
  toNextLevel,
} from './awards';
import type { ProgressScore, Verdict } from '../types/desktop';

function score(total: number, verdict: Verdict = 'confirmed'): ProgressScore {
  return { at: 0, total, dimensions: [], verdict };
}

describe('medalFor', () => {
  it('达到达标线就是皇冠', () => {
    expect(medalFor(85, 85)).toBe('crown');
    expect(medalFor(97, 85)).toBe('crown');
  });

  it('够线以下按分数档给奖牌', () => {
    expect(medalFor(84, 85)).toBe('gold');
    expect(medalFor(79, 85)).toBe('silver');
    expect(medalFor(75, 85)).toBe('silver');
    expect(medalFor(62, 85)).toBe('bronze');
  });

  it('分数太低没有奖牌', () => {
    expect(medalFor(59, 85)).toBe('none');
  });

  it('达标线按配置走', () => {
    expect(medalFor(80, 80)).toBe('crown');
    expect(medalFor(80, 85)).toBe('gold');
  });
});

describe('medalBelowPass', () => {
  it('只按分数档给奖牌，永远不给皇冠', () => {
    expect(medalBelowPass(99)).toBe('gold');
    expect(medalBelowPass(84)).toBe('gold');
    expect(medalBelowPass(70)).toBe('silver');
    expect(medalBelowPass(60)).toBe('bronze');
    expect(medalBelowPass(59)).toBe('none');
  });
});

describe('isCleared', () => {
  it('自动放行与确认达标都算通关', () => {
    expect(isCleared('auto_passed', 90)).toBe(true);
    expect(isCleared('confirmed', 85)).toBe(true);
  });

  it('需要修改不算通关，哪怕分数够高', () => {
    expect(isCleared('needs_correction', 92)).toBe(false);
  });

  it('判定缺失时按达标线兜底', () => {
    expect(isCleared(null, 90, 85)).toBe(true);
    expect(isCleared(undefined, 80, 85)).toBe(false);
  });
});

describe('levelFor', () => {
  it('零分也是 1 级', () => {
    expect(levelFor(0)).toBe(1);
  });

  it('每满一百分升一级', () => {
    expect(levelFor(LEVEL_STEP)).toBe(2);
    expect(levelFor(LEVEL_STEP * 3)).toBe(4);
  });

  it('非法输入回落到 1 级', () => {
    expect(levelFor(Number.NaN)).toBe(1);
    expect(levelFor(-10)).toBe(1);
  });
});

describe('toNextLevel', () => {
  it('算出还差多少分升级', () => {
    expect(toNextLevel(0)).toBe(LEVEL_STEP);
    expect(toNextLevel(40)).toBe(60);
    expect(toNextLevel(100)).toBe(LEVEL_STEP);
  });
});

describe('awardsFrom', () => {
  it('汇总等级、奖牌与最好成绩', () => {
    // 判定按后端口径给：达标的才是 confirmed / auto_passed。
    const awards = awardsFrom(
      [
        score(90, 'auto_passed'),
        score(75, 'needs_correction'),
        score(62, 'needs_correction'),
        score(40, 'needs_correction'),
      ],
      85,
    );
    expect(awards.best).toBe(90);
    expect(awards.total).toBe(267);
    expect(awards.level).toBe(levelFor(267));
    expect(awards.medals.crown).toBe(1);
    expect(awards.medals.gold).toBe(0);
    expect(awards.medals.silver).toBe(1);
    expect(awards.medals.bronze).toBe(1);
    expect(awards.crowns).toBe(1);
  });

  it('通关数按判定算，不按分数反推', () => {
    // 分数够线但判定是「需要修改」——不算通关，只算金牌。
    const awards = awardsFrom([score(90, 'needs_correction')], 85);
    expect(awards.medals.crown).toBe(0);
    expect(awards.medals.gold).toBe(1);
    expect(awards.crowns).toBe(0);
  });

  it('没有记录时是一级零奖牌', () => {
    const awards = awardsFrom([], 85);
    expect(awards.level).toBe(1);
    expect(awards.best).toBe(0);
    expect(awards.crowns).toBe(0);
    expect(awards.medals.gold).toBe(0);
  });
});
