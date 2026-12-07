/**
 * 洞察视图：把错题本、长期进步与智能评估收进同一个页面。
 *
 * 之前这三块各占一个模态弹层 / 侧栏卡片，用户要记「哪个在哪」。
 * 现在是一个主视图里的三个 sub-tab，心智简化为「3 个页面 + 2 个弹层」。
 *
 * 业务规则仍由后端给出，这里只做呈现与调用；评估逻辑复用 assessment.ts，
 * 不重复实现。
 */
import { api } from '../bridge';
import { getLang, t } from '../i18n';
import { byId, downloadFile, el } from '../lib/dom';
import { dimensionLabel, verdictLabel } from '../lib/labels';
import { dailyAverages, dimensionAverages } from '../lib/progress';
import { store, thresholds } from '../state/store';
import type { MistakeItem, ProgressScore, Session, SessionHistory } from '../types/desktop';
import { setIcon } from '../icons';
import { mascotEmpty } from '../mascots';
import { openSession } from './sessions';
import { updateSendState } from './shell';
import { mountAssessment, refreshAssessment, rerenderAssessment } from './assessment';
import { announce, errorMessage, showError, system } from './messages';

type InsightsTab = 'mistakes' | 'progress' | 'assessment';

let activeTab: InsightsTab = 'mistakes';
let mistakeLimit = 30;

/** 最近的小译提示（「进步」sub-tab 底部汇总区）。 */
interface HintRow {
  topic: string;
  round: number;
  text: string;
}
let recentHints: HintRow[] = [];

// ---------------------------------------------------------------------------
// 视图挂载
// ---------------------------------------------------------------------------

/** 把洞察视图挂到主区的 #insights 容器上。 */
export function mountInsights(): void {
  const host = byId('insights');
  host.replaceChildren();
  host.classList.add('insights-view');

  // 顶部 sub-tab 栏
  const tabs = el('div', 'insights-tabs');
  tabs.setAttribute('role', 'tablist');
  tabs.setAttribute('aria-label', t('insights.tabLabel'));

  const tabDefs: Array<{ id: InsightsTab; icon: 'book' | 'chart' | 'target'; labelKey: string }> = [
    { id: 'mistakes', icon: 'book', labelKey: 'insights.tabMistakes' },
    { id: 'progress', icon: 'chart', labelKey: 'insights.tabProgress' },
    { id: 'assessment', icon: 'target', labelKey: 'insights.tabAssessment' },
  ];

  for (const def of tabDefs) {
    const btn = el('button', `insights-tab${def.id === activeTab ? ' active' : ''}`);
    btn.id = `insights-tab-${def.id}`;
    btn.setAttribute('role', 'tab');
    btn.setAttribute('aria-selected', String(def.id === activeTab));
    setIcon(btn, def.icon);
    const label = el('span', undefined, t(def.labelKey));
    // 页签是启动时拼一次的静态结构，之后 applyI18n 管不到它；
    // 打上 data-i18n，切语言时才能跟着变（否则英文界面里永远写着「错题 / 进步 / 评估」）。
    label.dataset.i18n = def.labelKey;
    btn.append(label);
    btn.addEventListener('click', () => switchTab(def.id));
    tabs.append(btn);
  }
  host.append(tabs);

  // 内容区：三个 panel 互斥
  const mistakesPanel = el('div', 'insights-panel');
  mistakesPanel.id = 'insights-panel-mistakes';
  mistakesPanel.append(buildMistakesBody());
  host.append(mistakesPanel);

  const progressPanel = el('div', 'insights-panel hidden');
  progressPanel.id = 'insights-panel-progress';
  // 进步 sub-tab 的工具条：刷新 + 备份全部会话（原在长期进步弹层的页脚）。
  const progressActions = el('div', 'insights-progress-actions');
  const refreshBtn = el('button', 'btn btn--ghost btn--sm', t('progress.refresh'));
  refreshBtn.id = 'btn-refresh-progress';
  refreshBtn.type = 'button';
  refreshBtn.addEventListener('click', () => void refreshInsightsProgress());
  const backupBtn = el('button', 'btn btn--ghost btn--sm', t('progress.backup'));
  backupBtn.id = 'btn-backup';
  backupBtn.type = 'button';
  progressActions.append(backupBtn, refreshBtn);
  // 进度数据渲染进专属的 body，刷新时别把上面的工具条一起清掉。
  const progressBody = el('div', 'insights-progress-body');
  progressBody.id = 'insights-progress-body';
  progressPanel.append(progressActions, progressBody);
  host.append(progressPanel);

  const assessmentPanel = el('div', 'insights-panel hidden');
  assessmentPanel.id = 'insights-panel-assessment';
  // 评估卡复用 assessment.ts 的渲染，它会把内容写进 #assessment-host。
  const assessHost = el('div', 'assessment', '');
  assessHost.id = 'assessment-host';
  assessmentPanel.append(assessHost);
  host.append(assessmentPanel);

  // 把评估卡挂到洞察页的容器（#assessment-host，由 mountAssessment 写入）。
  mountAssessment();
  switchTab(activeTab, true);
}

