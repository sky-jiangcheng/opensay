/**
 * 练习轨迹视图：得分折线图 + 可折叠的状态机明细。
 *
 * 数据来自后端快照的转移历史，前端不重算判定：
 * 折线画的是「每一轮答得怎么样」（X 轴轮次、Y 轴总分），
 * 状态机日志退到可展开的明细区，想看原始转移再打开。
 */
import { t } from '../i18n';
import { mascotEmpty } from '../mascots';
import { el, byId } from '../lib/dom';
import { actionLabel, stateLabel } from '../lib/labels';
import { thresholds, store } from '../state/store';
import type { Transition } from '../types/desktop';
import { setIcon } from '../icons';

/** 有得分的点：折线上的每个顶点。 */
interface ScorePoint {
  seq: number;
  total: number;
  /** 后端给出的权威判定；旧记录可能没有。 */
  verdict?: Transition['verdict'];
}

/** 从转移历史里抽出有 total 的轮次，保持顺序。 */
function scorePoints(rows: Transition[]): ScorePoint[] {
  return rows.filter((r): r is Transition & { total: number } => typeof r.total === 'number');
}

/**
 * SVG 折线图：X 轴轮次、Y 轴总分、达标虚线、按判定着色的高亮点。
 * 纯静态呈现——交互走「点亮点对应明细行」，不在这层做 tooltip。
 */
function scoreChart(points: ScorePoint[], confirm: number): SVGSVGElement {
  const width = 760;
  const height = 240;
  const pad = { left: 44, right: 16, top: 16, bottom: 52 };
  const plotW = width - pad.left - pad.right;
  const plotH = height - pad.top - pad.bottom;

  // Y 轴上限取「达标线上方一档」与「实际最高分」的较大者，折线不贴顶。
  const maxTotal = Math.max(confirm + 10, ...points.map((p) => p.total));
  const yMin = 0;
  const yMax = Math.ceil((maxTotal + 5) / 10) * 10;
  const x = (index: number): number =>
    points.length === 1
      ? pad.left + plotW / 2
      : pad.left + (index * plotW) / (points.length - 1);
  const y = (total: number): number =>
    pad.top + plotH - ((total - yMin) / (yMax - yMin)) * plotH;

  const parts: string[] = [];

  // 达标虚线：标签放绘图区左端顶部，不跟右端最后一个分数标签抢同一位置
  // （两者原先叠在一起，读出来变成「Pass line 854」）。
  parts.push(
    `<line x1="${pad.left}" y1="${y(confirm)}" x2="${width - pad.right}" y2="${y(confirm)}" ` +
      `stroke="var(--warn)" stroke-width="1" stroke-dasharray="5 4" vector-effect="non-scaling-stroke"/>`,
    `<text x="${pad.left + 4}" y="${pad.top + 10}" text-anchor="start" class="tl-chart-label">` +
      `${t('timeline.passLine', { score: confirm })}</text>`,
  );

  // 折线（没有相邻点可连就只画点）
  const line = points.map((p, i) => `${i === 0 ? 'M' : 'L'} ${x(i).toFixed(1)} ${y(p.total).toFixed(1)}`).join(' ');
  if (points.length > 1) {
    parts.push(`<path d="${line}" fill="none" stroke="var(--accent)" stroke-width="2" vector-effect="non-scaling-stroke" stroke-linejoin="round" stroke-linecap="round"/>`);
  }

  // 数据点：按达标着色，点击跳到对应明细行
  points.forEach((p, i) => {
    const cls = p.total >= confirm ? 'score-good' : 'score-bad';
    parts.push(
      `<circle cx="${x(i).toFixed(1)}" cy="${y(p.total).toFixed(1)}" r="4.5"
        class="tl-chart-dot ${cls}" data-seq="${p.seq}"
        ${p.verdict ? `data-verdict="${p.verdict}"` : ''}/>` +
        `<text x="${x(i).toFixed(1)}" y="${(y(p.total) - 9).toFixed(1)}" text-anchor="middle" class="tl-chart-dotlabel">${p.total}</text>` +
        // X 轴是「第几轮」，不是后端的状态转移序号（seq 会跳成 2/4/6，
        // 让人误以为练了六轮）。seq 只留在 data-seq 上供点击定位明细行。
        `<text x="${x(i).toFixed(1)}" y="${height - pad.bottom + 18}" text-anchor="middle" class="tl-chart-axis">${i + 1}</text>`,
    );
  });

  // Y 轴刻度：0 / 达标线 / 顶
  for (const tick of new Set([yMin, confirm, yMax])) {
    parts.push(
      `<line x1="${pad.left}" y1="${y(tick)}" x2="${width - pad.right}" y2="${y(tick)}"
        stroke="var(--line-soft)" stroke-width="1" vector-effect="non-scaling-stroke"/>` +
      `<text x="${pad.left - 8}" y="${(y(tick) + 3.5).toFixed(1)}" text-anchor="end" class="tl-chart-axis">${tick}</text>`,
    );
  }
  // Y 轴标题
  parts.push(
    `<text x="${pad.left}" y="${height - pad.bottom + 38}" class="tl-chart-axis">${t('timeline.axisScore')}</text>`,
    `<text x="${width - pad.right}" y="${height - pad.bottom + 38}" text-anchor="end" class="tl-chart-axis">${t('timeline.axisRound')}</text>`,
  );

  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', `0 0 ${width} ${height}`);
  svg.setAttribute('role', 'img');
  svg.setAttribute('aria-label', t('timeline.chartTitle'));
  svg.classList.add('tl-chart-svg');
  svg.innerHTML = parts.join('\n');
  return svg;
}

