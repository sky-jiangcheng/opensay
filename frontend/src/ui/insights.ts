/**
 * 洞察视图：把智能评估、错题本与长期进步收进同一个可滚动页面。
 *
 * 之前是三个 sub-tab，用户要记「哪个在哪」，而最该被看到的行动项（评估建议）
 * 还藏在第三个页签里。现在改成**纵向分节**：评估在前（下一步该做什么），
 * 错题、进步依次在后；顶部一条统一工具条 + 分节锚点导航，一屏内能跳到任一分节。
 *
 * 业务规则仍由后端给出，这里只做呈现与调用；评估逻辑复用 assessment.ts，
 * 不重复实现。备份会话属于数据管理，已挪到设置页，不在这里占位置。
 */
import { api } from '../bridge';
import { getLang, t } from '../i18n';
import { byId, el } from '../lib/dom';
import { dimensionLabel, verdictLabel } from '../lib/labels';
import { dailyAverages, dimensionAverages } from '../lib/progress';
import { store, thresholds } from '../state/store';
import type { MistakeItem, ProgressScore, Session, SessionHistory } from '../types/desktop';
import { mascotEmpty } from '../mascots';
import { openSession } from './sessions';
import { updateSendState } from './shell';
import { mountAssessment, refreshAssessment, rerenderAssessment } from './assessment';
import { errorMessage, showError, system } from './messages';

/** 洞察页的三个分节，顺序就是页面上的阅读顺序。 */
type InsightsSection = 'assessment' | 'mistakes' | 'progress';

let mistakeLimit = 30;

/** 最近的小译提示（「进步」分节底部汇总区）。 */
interface HintRow {
  topic: string;
  round: number;
  text: string;
}
let recentHints: HintRow[] = [];

const SECTION_DEFS: Array<{ id: InsightsSection; labelKey: string }> = [
  { id: 'assessment', labelKey: 'insights.sectionAssessment' },
  { id: 'mistakes', labelKey: 'insights.sectionMistakes' },
  { id: 'progress', labelKey: 'insights.sectionProgress' },
];

/**
 * 分节标题。
 *
 * 必须挂 `data-i18n`：标题是挂载时建一次的静态节点，切语言时
 * `applyI18n` 只认带 key 的节点；先前只在 refreshInsights 里手动重刷，
 * 而切语言时洞察视图通常是隐藏的、那次重刷会提前返回，标题就停在旧语言。
 */
function sectionTitle(section: InsightsSection): HTMLElement {
  const def = SECTION_DEFS.find((d) => d.id === section);
  const title = el('h3', 'insights-section-title', t(def?.labelKey ?? ''));
  if (def) title.dataset.i18n = def.labelKey;
  return title;
}

// ---------------------------------------------------------------------------
// 视图挂载
// ---------------------------------------------------------------------------

/** 把洞察视图挂到主区的 #insights 容器上。 */
export function mountInsights(): void {
  const host = byId('insights');
  host.replaceChildren();
  host.classList.add('insights-view');

  // 顶部：标题 + 统一工具条 + 分节锚点导航（吸顶，滚动时高亮当前分节）。
  const head = el('div', 'insights-head');
  const headRow = el('div', 'insights-head-row');
  const title = el('h2', 'insights-title', t('insights.title'));
  title.dataset.i18n = 'insights.title';
  headRow.append(title);
  const actions = el('div', 'insights-actions');
  const refreshBtn = el('button', 'btn btn--ghost btn--sm', t('progress.refresh'));
  refreshBtn.id = 'btn-refresh-insights';
  refreshBtn.type = 'button';
  refreshBtn.dataset.i18n = 'progress.refresh';
  refreshBtn.addEventListener('click', () => void refreshInsightsAll());
  actions.append(refreshBtn);
  headRow.append(actions);
  head.append(headRow);

  const nav = el('nav', 'insights-nav');
  nav.setAttribute('aria-label', t('insights.navLabel'));
  for (const def of SECTION_DEFS) {
    const link = el('a', 'insights-nav-item');
    link.href = `#insights-section-${def.id}`;
    link.dataset.section = def.id;
    link.dataset.i18n = def.labelKey;
    link.textContent = t(def.labelKey);
    // 锚点跳转自己接管：原生锚点在嵌套滚动容器里的位置计算不可靠，
    // 显式滚动能保证滚到分节、并让导航高亮跟着更新。
    link.addEventListener('click', (event) => {
      event.preventDefault();
      scrollInsightsTo(def.id);
    });
    nav.append(link);
  }
  head.append(nav);

  // 评估：最该被看到的行动项，放在最前。
  const assessmentSection = el('section', 'insights-section');
  assessmentSection.id = 'insights-section-assessment';
  assessmentSection.append(sectionTitle('assessment'));
  // 评估卡复用 assessment.ts 的渲染，它会把内容写进 #assessment-host。
  const assessHost = el('div', 'assessment');
  assessHost.id = 'assessment-host';
  assessmentSection.append(assessHost);

  // 错题：有过低分的轮次，一键回到原会话。
  const mistakesSection = el('section', 'insights-section');
  mistakesSection.id = 'insights-section-mistakes';
  mistakesSection.append(sectionTitle('mistakes'));
  const mistakesWrap = el('div', 'insights-mistakes');
  mistakesWrap.id = 'insights-mistakes-list';
  const note = el('div', 'note insights-note');
  note.id = 'insights-mistakes-note';
  mistakesWrap.append(note);
  mistakesSection.append(mistakesWrap);

  // 进步：长期趋势与维度均分。
  const progressSection = el('section', 'insights-section');
  progressSection.id = 'insights-section-progress';
  progressSection.append(sectionTitle('progress'));
  const progressBody = el('div', 'insights-progress-body');
  progressBody.id = 'insights-progress-body';
  progressSection.append(progressBody);

  host.append(head, assessmentSection, mistakesSection, progressSection);

  mountAssessment();
  bindNavActive(host);
  void refreshInsightsAll();
}