// ---------------------------------------------------------------------------
// Tab 切换
// ---------------------------------------------------------------------------

function switchTab(tab: InsightsTab, initial = false): void {
  activeTab = tab;
  for (const id of ['mistakes', 'progress', 'assessment'] as const) {
    const panel = byId(`insights-panel-${id}`);
    const tabBtn = byId<HTMLButtonElement>(`insights-tab-${id}`);
    const on = id === tab;
    panel.classList.toggle('hidden', !on);
    tabBtn.classList.toggle('active', on);
    tabBtn.setAttribute('aria-selected', String(on));
  }
  if (tab === 'mistakes') void refreshInsightsMistakes();
  if (tab === 'progress') void refreshInsightsProgress();
  if (tab === 'assessment') void refreshAssessment();
  if (initial) return;
}

// ---------------------------------------------------------------------------
// 错题
// ---------------------------------------------------------------------------

function buildMistakesBody(): HTMLElement {
  const wrap = el('div', 'insights-mistakes');
  wrap.id = 'insights-mistakes-list';
  const note = el('div', 'note insights-note');
  note.id = 'insights-mistakes-note';
  wrap.append(note);
  return wrap;
}

async function refreshInsightsMistakes(): Promise<void> {
  const list = byId('insights-mistakes-list');
  const note = byId('insights-mistakes-note');
  for (const child of Array.from(list.children)) {
    if (child.id !== 'insights-mistakes-note' && !(child as HTMLElement).classList.contains('side-empty')) {
      child.remove();
    }
  }
  note.textContent = t('common.loading');
  const below = thresholds(store.config).confirm;
  try {
    const items = await api.listMistakes(below, mistakeLimit);
    // 清掉旧条目（保留 note 与空态）
    for (const child of Array.from(list.children)) {
      if (child.id !== 'insights-mistakes-note') child.remove();
    }
    if (items.length === 0) {
      list.append(mascotEmpty('ka-blank', t('family.empty.mistakes', { below }), 'sm'));
      note.textContent = '';
      return;
    }
    note.textContent = t('mistakes.note', { n: items.length, below });
    for (const item of items) list.append(mistakeRow(item));
    if (items.length >= mistakeLimit) {
      const more = el('button', 'btn btn--ghost btn--sm insights-more', t('common.loadMore'));
      more.type = 'button';
      more.addEventListener('click', () => {
        mistakeLimit += 30;
        void refreshInsightsMistakes();
      });
      list.append(more);
    }
  } catch (e) {
    for (const child of Array.from(list.children)) {
      if (child.id !== 'insights-mistakes-note') child.remove();
    }
    list.append(el('div', 'side-empty', t('common.loadFailed', { msg: errorMessage(e) })));
    note.textContent = '';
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
      await openSession(s);
      system(t('mistake.from', { topic: item.topic, n: item.turn.ordinal }));
    } catch (e) {
      showError(t('mistakes.openFailed'), errorMessage(e));
    }
  });
  return row;
}

// ---------------------------------------------------------------------------
// 长期进步
// ---------------------------------------------------------------------------

