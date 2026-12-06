/**
 * 对话画布：消息气泡、系统提示、行内错误卡、欢迎页与历史回放。
 * 只负责呈现；打分判定来自后端。
 */
import { api, ApiError } from '../bridge';
import { coachMascot, mascotEmpty, mascotImg } from '../mascots';
import { t } from '../i18n';
import { el, byId, iconLabelButton, scrollBottom } from '../lib/dom';
import { dimensionLabel } from '../lib/labels';
import { reportFromScore } from '../lib/verdict';
import { clock } from '../lib/format';
import type { Role } from '../lib/types';
import { store } from '../state/store';
import type { ScoreRecord, SessionHistory } from '../types/desktop';
import { setIcon } from '../icons';
import { attachScore } from './score';
import { setToolsOpen, updateSendState } from './shell';

/** 模板话题：欢迎页与「模板」按钮共用。 */
export const TEMPLATES = [
  'Describe your weekend',
  'Introduce yourself',
  'Talk about your favorite food',
  'Explain a recent project you worked on',
  'What do you usually do on weekends?',
];

export interface ErrorAction {
  label: string;
  onClick: () => void;
}

export function addMessage(role: Role, text: string): HTMLElement {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();

  const row = el('div', `msg msg-${role}`);
  if (role === 'coach') {
    const avatar = el('div', 'avatar-coach');
    avatar.innerHTML = mascotImg(
      coachMascot(store.config?.correction?.persona),
      'avatar-coach-img',
    );
    row.append(avatar);
  }

  const body = el('div', 'msg-body');
  const meta = el('div', 'msg-meta');
  meta.append(el('span', 'msg-role', role === 'coach' ? t('role.coach') : t('role.user')));
  meta.append(el('span', 'msg-time', clock()));
  body.append(meta);
  const bubble = el('div', 'bubble', text);
  body.append(bubble);
  row.append(body);

  if (role === 'coach') {
    const actions = el('div', 'msg-actions');
    const copy = iconLabelButton('act-btn', 'copy', t('action.copy'));
    copy.addEventListener('click', () => {
      void navigator.clipboard?.writeText(text);
    });
    actions.append(copy);
    if (text.trim()) {
      const speak = iconLabelButton('act-btn', 'volume', t('action.speak'));
      speak.addEventListener('click', () => {
        void api
          .speak(text)
          .catch((e: unknown) => system(t('speak.failed', { msg: errorMessage(e) })));
      });
      actions.append(speak);
    }
    body.append(actions);
  }

  box.append(row);
  scrollBottom();
  return bubble;
}

export function showWelcome(): void {
  const box = byId('messages');
  box.replaceChildren();
  box.classList.add('welcome-mode');
  setToolsOpen(true);
  const wrap = el('div', 'welcome');
  const art = el('div', 'welcome-art');
  art.innerHTML = mascotImg('kou-listen', 'welcome-mark');
  wrap.append(art);
  // 标题只留文字：品牌由上方那阿叩承担，再压一枚小印记只会糊成噪点。
  const title = el('h2');
  title.append(document.createTextNode(t('welcome.title')));
  wrap.append(title);
  wrap.append(
    el('p', undefined, t('welcome.body')),
  );
  const dims = el('div', 'welcome-dims');
  const names = store.config?.correction?.rubric.dimensions.map((d) => dimensionLabel(d.name)) ?? [
    t('dim.grammar'),
    t('dim.natural'),
    t('dim.variety'),
    t('dim.coherence'),
  ];
  for (const n of names) dims.append(el('span', undefined, n));
  wrap.append(dims);

  const chips = el('div', 'chips');
  for (const topic of TEMPLATES.slice(0, 3)) {
    const chip = el('button', 'chip', topic);
    chip.addEventListener('click', () => {
      const input = byId<HTMLTextAreaElement>('input');
      input.value = topic;
      input.focus();
      updateSendState();
    });
    chips.append(chip);
  }
  wrap.append(chips);
  box.append(wrap);
}

export function system(text: string): void {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const row = el('div', 'msg msg-system');
  row.append(el('div', 'sys', text));
  box.append(row);
  scrollBottom();
  announce(text);
}

/** 恢复会话后在对话流内高亮当前待答问题，避免只靠顶部小字。 */
export function currentPromptCard(prompt: string): void {
  if (!prompt.trim()) return;
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const row = el('div', 'msg msg-prompt');
  row.append(el('div', 'prompt-label', t('restore.currentPrompt')));
  row.append(el('div', 'prompt-text', prompt));
  box.append(row);
}

export function announce(text: string): void {
  const live = document.getElementById('live');
  if (live) live.textContent = text;
}

