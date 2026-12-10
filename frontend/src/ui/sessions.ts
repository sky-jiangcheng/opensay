/**
 * 会话列表：渲染、搜索、重命名、导出、删除、置顶，以及会话恢复。
 */
import { api } from '../bridge';
import { getLang, t } from '../i18n';
import { mascotEmpty } from '../mascots';
import { el, byId, downloadFile, scrollBottom } from '../lib/dom';
import { clockOf, isSameDay, monthDayLabel } from '../lib/format';
import { authoritativeVerdict } from '../lib/verdict';
import { setIcon } from '../icons';
import { isSnapshot, store, thresholds } from '../state/store';
import type { Language } from '../types/config';
import type { MessageRecord, Session, SessionExport, SessionSort } from '../types/desktop';
import {
  addMessage,
  announce,
  currentPromptCard,
  errorMessage,
  renderRestoredHistory,
  renderWritingHistory,
  showWelcome,
  system,
} from './messages';
import { renderGoal, renderHeader, updateSendState, applyMode, showChatView } from './shell';
import { attachScore } from './score';
import { renderTimeline } from './timeline';
import { coachLabel, setRoleInfos } from './roles';
import { renderMic } from './voice';
import { openReview } from './review';
import type { Mode } from '../lib/types';

export const ACTIVE_KEY = 'opensay.activeSession';
export const SORT_KEY = 'opensay.sessionSort';

/** 会话分组的日期标题：今天 / 昨天 / 具体日期。 */
export function dayLabel(ts: number): string {
  const d = new Date(ts);
  const now = new Date();
  const yesterday = new Date(now.getTime() - 86400000);
  if (isSameDay(d, now)) return t('date.today');
  if (isSameDay(d, yesterday)) return t('date.yesterday');
  return monthDayLabel(d, getLang());
}

export function renderSessions(): void {
  const list = byId('session-list');
  list.replaceChildren();
  const query =
    (document.getElementById('session-search') as HTMLInputElement | null)?.value.trim() ?? '';
  if (store.sessions.length === 0) {
    // 搜索/筛选无结果不是"还没开始"，别把小卡端上来误导用户。
    const filtered = Boolean(query) || store.sessionFilter !== 'all';
    if (filtered) {
      const empty = query
        ? t('sessions.emptySearch', { query })
        : t('sessions.emptyFilter');
      list.append(el('div', 'side-empty', empty));
      return;
    }
    list.append(mascotEmpty('ka-blank', t('family.empty.sessions'), 'sm'));
    return;
  }

  // 后端已把置顶排在最前；这里单独成组，避免按日期分组把它们拆散。
  const pinned = store.sessions.filter((s) => s.pinned);
  const rest = store.sessions.filter((s) => !s.pinned);
  if (pinned.length > 0) {
    const head = el('div', 'group-label pinned-label');
    const caret = el('span', 'caret');
    setIcon(caret, 'chevron-down');
    head.append(caret);
    head.append(el('span', undefined, t('sessions.pinned')));
    list.append(head);
    for (const s of pinned) list.append(sessionRow(s));
  }

  let group = '';
  for (const s of rest) {
    const label = dayLabel(s.started_at);
    if (label !== group) {
      group = label;
      const head = el('div', 'group-label');
      const caret = el('span', 'caret');
      setIcon(caret, 'chevron-down');
      head.append(caret);
      head.append(el('span', undefined, label));
      list.append(head);
    }
    list.append(sessionRow(s));
  }

  if (store.sessions.length >= store.sessionLimit) {
    const more = el('button', 'side-more', t('sessions.loadMore', { count: store.sessions.length }));
    more.type = 'button';
    more.addEventListener('click', () => {
      store.sessionLimit += 50;
      void refreshSessions();
    });
    list.append(more);
  }
}

