/**
 * 长期进步：跨会话的统计视图与全量备份。
 */
import { api } from '../bridge';
import { getLang, t } from '../i18n';
import { mascotEmpty } from '../mascots';
import { el, byId, downloadFile } from '../lib/dom';
import { dimensionLabel } from '../lib/labels';
import { dailyAverages, dimensionAverages } from '../lib/progress';
import { store, thresholds } from '../state/store';
import type { ProgressScore } from '../types/desktop';
import { announce, errorMessage } from './messages';

export function closeProgress(): void {
  byId('progress-mask').classList.add('hidden');
  byId('nav-progress').classList.remove('active');
}

export async function openProgress(): Promise<void> {
  byId('progress-mask').classList.remove('hidden');
  byId('nav-progress').classList.add('active');
  await refreshProgress();
}

function progressStat(label: string, value: string, hint?: string): HTMLElement {
  const card = el('div', 'progress-stat');
  card.append(el('span', 'progress-stat-label', label), el('b', 'progress-stat-value', value));
  if (hint) card.append(el('span', 'progress-stat-hint', hint));
  return card;
}

export async function refreshProgress(): Promise<void> {
  const body = byId('progress-body');
  body.replaceChildren(el('div', 'side-empty', t('common.loading')));
  try {
    const data = await api.progressOverview(200);
    body.replaceChildren();
    if (data.scores.length === 0) {
      body.append(mascotEmpty('ka-blank', t('family.empty.progress'), 'lg'));
      byId('progress-note').textContent = '';
      return;
    }

    const confirm = thresholds(store.config).confirm;
    const average = data.scores.reduce((sum, s) => sum + s.total, 0) / data.scores.length;
    const best = Math.max(...data.scores.map((s) => s.total));
    const passed = data.scores.filter((s) => s.total >= confirm).length;

    const stats = el('div', 'progress-stats');
    stats.append(
      progressStat(t('progress.sessions'), String(data.sessions)),
      progressStat(t('progress.scores'), String(data.scores.length)),
      progressStat(t('progress.average'), average.toFixed(1)),
      progressStat(t('progress.best'), String(best)),
      progressStat(
        t('progress.passRate'),
        `${Math.round((passed / data.scores.length) * 100)}%`,
        t('progress.passHint', { score: confirm, passed, total: data.scores.length }),
      ),
    );
    body.append(stats);

    const recent = data.scores.slice(-10);
    const previous = data.scores.slice(-20, -10);
    if (previous.length > 0) {
      const avgOf = (list: ProgressScore[]): number =>
        list.reduce((sum, s) => sum + s.total, 0) / list.length;
      const delta = avgOf(recent) - avgOf(previous);
      const sign = delta >= 0 ? '+' : '';
      body.append(
        el(
          'h3',
          'progress-h',
          t('progress.delta', { sign, delta: delta.toFixed(1) }),
        ),
      );
    }

    const days = dailyAverages(data.scores, getLang());
    body.append(el('h3', 'progress-h', t('progress.recent')));
    const bars = el('div', 'progress-bars');
    for (const day of days) {
      const col = el('div', 'progress-bar-col');
      col.title = t('progress.barTitle', {
        label: day.label,
        avg: day.avg.toFixed(1),
        count: day.count,
      });
      const bar = el('div', 'progress-bar');
      bar.style.height = `${Math.max(4, Math.round(day.avg))}%`;
      bar.classList.toggle('low', day.avg < confirm);
      col.append(bar, el('span', 'progress-bar-label', day.short));
      bars.append(col);
    }
    body.append(bars);

    const dims = dimensionAverages(data.scores);
    body.append(el('h3', 'progress-h', t('progress.dimAvg')));
    const dimBox = el('div', 'progress-dims');
    for (const dim of dims) {
      const row = el('div', 'progress-dim');
      const head = el('div', 'progress-dim-head');
      head.append(el('span', undefined, dimensionLabel(dim.name)), el('b', undefined, dim.avg.toFixed(1)));
      const track = el('div', 'progress-track');
      const fill = el('div', 'progress-fill');
      fill.style.width = `${Math.round(dim.avg)}%`;
      track.append(fill);
      row.append(head, track);
      dimBox.append(row);
    }
    body.append(dimBox);

    byId('progress-note').textContent = t('progress.note', {
      sessions: data.sessions,
      turns: data.turns,
    });
  } catch (e) {
    body.replaceChildren(el('div', 'side-empty', t('common.loadFailed', { msg: errorMessage(e) })));
  }
}

/** 备份全部会话为单个 JSON；会话内容仍由后端导出，避免前端重建格式。 */
export async function backupAllSessions(): Promise<void> {
  const note = byId('progress-note');
  note.textContent = t('progress.packing');
  try {
    const all = await api.listSessions(1000, 'recent', 'all');
    const sessions: unknown[] = [];
    for (const s of all) {
      const data = await api.exportSession(s.id, 'json');
      try {
        sessions.push(JSON.parse(data.content));
      } catch {
        sessions.push({ topic: s.topic, content: data.content });
      }
    }
    const payload = {
      app: 'opensay',
      exported_at: new Date().toISOString(),
      sessions,
    };
    downloadFile(
      `opensay-backup-${new Date().toISOString().slice(0, 10)}.json`,
      JSON.stringify(payload, null, 2),
      'application/json;charset=utf-8',
    );
    note.textContent = t('progress.backupDone', { n: sessions.length });
    announce(t('progress.backupAnnounce', { n: sessions.length }));
  } catch (e) {
    note.textContent = t('progress.backupFailed', { msg: errorMessage(e) });
  }
}
