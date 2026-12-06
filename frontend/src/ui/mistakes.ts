/**
 * 错题本：列出低分轮次，点击可跳回对应会话。
 */
import { api } from '../bridge';
import { t } from '../i18n';
import { mascotEmpty } from '../mascots';
import { el, byId } from '../lib/dom';
import { verdictLabel } from '../lib/labels';
import { store, thresholds } from '../state/store';
import type { MistakeItem } from '../types/desktop';
import { errorMessage, showError, system } from './messages';
import { openSession } from './sessions';

export function closeMistakes(): void {
  byId('mistakes-mask').classList.add('hidden');
  byId('nav-mistakes').classList.remove('active');
}

export async function openMistakes(): Promise<void> {
  store.mistakeLimit = 30;
  byId('mistakes-mask').classList.remove('hidden');
  byId('nav-mistakes').classList.add('active');
  await refreshMistakes();
}

export async function refreshMistakes(): Promise<void> {
  const list = byId('mistakes-list');
  list.replaceChildren(el('div', 'side-empty', t('common.loading')));
  const below = thresholds(store.config).confirm;
  try {
    const items = await api.listMistakes(below, store.mistakeLimit);
    list.replaceChildren();
    if (items.length === 0) {
      list.append(mascotEmpty('ka-blank', t('family.empty.mistakes', { below }), 'sm'));
      byId('mistakes-note').textContent = '';
      return;
    }
    byId('mistakes-note').textContent = t('mistakes.note', { n: items.length, below });
    for (const item of items) list.append(mistakeRow(item));
    if (items.length >= store.mistakeLimit) {
      const more = el('button', 'btn btn--ghost btn--sm mistakes-more', t('common.loadMore'));
      more.type = 'button';
      more.addEventListener('click', () => {
        store.mistakeLimit += 30;
        void refreshMistakes();
      });
      list.append(more);
    }
  } catch (e) {
    list.replaceChildren(el('div', 'side-empty', t('common.loadFailed', { msg: errorMessage(e) })));
  }
}

function mistakeRow(item: MistakeItem): HTMLElement {
  const row = el('button', 'mistake-row');
  row.type = 'button';
  const head = el('div', 'mistake-head');
  head.append(el('span', 'mistake-topic', item.topic));
  const verdict = item.score ? verdictLabel(item.score.verdict) : null;
  head.append(
    el(
      'span',
      `badge badge--${verdict ? verdict.tone : 'warn'}`,
      item.score ? t('mistake.score', { total: item.score.total }) : t('mistake.unscored'),
    ),
  );
  // 只保留不重复的信息：轮次与提交次数。判定已经由右侧徽标表达，不再写一遍。
  const meta = el('div', 'mistake-meta');
  meta.append(el('span', undefined, t('mistake.round', { n: item.turn.ordinal })));
  if (item.turn.attempts > 1) {
    meta.append(el('span', 'sep', '·'));
    meta.append(el('span', undefined, t('mistake.attempts', { n: item.turn.attempts })));
  }
  row.append(head, meta);
  row.addEventListener('click', async () => {
    try {
      const s = await api.getSession(item.turn.session_id);
      closeMistakes();
      await openSession(s);
      system(t('mistake.from', { topic: item.topic, n: item.turn.ordinal }));
    } catch (e) {
      showError(t('mistakes.openFailed'), errorMessage(e));
    }
  });
  return row;
}
