/**
 * 侧栏宽度的纯规则：范围、夹取、读回。
 *
 * 单独成文件是为了能测——界面层只负责把算好的宽度写到 CSS 变量上，
 * 规则本身不该依赖 DOM。
 */

/** 再窄就放不下会话标题。 */
export const SIDE_WIDTH_MIN = 220;

/** 再宽主区就没法用了。 */
export const SIDE_WIDTH_MAX = 440;

/** 没有任何记忆时用这个。 */
export const SIDE_WIDTH_DEFAULT = 264;

/** 把宽度夹到可用范围内：拖得太狠不能把界面拖崩。 */
export function clampSideWidth(value: number): number {
  if (!Number.isFinite(value)) return SIDE_WIDTH_DEFAULT;
  return Math.round(Math.min(SIDE_WIDTH_MAX, Math.max(SIDE_WIDTH_MIN, value)));
}

/**
 * 解析本地存储里存着的宽度。
 *
 * 存坏的值（空串、NaN、越界）一律回落到默认值，而不是沿用一个撑破布局的宽度。
 */
export function parseSideWidth(raw: string | null): number {
  if (raw === null || raw.trim() === '') return SIDE_WIDTH_DEFAULT;
  const value = Number(raw);
  if (!Number.isFinite(value) || value <= 0) return SIDE_WIDTH_DEFAULT;
  return clampSideWidth(value);
}
