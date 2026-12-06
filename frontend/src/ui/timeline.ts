/**
 * 练习轨迹视图：把状态机的转移记录画成一张表。
 * 数据来自后端快照，前端不再推导状态。
 */
import { t } from '../i18n';
import { mascotEmpty } from '../mascots';
import { el, byId } from '../lib/dom';
import { actionLabel, stateLabel } from '../lib/labels';
import { thresholds, store } from '../state/store';

export function renderTimeline(): void {
  const box = byId('timeline');
  box.replaceChildren();
  const rows = store.snapshot?.history ?? [];
  if (rows.length === 0) {
    box.append(mascotEmpty('ka-blank', t('family.empty.timeline'), 'lg'));
    return;
  }
  const head = el('div', 'tl-head');
  for (const label of [
    t('timeline.seq'),
    t('timeline.action'),
    t('timeline.state'),
    t('timeline.score'),
  ]) {
    head.append(el('div', undefined, label));
  }
  box.append(head);

  for (const r of rows) {
    const row = el('div', 'tl-row');
    row.append(el('div', 'tl-seq', `#${r.seq}`));
    row.append(el('div', 'tl-note', r.note || actionLabel(r.action)));
    row.append(el('div', 'tl-state', stateLabel(r.to)));
    const total = el('div', 'tl-total');
    if (typeof r.total === 'number') {
      const v = r.total;
      total.textContent = `${v}`;
      total.classList.add(v >= thresholds(store.config).confirm ? 'score-good' : 'score-bad');
    } else {
      total.textContent = '—';
      total.style.color = 'var(--text-faint)';
    }
    row.append(total);
    box.append(row);
  }
}