/** 评分/对话中的行内指示，避免用户只看到右上角的小 pill。 */
export function showThinking(label: string): HTMLElement {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const row = el('div', 'msg msg-coach thinking-row');
  const avatar = el('div', 'avatar-coach');
  avatar.innerHTML = mascotImg(
    coachMascot(store.config?.correction?.persona),
    'avatar-coach-img',
  );
  row.append(avatar);
  const body = el('div', 'msg-body');
  const bubble = el('div', 'bubble');
  fillTyping(bubble, label);
  body.append(bubble);
  row.append(body);
  box.append(row);
  scrollBottom();
  announce(label);
  return row;
}

/** 可操作的行内错误卡，替代灰色的一行系统提示。 */
export function showError(
  title: string,
  message: string,
  actions: ErrorAction[] = [],
): void {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  box.querySelector('.error-card')?.closest('.msg')?.remove();

  const row = el('div', 'msg msg-system');
  const card = el('div', 'error-card');
  card.setAttribute('role', 'alert');
  const errorTitle = el('div', 'error-title');
  setIcon(errorTitle, 'alert');
  errorTitle.append(el('span', undefined, title));
  card.append(errorTitle);
  card.append(el('div', 'error-message', message));
  if (actions.length > 0) {
    const bar = el('div', 'error-actions');
    for (const action of actions) {
      const btn = el('button', 'error-btn', action.label);
      btn.addEventListener('click', action.onClick);
      bar.append(btn);
    }
    card.append(bar);
  }
  row.append(card);
  box.append(row);
  scrollBottom();
  announce(t('system.announce', { title, message }));
}

export function clearError(): void {
  byId('messages').querySelector('.error-card')?.closest('.msg')?.remove();
}

/**
 * 聆听态：噗噜在对话流里探头，说"正在听"。
 * 识别开始时插入、结束时移除，不占用对话历史的行。
 */
export function showListening(): void {
  hideListening();
  const box = byId('messages');
  const row = el('div', 'msg msg-system mascot-listen-row');
  const art = el('div', 'mascot-listen-art');
  art.innerHTML = mascotImg('pulu-speak');
  row.append(art);
  row.append(el('div', 'sys', t('family.listening')));
  box.append(row);
  scrollBottom();
}

export function hideListening(): void {
  byId('messages').querySelector('.mascot-listen-row')?.remove();
}

export function errorMessage(e: unknown): string {
  if (e instanceof ApiError) return e.message;
  const text = String(e);
  return text.replace(/^Error:\s*/, '');
}

export function fillTyping(node: HTMLElement, label: string): void {
  node.classList.add('typing');
  node.setAttribute('aria-label', label);
  for (let i = 0; i < 3; i += 1) node.append(el('span', 'typing-dot'));
}

/** 恢复会话：按时间重放对话，并把每次评分挂回对应的用户回答。 */
export function renderRestoredHistory(history: SessionHistory): void {
  const box = byId('messages');
  box.replaceChildren();
  box.classList.remove('welcome-mode');

  const scoresByTurn = new Map<string, ScoreRecord[]>();
  const sortedScores = [...history.scores].sort(
    (a, b) => a.created_at - b.created_at || a.attempt - b.attempt,
  );
  for (const score of sortedScores) {
    const list = scoresByTurn.get(score.turn_id) ?? [];
    list.push(score);
    scoresByTurn.set(score.turn_id, list);
  }

  const turnsById = new Map(history.turns.map((turn) => [turn.id, turn]));
  const released = (score: ScoreRecord): boolean => {
    const turn = turnsById.get(score.turn_id);
    return (
      turn?.state === 'turn_complete' &&
      score.attempt === turn.attempts &&
      score.verdict === 'needs_correction'
    );
  };
  const used = new Map<string, number>();
  const messages = [...history.messages].sort((a, b) => a.created_at - b.created_at);
  for (const msg of messages) {
    if (msg.role !== 'user') {
      addMessage('coach', msg.content);
      continue;
    }
    const bubble = addMessage('user', msg.content);
    const row = bubble.closest<HTMLElement>('.msg');
    const list = scoresByTurn.get(msg.turn_id) ?? [];
    const index = used.get(msg.turn_id) ?? 0;
    const score = list[index];
    if (score) {
      const { report, verdict } = reportFromScore(score);
      attachScore(row, report, {
        attempt: score.attempt,
        released: released(score),
        verdict,
        scroll: false,
      });
      used.set(msg.turn_id, index + 1);
    }
  }

  // 兜底：有评分但缺少对应消息时，仍把评分展示出来。
  const orphaned = sortedScores.filter((s) => (used.get(s.turn_id) ?? 0) === 0);
  if (orphaned.length > 0) {
    const bubble = addMessage('user', t('walk.orphan'));
    const row = bubble.closest<HTMLElement>('.msg');
    for (const score of orphaned) {
      const { report, verdict } = reportFromScore(score);
      attachScore(row, report, {
        attempt: score.attempt,
        released: released(score),
        verdict,
        scroll: false,
      });
    }
  }

  if (messages.length === 0 && orphaned.length === 0) {
    box.append(mascotEmpty('ka-blank', t('family.empty.restore'), 'lg'));
  }
  scrollBottom();
}