async function refreshInsightsProgress(): Promise<void> {
  const body = byId('insights-progress-body');
  body.replaceChildren(el('div', 'side-empty', t('common.loading')));
  try {
    const data = await api.progressOverview(200);
    await loadRecentHints();

    body.replaceChildren();
    if (data.scores.length === 0) {
      body.append(mascotEmpty('ka-blank', t('family.empty.progress'), 'lg'));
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
      body.append(el('h3', 'progress-h', t('progress.delta', { sign, delta: delta.toFixed(1) })));
    }

    body.append(el('h3', 'progress-h', t('progress.recent')));
    const bars = el('div', 'progress-bars');
    for (const day of dailyAverages(data.scores, getLang())) {
      const col = el('div', 'progress-bar-col');
      col.title = t('progress.barTitle', { label: day.label, avg: day.avg.toFixed(1), count: day.count });
      const bar = el('div', 'progress-bar');
      bar.style.height = `${Math.max(4, Math.round(day.avg))}%`;
      bar.classList.toggle('low', day.avg < confirm);
      col.append(bar, el('span', 'progress-bar-label', day.short));
      bars.append(col);
    }
    body.append(bars);

    body.append(el('h3', 'progress-h', t('progress.dimAvg')));
    const dimBox = el('div', 'progress-dims');
    for (const dim of dimensionAverages(data.scores)) {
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

    renderHintsSection(body);
    const progressNote = el('div', 'note progress-note', t('progress.note', { sessions: data.sessions, turns: data.turns }));
    body.append(progressNote);
  } catch (e) {
    body.replaceChildren(el('div', 'side-empty', t('common.loadFailed', { msg: errorMessage(e) })));
  }
}

function progressStat(label: string, value: string, hint?: string): HTMLElement {
  const card = el('div', 'progress-stat');
  card.append(el('span', 'progress-stat-label', label), el('b', 'progress-stat-value', value));
  if (hint) card.append(el('span', 'progress-stat-hint', hint));
  return card;
}

/** 取最近 N 条 hint 消息：当前会话没有就退回会话列表第一条。 */
async function loadRecentHints(): Promise<void> {
  recentHints = [];
  const source: Session | undefined = store.session ?? store.sessions[0];
  if (!source) return;
  let history: SessionHistory | null = null;
  try {
    history = await api.sessionHistory(source.id);
  } catch {
    history = null;
  }
  if (!history) return;
  const ordinalByTurn = new Map(history.turns.map((turn) => [turn.id, turn.ordinal]));
  recentHints = history.messages
    .filter((m) => m.role === 'hint')
    .slice(-10)
    .map((m) => ({
      topic: source.topic,
      round: ordinalByTurn.get(m.turn_id) ?? 0,
      text: m.content,
    }));
}

function renderHintsSection(body: HTMLElement): void {
  if (recentHints.length === 0) return;
  body.append(el('h3', 'progress-h', t('insights.hintsTitle')));
  const box = el('div', 'hints-box');
  for (const hint of recentHints) {
    const row = el('div', 'hint-row');
    if (hint.round > 0) row.append(el('span', 'hint-round', t('mistake.round', { n: hint.round })));
    row.append(el('div', 'hint-text', hint.text));
    const useBtn = el('button', 'score-upgrade-use', t('score.upgradeUse'));
    useBtn.type = 'button';
    useBtn.title = t('score.upgradeUseTitle');
    useBtn.addEventListener('click', () => fillInput(hint.text));
    row.append(useBtn);
    box.append(row);
  }
  body.append(box);
}

/** 把一句话填进输入框，直接发送就能用上。 */
function fillInput(text: string): void {
  const input = byId<HTMLTextAreaElement>('input');
  input.value = text;
  input.style.height = 'auto';
  input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
  input.focus();
  updateSendState();
}

// ---------------------------------------------------------------------------
// 对外 API：供 app.ts 调用
// ---------------------------------------------------------------------------

/** 打开洞察视图时刷新当前停留的 sub-tab；容器的显隐由 app.ts 的 applyViewDom 统一处理。 */
export function openInsights(): void {
  // 刷新当前停留的 sub-tab，而不是永远回到错题——用户可能从「进步」进来又离开。
  refreshActiveTab();
}

/** 按当前停留的 sub-tab 刷新数据。 */
function refreshActiveTab(): void {
  if (activeTab === 'mistakes') void refreshInsightsMistakes();
  if (activeTab === 'progress') void refreshInsightsProgress();
  if (activeTab === 'assessment') void refreshAssessment(false, true);
}

/** 语言切换后重绘洞察页（如果当前打开着）。 */
export function refreshInsights(): void {
  if (byId('insights').classList.contains('hidden')) return;
  // 页签文字也要重来一遍：它们不是 sub-tab 内容，refreshActiveTab 不会碰。
  document.querySelectorAll<HTMLElement>('.insights-tabs [data-i18n]').forEach((node) => {
    const key = node.dataset.i18n;
    if (key) node.textContent = t(key);
  });
  // 动态拼出来的文案不受 applyI18n 管，按当前 sub-tab 重画一遍。
  if (activeTab === 'assessment') rerenderAssessment();
  else refreshActiveTab();
}

/** 备份全部会话为单个 JSON；会话内容仍由后端导出，避免前端重建格式。 */
export async function backupAllSessions(): Promise<void> {
  // 提示文字挂在进步 sub-tab 的备注行上；没有就安静完成。
  const noteEl = document.querySelector<HTMLElement>('#insights-progress-body .progress-note');
  if (noteEl) noteEl.textContent = t('progress.packing');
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
    if (noteEl) noteEl.textContent = t('progress.backupDone', { n: sessions.length });
    announce(t('progress.backupAnnounce', { n: sessions.length }));
  } catch (e) {
    if (noteEl) noteEl.textContent = t('progress.backupFailed', { msg: errorMessage(e) });
  }
}