function sessionRow(s: Session): HTMLElement {
  const row = el('div', 'session-row');
  row.dataset.id = s.id;
  if (store.session?.id === s.id) row.classList.add('active');
  if (s.pinned) row.classList.add('pinned');

  const main = el('button', 'session-main');
  main.title = s.topic;
  main.append(el('span', 'session-topic', s.topic));

  // 第二行放「练得怎么样」：分数、跟谁练、什么时候。
  // 只看一行话题标题是看不出好坏的，而分数才是练习App里最该被看见的信息。
  const meta = el('span', 'session-meta-line');
  const total = s.last_score;
  if (typeof total === 'number') {
    const limits = thresholds(store.config);
    const tone = total >= limits.confirm ? 'score-good' : 'score-bad';
    const badge = el('span', `session-score ${tone}`, String(total));
    badge.title = t('session.scoreTitle', { score: total });
    meta.append(badge);
  }
  const mode = s.mode ?? 'coach';
  if (mode === 'writing') {
    meta.append(el('span', 'session-mode session-mode--writing', t('mode.writing')));
  } else if (mode === 'boost') {
    meta.append(el('span', 'session-mode session-mode--boost', t('mode.boost')));
  } else if (mode === 'translate') {
    // 翻译会话也不打分：徽标说明它是什么，比标一个角色名有用。
    meta.append(el('span', 'session-mode session-mode--translate', t('mode.translate')));
  } else if (s.role) {
    meta.append(el('span', 'session-role', coachLabel(s.role)));
  }
  meta.append(el('span', 'session-time', clockOf(s.started_at)));
  main.append(meta);

  main.addEventListener('click', () => void openSession(s));
  row.append(main, sessionActions(s));
  return row;
}

/** 每行的更多操作菜单：重命名 / 导出 / 删除。 */
function sessionActions(s: Session): HTMLElement {
  const wrap = el('div', 'row-actions');
  const more = el('button', 'row-more');
  setIcon(more, 'more');
  more.type = 'button';
  more.title = t('session.actions');
  more.setAttribute('aria-label', t('session.actionsFor', { topic: s.topic }));
  more.setAttribute('aria-haspopup', 'true');
  more.setAttribute('aria-expanded', 'false');

  const menu = el('div', 'row-menu hidden');
  const close = (): void => {
    menu.classList.add('hidden');
    more.setAttribute('aria-expanded', 'false');
  };

  const item = (label: string, onClick: () => void, danger = false): HTMLElement => {
    const btn = el('button', danger ? 'row-menu-item danger' : 'row-menu-item', label);
    btn.type = 'button';
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      close();
      onClick();
    });
    return btn;
  };

  more.addEventListener('click', (e) => {
    e.stopPropagation();
    document.querySelectorAll('.row-menu:not(.hidden)').forEach((n) => n.classList.add('hidden'));
    document
      .querySelectorAll('.row-more[aria-expanded="true"]')
      .forEach((n) => n.setAttribute('aria-expanded', 'false'));
    const willOpen = menu.classList.contains('hidden');
    menu.classList.toggle('hidden', !willOpen);
    more.setAttribute('aria-expanded', String(willOpen));
    if (willOpen) placeMenu(menu, more);
  });

  menu.append(item(s.pinned ? t('session.unpin') : t('session.pin'), () => void togglePin(s)));
  menu.append(item(t('session.review'), () => void openReview(s)));
  menu.append(item(t('session.rename'), () => startRename(s)));
  menu.append(item(t('session.exportMarkdown'), () => void exportSession(s, 'markdown')));
  menu.append(item(t('session.exportJson'), () => void exportSession(s, 'json')));
  menu.append(item(t('session.delete'), () => void removeSession(s), true));

  wrap.append(more, menu);
  return wrap;
}

/**
 * 菜单该往哪儿开。
 *
 * 菜单是绝对定位在列表里的，会被侧栏的滚动容器裁掉：
 * 列表底部那几行的菜单有 180 多 px 在容器外，六个菜单项一个都点不着。
 * 所以先量一量——下面放不下就往上翻，两边都不够就限高让它自己滚。
 */
function placeMenu(menu: HTMLElement, anchor: HTMLElement): void {
  const scroller = menu.closest('.side-scroll') as HTMLElement | null;
  const box = scroller ?? document.body;
  const bounds = box.getBoundingClientRect();
  const anchorRect = anchor.getBoundingClientRect();

  menu.style.top = 'auto';
  menu.style.bottom = 'auto';
  menu.style.maxHeight = '';

  // 先按「向下开」摆一次，量出真实高度。
  menu.style.top = '28px';
  const below = bounds.bottom - anchorRect.top - 28;
  const above = anchorRect.bottom - bounds.top - 28;
  const needed = menu.scrollHeight;

  if (needed > below && above > below) {
    // 往上翻：top 要显式写成 auto，否则样式表里的 top:28px 还在，
    // 上下同时被钉住，菜单会被压扁成一条。
    menu.style.top = 'auto';
    menu.style.bottom = '28px';
    menu.style.maxHeight = `${Math.max(120, Math.floor(above))}px`;
  } else {
    menu.style.maxHeight = `${Math.max(120, Math.floor(Math.min(below, needed)))}px`;
  }
}

