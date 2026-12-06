/**
 * 分数展示：胶囊 + 维度明细。
 *
 * 判定（verdict）一律来自后端：实时路径取状态机转移上的 verdict，
 * 历史路径取落库的 `ScoreRecord.verdict`。前端不再按阈值重算。
 */
import { t } from '../i18n';
import { el, scrollBottom } from '../lib/dom';
import { dimensionLabel, verdictLabel } from '../lib/labels';
import { mascotImg, scoreMascot } from '../mascots';
import { thresholds, store } from '../state/store';
import type { ScoreReport, Verdict } from '../types/desktop';
import { setIcon } from '../icons';

export interface ScoreOptions {
  /** 第几次提交。 */
  attempt?: number;
  /** 后端按最佳努力放行：显示「未达标放行」。 */
  released?: boolean;
  /** 后端给出的权威判定；缺失时不显示判定文案。 */
  verdict?: Verdict | null;
}

export function scoreDetails(report: ScoreReport, passed = true): HTMLElement {
  const limits = thresholds(store.config);
  const card = el('div', 'score-card');
  // 达标是阿叩在欢呼，没达标是格瑞来批注——分数卡带上具体的人。
  const art = el('div', 'score-mascot');
  art.innerHTML = mascotImg(scoreMascot(passed));
  card.append(art);
  card.append(el('p', 'score-mascot-line', passed ? t('family.score.pass') : t('family.score.retry')));
  const gap = report.total - limits.confirm;
  card.append(
    el(
      'div',
      'score-detail-meta',
      gap >= 0
        ? t('score.above', { gap, n: report.dimensions.length })
        : t('score.below', { gap: -gap, n: report.dimensions.length }),
    ),
  );

  const grid = el('div', 'score-grid');
  for (const d of report.dimensions) {
    const cell = el('div', 'dim');
    const top = el('div', 'dim-top');
    const nameWrap = el('span');
    nameWrap.append(el('span', 'dim-name', dimensionLabel(d.name)));
    nameWrap.append(el('span', 'dim-weight', `×${d.weight.toFixed(2)}`));
    top.append(nameWrap);
    const sc = el('span', 'dim-score', String(d.score));
    sc.style.color =
      d.score >= limits.confirm
        ? 'var(--good)'
        : d.score >= limits.confirm - 10
          ? 'var(--warn)'
          : 'var(--bad)';
    top.append(sc);
    cell.append(top);

    const track = el('div', 'dim-track');
    const fill = el('div', 'dim-fill');
    if (d.score < limits.confirm - 10) fill.classList.add('bad');
    else if (d.score < limits.confirm) fill.classList.add('warn');
    fill.style.width = `${Math.max(0, Math.min(100, d.score))}%`;
    track.append(fill);
    cell.append(track);

    if (d.comment) cell.append(el('div', 'dim-comment', d.comment));
    grid.append(cell);
  }
  card.append(grid);

  if (report.comments.length) {
    const notes = el('div', 'score-notes');
    notes.append(el('div', 'score-notes-title', t('score.improve')));
    for (const c of report.comments) notes.append(el('div', 'score-note', c));
    card.append(notes);
  }
  return card;
}

/** 默认只显示分数胶囊；点击后在回答下方展开维度与建议。 */
export function scoreSummary(report: ScoreReport, opts: ScoreOptions = {}): HTMLElement {
  const limits = thresholds(store.config);
  const v = opts.released
    ? { text: t('verdict.released'), tone: 'warn' }
    : opts.verdict
      ? verdictLabel(opts.verdict)
      : null;
  // 判定以端为准；缺失时才退回分数与达标线比较。
  const passed = opts.released
    ? false
    : opts.verdict
      ? opts.verdict !== 'needs_correction'
      : report.total >= limits.confirm;

  const wrap = el('div', 'answer-score');
  const btn = el('button', 'score-pill');
  btn.type = 'button';
  btn.setAttribute('aria-expanded', 'false');
  btn.append(el('span', 'score-pill-total', String(report.total)));
  btn.append(el('span', 'score-pill-unit', '/100'));
  if (v) btn.append(el('span', `score-pill-verdict ${v.tone}`, v.text));
  if (opts.attempt && opts.attempt > 1) {
    btn.append(el('span', 'score-pill-attempt', t('score.attempt', { n: opts.attempt })));
  }
  btn.append(el('span', 'score-pill-label', t('score.label')));
  const chevron = el('span', 'score-pill-chevron');
  setIcon(chevron, 'chevron-down');
  btn.append(chevron);

  const detail = el('div', 'score-detail hidden');
  detail.append(scoreDetails(report, passed));
  btn.addEventListener('click', () => {
    const open = detail.classList.contains('hidden');
    detail.classList.toggle('hidden', !open);
    btn.setAttribute('aria-expanded', String(open));
    wrap.classList.toggle('open', open);
  });

  wrap.append(btn, detail);
  return wrap;
}

export function attachScore(
  row: HTMLElement | null,
  report: ScoreReport,
  opts: ScoreOptions & { scroll?: boolean } = {},
): void {
  if (!row) return;
  const body = row.querySelector<HTMLElement>('.msg-body');
  if (!body) return;
  body.append(
    scoreSummary(report, { attempt: opts.attempt, released: opts.released, verdict: opts.verdict }),
  );
  if (opts.scroll !== false) scrollBottom();
}