/** 顶部统计条：轮次 / 均分 / 最高 / 最新。 */
function statsRow(points: ScorePoint[], confirm: number): HTMLElement {
  const totals = points.map((p) => p.total);
  const avg = totals.reduce((a, b) => a + b, 0) / totals.length;
  const best = Math.max(...totals);
  const last = totals[totals.length - 1];
  const stats: Array<[label: string, value: string, tone?: 'good' | 'bad']> = [
    [t('timeline.rounds'), String(totals.length)],
    [t('timeline.avgScore'), avg.toFixed(1), avg >= confirm ? 'good' : 'bad'],
    [t('timeline.bestScore'), String(best), best >= confirm ? 'good' : 'bad'],
    [t('timeline.latestScore'), String(last), last >= confirm ? 'good' : 'bad'],
  ];
  const container = el('div', 'tl-stats');
  for (const [label, value, tone] of stats) {
    const card = el('div', 'tl-stat');
    card.append(el('span', 'tl-stat-label', label));
    const valClass = tone ? `tl-stat-value ${tone === 'good' ? 'score-good' : 'score-bad'}` : 'tl-stat-value';
    card.append(el('b', valClass, value));
    container.append(card);
  }
  return container;
}

export function renderTimeline(): void {
  const box = byId('timeline');
  box.replaceChildren();
  const rows = store.snapshot?.history ?? [];
  if (rows.length === 0) {
    box.append(mascotEmpty('ka-blank', t('family.empty.timeline'), 'lg'));
    return;
  }

  const points = scorePoints(rows);
  const confirm = thresholds(store.config).confirm;

  if (points.length > 0) {
    const chartWrap = el('div', 'tl-chart-wrap');
    const chartHead = el('div', 'tl-chart-head');
    chartHead.append(el('h3', 'tl-chart-title', t('timeline.chartTitle')));
    // 明确这一段统计的口径：轨迹只讲当前这一段会话，全局趋势在洞察页。
    chartHead.append(el('span', 'tl-scope', t('timeline.scopeSession')));
    // 一键跳到洞察的长期进步：轨迹与洞察各说各的，但要能互通。
    const globalLink = el('button', 'tl-global-link');
    globalLink.type = 'button';
    globalLink.append(el('span', undefined, t('timeline.viewGlobal')));
    globalLink.addEventListener('click', () => {
      document.dispatchEvent(new CustomEvent('opensay:insights-progress'));
    });
    chartHead.append(globalLink);
    chartWrap.append(chartHead);
    chartWrap.append(statsRow(points, confirm));
    const chart = scoreChart(points, confirm);
    chartWrap.append(chart);
    // 点亮点 → 展开明细并跳到对应行
    chart.querySelectorAll<SVGElement>('.tl-chart-dot').forEach((dot) => {
      dot.addEventListener('click', () => {
        const seq = dot.dataset.seq;
        if (!seq) return;
        syncToggle(true);
        const detail = byId('tl-detail');
        const target = detail.querySelector<HTMLElement>(`.tl-row[data-seq="${seq}"]`);
        if (target) {
          target.classList.add('tl-row-flash');
          target.scrollIntoView({ behavior: 'smooth', block: 'center' });
          window.setTimeout(() => target.classList.remove('tl-row-flash'), 1200);
        }
      });
    });
    box.append(chartWrap);
  }

  // 明细区：默认收起，按钮切换。图标与文案分两个子节点，改图标不会清掉文案。
  const toggle = el('button', 'tl-detail-toggle');
  toggle.type = 'button';
  toggle.setAttribute('aria-expanded', 'false');
  const toggleIcon = el('span', 'tl-detail-toggle-icon');
  const toggleLabel = el('span', 'tl-detail-toggle-label', t('timeline.showDetails'));
  toggle.append(toggleIcon, toggleLabel);
  setIcon(toggleIcon, 'chevron-right');
  const detail = el('div', 'tl-detail hidden');
  detail.id = 'tl-detail';

  const head = el('div', 'tl-head');
  for (const label of [t('timeline.seq'), t('timeline.action'), t('timeline.state'), t('timeline.score')]) {
    head.append(el('div', undefined, label));
  }
  detail.append(head);

  for (const r of rows) {
    const row = el('div', 'tl-row');
    row.dataset.seq = String(r.seq);
    row.append(el('div', 'tl-seq', `#${r.seq}`));
    row.append(el('div', 'tl-note', r.note || actionLabel(r.action)));
    row.append(el('div', 'tl-state', stateLabel(r.to)));
    const total = el('div', 'tl-total');
    if (typeof r.total === 'number') {
      const v = r.total;
      total.textContent = `${v}`;
      total.classList.add(v >= confirm ? 'score-good' : 'score-bad');
    } else {
      total.textContent = '—';
      total.style.color = 'var(--text-faint)';
    }
    row.append(total);
    detail.append(row);
  }

  /** 把明细区切到目标开合态，并同步开关按钮的图标、文案与 aria。 */
  const syncToggle = (open: boolean): void => {
    detail.classList.toggle('hidden', !open);
    toggle.classList.toggle('open', open);
    toggleLabel.textContent = open ? t('timeline.hideDetails') : t('timeline.showDetails');
    toggle.setAttribute('aria-expanded', String(open));
    setIcon(toggleIcon, open ? 'chevron-down' : 'chevron-right');
  };
  toggle.addEventListener('click', () => syncToggle(detail.classList.contains('hidden')));

  box.append(toggle, detail);
}