/**
 * 分节锚点导航：滚动时高亮当前所在分节，点锚点平滑滚到对应分节。
 *
 * 用滚动位置而不是 IntersectionObserver：分节高度差异大时，
 * 「顶部分节刚离开视口」的判定更直观，也不受多分节同时相交的干扰。
 *
 * 阈值相对滚动容器顶部算，而不是视口：吸顶页头在容器内，
 * 容器本身还可能不在视口顶部（顶栏之下），用视口坐标会把阈值算偏。
 */
function bindNavActive(host: HTMLElement): void {
  const items = Array.from(host.querySelectorAll<HTMLElement>('.insights-nav-item'));
  const sections = Array.from(host.querySelectorAll<HTMLElement>('.insights-section'));
  // 与 CSS 里 .insights-section 的 scroll-margin-top 保持一致。
  const STICKY_OFFSET = 130;

  let raf = 0;
  const update = (): void => {
    raf = 0;
    const hostTop = host.getBoundingClientRect().top;
    let current = sections[0]?.id ?? '';
    for (const section of sections) {
      // 留 1px 容差：滚动刚好停在 scroll-margin-top 边界时，
      // 浮点误差会让目标分节「差一点」不满足条件，高亮就差一个分节。
      if (section.getBoundingClientRect().top - hostTop - STICKY_OFFSET <= 1) {
        current = section.id;
      }
    }
    const active = current.replace('insights-section-', '');
    for (const item of items) {
      item.classList.toggle('active', item.dataset.section === active);
    }
  };
  host.addEventListener('scroll', () => {
    if (!raf) raf = requestAnimationFrame(update);
  }, { passive: true });
  update();
}

// ---------------------------------------------------------------------------
// 错题
// ---------------------------------------------------------------------------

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

/** 打开洞察视图时刷新三个分节；容器的显隐由 app.ts 的 applyViewDom 统一处理。 */
export function openInsights(): void {
  void refreshInsightsAll();
}

/**
 * 当前那次刷新的进行态。
 *
 * 滚动定位必须等刷新落地：刷新会重建分节内容、改变页面高度，
 * 在内容还在变的时候滚，位置算出来是准的，滚完又被内容变化顶偏。
 */
let refreshPromise: Promise<void> = Promise.resolve();

/** 刷新洞察页的三个分节。三个请求互不依赖，并行发起。 */
export function refreshInsightsAll(): Promise<void> {
  refreshPromise = Promise.all([
    refreshInsightsMistakes(),
    refreshInsightsProgress(),
    refreshAssessment(false, true),
  ]).then(() => undefined);
  return refreshPromise;
}

/**
 * 语言切换后重绘洞察页。
 *
 * 先无条件重刷静态文案：洞察视图在切语言时通常是隐藏的，若先判可见性再返回，
 * 标题与导航会停在旧语言，等用户切过去才看到没翻译的字。
 * 数据刷新才按可见性跳过——隐藏时没必要重新拉请求。
 */
export function refreshInsights(): void {
  document.querySelectorAll<HTMLElement>('#insights [data-i18n]').forEach((node) => {
    const key = node.dataset.i18n;
    if (key) node.textContent = t(key);
  });
  const nav = document.querySelector<HTMLElement>('.insights-nav');
  if (nav) nav.setAttribute('aria-label', t('insights.navLabel'));

  if (byId('view-insights').classList.contains('hidden')) return;
  rerenderAssessment();
  void refreshInsightsAll();
}

/**
 * 从别处（如轨迹页）跳过来时，滚到指定分节。
 *
 * 必须等当前那次刷新落地后再滚：刷新会重建分节内容、改变页面高度，
 * 在内容还在变的时候滚，位置算出来是准的，滚完又被内容变化顶偏。
 * 布局落地后再等两帧，确保容器高度与分节位置已确定。
 */
export function scrollInsightsTo(section: InsightsSection): void {
  const target = byId(`insights-section-${section}`);
  if (!target) return;
  void refreshPromise.then(() => {
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        target.scrollIntoView({ behavior: 'smooth', block: 'start' });
      });
    });
  });
}
