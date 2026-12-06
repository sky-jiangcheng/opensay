import { describe, expect, it } from 'vitest';
import {
  clampSideWidth,
  parseSideWidth,
  SIDE_WIDTH_DEFAULT,
  SIDE_WIDTH_MAX,
  SIDE_WIDTH_MIN,
} from './sidebar';

/**
 * 侧栏宽度规则。
 *
 * 这条规则挡住的是「拖一下把界面拖崩」：宽度必须有上下限，
 * 存坏的值也不能沿用。
 */
describe('clampSideWidth', () => {
  it('范围内的宽度原样保留', () => {
    expect(clampSideWidth(300)).toBe(300);
  });

  it('比下限还窄就贴住下限', () => {
    expect(clampSideWidth(10)).toBe(SIDE_WIDTH_MIN);
    expect(clampSideWidth(-50)).toBe(SIDE_WIDTH_MIN);
  });

  it('比上限还宽就贴住上限', () => {
    expect(clampSideWidth(5000)).toBe(SIDE_WIDTH_MAX);
  });

  it('取整到整数像素', () => {
    expect(clampSideWidth(300.4)).toBe(300);
    expect(clampSideWidth(300.6)).toBe(301);
  });

  it('NaN 回落到默认值', () => {
    expect(clampSideWidth(Number.NaN)).toBe(SIDE_WIDTH_DEFAULT);
  });
});

describe('parseSideWidth', () => {
  it('没有记录时用默认值', () => {
    expect(parseSideWidth(null)).toBe(SIDE_WIDTH_DEFAULT);
    expect(parseSideWidth('')).toBe(SIDE_WIDTH_DEFAULT);
  });

  it('存坏的值回落到默认值', () => {
    expect(parseSideWidth('abc')).toBe(SIDE_WIDTH_DEFAULT);
    expect(parseSideWidth('-10')).toBe(SIDE_WIDTH_DEFAULT);
  });

  it('越界的值被夹回范围内', () => {
    expect(parseSideWidth('5000')).toBe(SIDE_WIDTH_MAX);
    expect(parseSideWidth('50')).toBe(SIDE_WIDTH_MIN);
  });

  it('正常的值被保留', () => {
    expect(parseSideWidth('320')).toBe(320);
  });
});