/** 按搜索框内容与当前排序刷新列表；空串回到最近会话。 */
export async function refreshSessions(): Promise<void> {
  const input = document.getElementById('session-search') as HTMLInputElement | null;
  const query = input?.value.trim() ?? '';
  try {
    store.sessions = query
      ? await api.searchSessions(query, store.sessionLimit, store.sortMode, store.sessionFilter)
      : await api.listSessions(store.sessionLimit, store.sortMode, store.sessionFilter);
    renderSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }
}

export function loadSortMode(): SessionSort {
  const raw = localStorage.getItem(SORT_KEY);
  return raw === 'oldest' || raw === 'topic' ? raw : 'recent';
}

function startRename(s: Session): void {
  const row = Array.from(byId('session-list').querySelectorAll<HTMLElement>('.session-row')).find(
    (r) => r.dataset.id === s.id,
  );
  const main = row?.querySelector<HTMLElement>('.session-main');
  if (!main) return;

  const input = el('input', 'rename-input');
  input.value = s.topic;
  input.setAttribute('aria-label', t('rename.label'));
  main.replaceChildren(input);
  input.focus();
  input.select();

  let done = false;
  const commit = async (): Promise<void> => {
    if (done) return;
    done = true;
    const topic = input.value.trim();
    if (!topic || topic === s.topic) {
      renderSessions();
      return;
    }
    try {
      const updated = await api.renameSession(s.id, topic);
      if (store.session?.id === s.id) store.session = updated;
      renderHeader();
      announce(t('rename.done', { topic: updated.topic }));
    } catch (e) {
      system(t('rename.failed', { msg: errorMessage(e) }));
    }
    await refreshSessions();
  };

  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') {
      e.preventDefault();
      void commit();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      done = true;
      renderSessions();
    }
  });
  input.addEventListener('click', (e) => e.stopPropagation());
  input.addEventListener('blur', () => void commit());
}

async function exportSession(s: Session, format: 'markdown' | 'json'): Promise<void> {
  let data: SessionExport;
  try {
    data = await api.exportSession(s.id, format);
  } catch (e) {
    system(t('export.failed', { msg: errorMessage(e) }));
    return;
  }
  const type = format === 'json' ? 'application/json;charset=utf-8' : 'text/markdown;charset=utf-8';
  try {
    downloadFile(data.filename, data.content, type);
    announce(t('export.done', { topic: s.topic }));
  } catch {
    try {
      await navigator.clipboard.writeText(data.content);
      system(t('export.copied'));
    } catch (e) {
      system(t('export.failed', { msg: errorMessage(e) }));
    }
  }
}

async function removeSession(s: Session): Promise<void> {
  if (!window.confirm(t('delete.confirm', { topic: s.topic }))) return;
  try {
    await api.deleteSession(s.id);
    const wasCurrent = store.session?.id === s.id;
    store.sessions = store.sessions.filter((x) => x.id !== s.id);
    if (wasCurrent) {
      store.session = null;
      store.snapshot = null;
      store.chatHistory = [];
      localStorage.removeItem(ACTIVE_KEY);
      showWelcome();
      renderHeader();
      renderGoal();
      renderTimeline();
      updateSendState();
    }
    renderSessions();
    announce(t('delete.done', { topic: s.topic }));
  } catch (e) {
    system(t('delete.failed', { msg: errorMessage(e) }));
  }
}

async function togglePin(s: Session): Promise<void> {
  const next = !s.pinned;
  try {
    await api.setSessionPinned(s.id, next);
    await refreshSessions();
    announce(next ? t('pin.done', { topic: s.topic }) : t('unpin.done', { topic: s.topic }));
  } catch (e) {
    system(t('pin.failed', { msg: errorMessage(e) }));
  }
}

/** 语种在界面上的名字（英语 / 日本語 / Deutsch…），按当前界面语言取。 */
function languageName(code: string): string {
  return t(`lang.${code}`);
}

/**
 * 会话的语言和当前设置不一致时的提示。
 *
 * 恢复出来的历史是日语，但接着聊会用当前设置的语言回复——不说明白，
 * 用户只会觉得「它怎么突然换语言了」。能给一键对齐就别让人自己去设置里翻。
 */
function warnLanguageMismatch(sessionLanguage: Language, current: Language): void {
  const lang = languageName(sessionLanguage);
  const now = languageName(current);
  system(t('restore.languageMismatch', { lang, current: now }), {
    label: t('restore.switchLanguage', { lang }),
    onClick: () => {
      void switchTargetLanguage(sessionLanguage);
    },
  });
}

/** 把目标语言对齐到会话的语言：预设评分维度、音色 locale、角色话题一起跟着换。 */
async function switchTargetLanguage(language: Language): Promise<void> {
  try {
    store.config = await api.saveTargetLanguage(language);
    setRoleInfos(await api.listRoles());
    renderHeader();
    renderGoal();
    renderMic();
    system(t('restore.switched', { lang: languageName(language) }));
  } catch (e) {
    system(t('restore.switchFailed', { msg: errorMessage(e) }));
  }
}

/** 恢复会话：拉回状态机快照并重放历史对话。 */
export async function openSession(s: Session): Promise<void> {
  if (store.busy) return;
  store.busy = true;
  // 从侧栏 / 洞察页的错题行跳回来时，先把主视图切回对话：
  // 否则会话内容渲染进了 #messages，人却还停在轨迹 / 洞察页，看不到。
  showChatView();
  renderHeader();
  try {
    store.session = s;
    store.chatHistory = [];
    store.articleParagraphs = [];
    store.lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, s.id);
    // 会话自带模式：点开一段自由对话，界面就该切到自由对话。
    applyMode((s.mode ?? 'coach') as Mode);
    store.snapshot = await api.restoreSession(s.id);

    let history = null;
    try {
      history = await api.sessionHistory(s.id);
    } catch {
      history = null;
    }
    if (history) {
      if (store.mode === 'writing') {
        renderWritingHistory(history);
        store.chatHistory = [];
      } else {
        renderRestoredHistory(history);
        store.chatHistory = history.messages
          // 只把用户与对方的英文回复放回上下文：
          // 中文提示（小译）是插在旁边的话，不进英语对话。
          .filter(
            (m): m is MessageRecord & { role: 'user' | 'assistant' } =>
              m.role === 'user' || m.role === 'assistant',
          )
          .map((m) => ({ role: m.role, content: m.content }));
      }
    } else {
      showWelcome();
      // 快照可能为空（后端没给或命令失败），这时就没有上一轮可以补展示。
      const snapshot = store.snapshot;
      if (snapshot && isSnapshot(snapshot) && snapshot.last_report) {
        const bubble = addMessage('user', t('walk.prevAnswer'));
        // 历史消息不可用，但状态机快照里仍有后端给出的判定，照样展示。
        attachScore(bubble.closest<HTMLElement>('.msg'), snapshot.last_report, {
          verdict: authoritativeVerdict(snapshot),
        });
      }
    }

    renderSessions();
    renderHeader();
    renderGoal();
    renderTimeline();
    const restored = store.snapshot;
    if (!restored || !isSnapshot(restored)) {
      system(t('restore.failed', { msg: t('restore.noSnapshot') }));
      return;
    }
    system(t('restore.done', { topic: s.topic, round: restored.round }));
    if (store.mode === 'coach' && restored.state !== 'turn_complete') {
      const prompt = restored.prompt.trim() || s.topic.trim();
      if (prompt) currentPromptCard(prompt);
    }
    // 语言不一致要说在明处：新回复跟的是当前设置，不是这段历史。
    const current = store.config?.app?.language ?? 'en';
    if (s.target_language && s.target_language !== current) {
      warnLanguageMismatch(s.target_language, current);
    }
    scrollBottom();
  } catch (e) {
    system(t('restore.failed', { msg: errorMessage(e) }));
  } finally {
    store.busy = false;
    renderHeader();
    updateSendState();
  }
}
