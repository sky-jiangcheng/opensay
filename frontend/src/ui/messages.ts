/**
 * 对话画布：消息气泡、系统提示、行内错误卡、欢迎页与历史回放。
 * 只负责呈现；打分判定来自后端。
 */
import { api, ApiError } from '../bridge';
import { mascotEmpty, mascotImg } from '../mascots';
import { languageName, t, uiLanguageName } from '../i18n';
import { el, byId, iconLabelButton, scrollBottom } from '../lib/dom';
import { reportFromScore } from '../lib/verdict';
import { clock } from '../lib/format';
import type { MessageRole } from '../lib/types';
import { store } from '../state/store';
import type { ScoreRecord, SessionHistory } from '../types/desktop';
import { setIcon } from '../icons';
import { attachScore } from './score';
import { setToolsOpen, updateSendState } from './shell';
import {
  coachLabel,
  currentRole,
  roleAvatar,
  rolePicker,
  roleRelation,
  roleTopics,
} from './roles';

/**
 * 模板话题：后端角色话题取不到时的兜底。
 *
 * 正常情况下话题来自 `core/src/roles.rs`——每个角色自带一套场景，
 * 换人即换话题。
 */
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

/**
 * 每一侧都有一个人物：
 * 左边是当前陪练角色（妈妈 / 爸爸 / 老师 / 同学 / 鹦鹉），
 * 右边是用户本人——主角阿叩。
 *
 * 陪练里还多一个说中文的角色（小译）：她的气泡走 `hint`，
 * 单独一张脸、单独一种底色，一眼能看出「这句是中文提示，不是对话」。
 */
export function addMessage(role: MessageRole, text: string): HTMLElement {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();

  const row = el('div', `msg msg-${role}`);
  if (role === 'coach') {
    const avatar = el('div', 'avatar-coach');
    avatar.innerHTML = mascotImg(roleAvatar(), 'avatar-coach-img');
    row.append(avatar);
  }
  if (role === 'hint') {
    const avatar = el('div', 'avatar-hint');
    avatar.innerHTML = mascotImg('yi-avatar', 'avatar-hint-img');
    row.append(avatar);
  }

  const body = el('div', 'msg-body');
  const meta = el('div', 'msg-meta');
  meta.append(el('span', 'msg-role', roleLabel(role)));
  meta.append(el('span', 'msg-time', clock()));
  body.append(meta);
  const bubble = el('div', 'bubble', text);
  body.append(bubble);
  row.append(body);
  if (role === 'user') {
    // 用户这一侧也有一张脸：阿叩——用户本人。
    // 头上只挂**这一轮**的奖牌（见 score.ts），不挂等级：
    // 等级在侧栏个人信息区常驻显示，每条回答旁边再报一遍是同一个数字反复出现。
    const avatar = el('div', 'avatar-user');
    avatar.innerHTML = mascotImg('kou-avatar', 'avatar-user-img');
    row.append(avatar);
  }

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

  if (role === 'hint') {
    // 中文提示里的小译：两个一键操作，外观与行为都区分开，不跟评分卡的「照抄」混淆。
    // 「照抄」= 填进输入框，直接发送就能用上；「复制」= 进剪贴板，自己粘贴。
    const actions = el('div', 'msg-actions');
    const use = iconLabelButton('act-btn act-btn--hint-use', 'template', t('hint.use'));
    use.title = t('hint.useTitle');
    use.addEventListener('click', () => {
      const input = byId<HTMLTextAreaElement>('input');
      input.value = text;
      input.style.height = 'auto';
      input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
      input.focus();
      updateSendState();
    });
    const copy = iconLabelButton('act-btn', 'copy', t('action.copy'));
    copy.addEventListener('click', () => {
      void navigator.clipboard?.writeText(text);
    });
    actions.append(use, copy);
    body.append(actions);
  }

  box.append(row);
  scrollBottom();
  return bubble;
}

/**
 * 用户气泡下方的辅助表达块。
 *
 * 翻译模式用它放「译文」，助力模式用它放「更优表达」。结构上它是
 * **用户那条消息的一部分**，不是对方说的话：挂在同一侧的 `msg-body` 里，
 * 靠一道左侧细线 + 小标签和原句分开。这样：
 * - 视觉上「我写的」和「它换成什么」是同一件事的两面，不会被读成两轮对话；
 * - 复制/朗读只作用于这一块本身，不会把原句一起念出来。
 *
 * 先放一个占位（`pending`），结果回来再原地替换——用户不用等模型说完才看到自己说了什么。
 */
export type AuxKind = 'translation' | 'upgrade';

const AUX_I18N: Record<
  AuxKind,
  {
    label: string;
    thinking: string;
    failed: string;
    retry: string;
    copyTitle: string;
    speakTitle: string;
  }
> = {
  translation: {
    label: 'translate.label',
    thinking: 'translate.thinking',
    failed: 'translate.failed',
    retry: 'translate.retry',
    copyTitle: 'translate.copyTitle',
    speakTitle: 'translate.speakTitle',
  },
  upgrade: {
    label: 'boost.label',
    thinking: 'boost.thinking',
    failed: 'boost.failed',
    retry: 'boost.retry',
    copyTitle: 'boost.copyTitle',
    speakTitle: 'boost.speakTitle',
  },
};

export function auxBlock(kind: AuxKind): HTMLElement {
  const cfg = AUX_I18N[kind];
  const block = el('div', `msg-${kind} pending`);
  const head = el('div', `msg-${kind}-head`);
  head.append(el('span', `msg-${kind}-label`, t(cfg.label)));
  block.append(head);
  const text = el('div', `msg-${kind}-text typing`);
  fillTyping(text, t(cfg.thinking));
  block.append(text);
  return block;
}

/**
 * 把辅助表达块插到用户气泡**正下方**。
 *
 * 不能简单 append 到 msg-body：气泡后面还挂着评分胶囊，append 会排到
 * 「72/100 · 需要修改」下面，读起来像辅助表达是评分的一部分。插在气泡之后，
 * 无论评分卡先来后到，位置都对。
 */
export function mountAux(body: HTMLElement, kind: AuxKind): HTMLElement {
  const block = auxBlock(kind);
  const bubble = body.querySelector('.bubble');
  if (bubble) bubble.after(block);
  else body.append(block);
  return block;
}

/** 结果回来后原地填充：清掉占位、写入正文、挂上复制与朗读。 */
export function fillAux(block: HTMLElement, kind: AuxKind, value: string): void {
  const cfg = AUX_I18N[kind];
  block.classList.remove('pending');
  const text = block.querySelector<HTMLElement>(`.msg-${kind}-text`);
  if (!text) return;
  text.classList.remove('typing');
  text.replaceChildren();
  text.textContent = value;

  const actions = el('div', `msg-${kind}-actions`);
  const copy = iconLabelButton('act-btn', 'copy', t('action.copy'));
  copy.title = t(cfg.copyTitle);
  copy.addEventListener('click', () => {
    void navigator.clipboard?.writeText(value);
  });
  const speak = iconLabelButton('act-btn', 'volume', t('action.speak'));
  speak.title = t(cfg.speakTitle);
  speak.addEventListener('click', () => {
    void api
      .speak(value)
      .catch((e: unknown) => system(t('speak.failed', { msg: errorMessage(e) })));
  });
  actions.append(copy);
  if (store.config?.tts?.enabled !== false) actions.append(speak);
  block.append(actions);
  scrollBottom();
}

/** 结果失败：把占位换成一行可重试的提示，而不是留一个永远转的圈。 */
export function failAux(block: HTMLElement, kind: AuxKind, onRetry: () => void): void {
  const cfg = AUX_I18N[kind];
  block.classList.remove('pending');
  block.classList.add('failed');
  const text = block.querySelector<HTMLElement>(`.msg-${kind}-text`);
  if (text) {
    text.classList.remove('typing');
    text.replaceChildren();
    text.textContent = t(cfg.failed);
  }
  block.querySelector(`.msg-${kind}-actions`)?.remove();
  const actions = el('div', `msg-${kind}-actions`);
  const retry = iconLabelButton('act-btn', 'history', t(cfg.retry));
  retry.addEventListener('click', () => {
    block.classList.remove('failed');
    block.classList.add('pending');
    block.querySelector(`.msg-${kind}-actions`)?.remove();
    if (text) {
      text.classList.add('typing');
      text.replaceChildren();
      fillTyping(text, t(cfg.thinking));
    }
    onRetry();
  });
  actions.append(retry);
  block.append(actions);
}

// 翻译模式的历史接口：保留为薄封装，历史回放仍按「译文」还原。
export function translationBlock(): HTMLElement {
  return auxBlock('translation');
}

export function mountTranslation(body: HTMLElement): HTMLElement {
  return mountAux(body, 'translation');
}

export function fillTranslation(block: HTMLElement, translated: string): void {
  fillAux(block, 'translation', translated);
}

export function failTranslation(block: HTMLElement, onRetry: () => void): void {
  failAux(block, 'translation', onRetry);
}

/** 助力模式的辅助块接口：气泡下放「更优表达」。 */
export function mountUpgrade(body: HTMLElement): HTMLElement {
  return mountAux(body, 'upgrade');
}

export function fillUpgrade(block: HTMLElement, upgrade: string): void {
  fillAux(block, 'upgrade', upgrade);
}

export function failUpgrade(block: HTMLElement, onRetry: () => void): void {
  failAux(block, 'upgrade', onRetry);
}

export interface WritingCardActions {
  onPolish: (card: HTMLElement) => void;
  onEdit: (card: HTMLElement) => void;
  onRemove: (card: HTMLElement) => void;
}

/** One draft paragraph. The draft stays visible until its polished result is adopted. */
export function addWritingDraft(text: string, actions: WritingCardActions): HTMLElement {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const card = el('article', 'writing-card');
  card.dataset.draft = text;

  const head = el('div', 'writing-card-head');
  const title = el(
    'span',
    'writing-card-title',
    t('writing.draft', { n: box.querySelectorAll('.writing-card').length + 1 }),
  );
  const tools = el('div', 'writing-card-tools');
  const polish = el('button', 'act-btn', t('writing.polish'));
  polish.type = 'button';
  polish.addEventListener('click', () => actions.onPolish(card));
  const edit = el('button', 'act-btn', t('writing.edit'));
  edit.type = 'button';
  edit.addEventListener('click', () => actions.onEdit(card));
  const remove = el('button', 'act-btn', t('writing.remove'));
  remove.type = 'button';
  remove.addEventListener('click', () => actions.onRemove(card));
  tools.append(polish, edit, remove);
  head.append(title, tools);

  card.append(head, el('div', 'writing-card-draft', text), el('div', 'writing-card-result hidden'));
  box.append(card);
  scrollBottom();
  return card;
}

/** Fill the inline result of a draft card with the polished English paragraph. */
export function showWritingResult(
  card: HTMLElement,
  text: string,
  onAdopt: () => void,
  onRetry: () => void,
): void {
  const result = card.querySelector<HTMLElement>('.writing-card-result');
  if (!result) return;
  result.replaceChildren();
  result.classList.remove('hidden');
  result.append(el('div', 'writing-card-text', text));
  const actions = el('div', 'writing-card-actions');
  const adopt = el('button', 'act-btn writing-adopt', t('writing.adopt'));
  adopt.type = 'button';
  adopt.addEventListener('click', onAdopt);
  const retry = el('button', 'act-btn', t('action.retry'));
  retry.type = 'button';
  retry.addEventListener('click', onRetry);
  const copy = iconLabelButton('act-btn', 'copy', t('action.copy'));
  copy.addEventListener('click', () => {
    void navigator.clipboard?.writeText(text);
  });
  actions.append(adopt, retry, copy);
  result.append(actions);
  scrollBottom();
}

/** Turn a draft card into a body paragraph; the original draft folds away. */
export function markWritingAdopted(card: HTMLElement, no: number, polished: string): void {
  card.classList.add('adopted');
  card.dataset.paragraph = polished;
  const title = card.querySelector<HTMLElement>('.writing-card-title');
  if (title) title.textContent = t('writing.paragraph', { n: no });
  card.querySelector('.writing-card-tools')?.remove();

  const draft = card.querySelector<HTMLElement>('.writing-card-draft');
  if (draft) {
    const details = el('details', 'writing-card-original');
    details.append(el('summary', undefined, t('writing.original')));
    details.append(el('div', undefined, draft.textContent ?? ''));
    draft.replaceWith(details);
  }

  const result = card.querySelector<HTMLElement>('.writing-card-result');
  if (!result) return;
  result.replaceChildren();
  result.classList.remove('hidden');
  result.append(el('div', 'writing-card-text', polished));
  const actions = el('div', 'writing-card-actions');
  const copy = iconLabelButton('act-btn', 'copy', t('action.copy'));
  copy.addEventListener('click', () => {
    void navigator.clipboard?.writeText(polished);
  });
  actions.append(copy);
  result.append(actions);
}

/** Rebuild the article view from persisted draft/adopted message pairs. */
export function renderWritingHistory(history: SessionHistory): void {
  const box = byId('messages');
  box.replaceChildren();
  box.classList.remove('welcome-mode');
  store.articleParagraphs = [];
  let draft = '';
  for (const msg of [...history.messages].sort((a, b) => a.created_at - b.created_at)) {
    if (msg.role === 'user') {
      draft = msg.content;
      continue;
    }
    if (msg.role !== 'polished') continue;
    const card = addWritingDraft(draft, {
      onPolish: () => undefined,
      onEdit: () => undefined,
      onRemove: () => undefined,
    });
    markWritingAdopted(card, store.articleParagraphs.length + 1, msg.content);
    store.articleParagraphs.push(msg.content);
    draft = '';
  }
  if (box.childElementCount === 0) box.append(el('p', 'writing-empty', t('writing.empty')));
}

/** 气泡上的角色名。 */
function roleLabel(role: MessageRole): string {
  if (role === 'coach') return coachLabel();
  if (role === 'hint') return t('family.who.yi');
  if (role === 'translation') return t('translate.label');
  return t('role.user');
}

/**
 * 角色选择器：挑一个跟你说话的人。
 *
 * 换人不是换个头像而已——后端会换掉整套语气与场景话题，
 * 所以这里每一张脸都要带名字，让人知道自己在换什么。
 */
export function showWelcome(): void {
  const box = byId('messages');
  box.replaceChildren();
  box.classList.add('welcome-mode');
  setToolsOpen(true);
  const wrap = el('div', 'welcome');

  // 助力模式不展示评分维度与角色话题：这一段就是随手聊天，
  // 每句会给出更优表达，对方直接接话。
  if (store.mode === 'boost') {
    box.append(boostWelcome(wrap));
    return;
  }
  if (store.mode === 'writing') {
    box.append(writingWelcome(wrap));
    return;
  }

  const role = currentRole();
  const art = el('div', 'welcome-art');
  // 主视觉是主角阿叩（侧耳倾听）：你就是这个角色，主角得站在门口。
  art.innerHTML = mascotImg('kou-listen', 'welcome-mark');
  wrap.append(art);

  // 翻译模式换一套开场说明：这一屏唯一要讲清楚的是「你写母语，对方说目标语言」，
  // 沿用陪练那句「用英语作答」会直接把不会写的人挡在门外。
  const title = el('h2');
  if (store.mode === 'translate') {
    title.append(document.createTextNode(t('welcome.translateTitle')));
    wrap.append(title);
    wrap.append(
      el(
        'p',
        undefined,
        t('welcome.translateBody', {
          native: uiLanguageName(store.config?.app?.ui_language),
          target: languageName(store.config?.app?.language),
        }),
      ),
    );
  } else {
    title.append(document.createTextNode(t('welcome.title')));
    wrap.append(title);
    wrap.append(
      el('p', undefined, t('welcome.body', { lang: languageName(store.config?.app?.language) })),
    );
  }

  // 选人：换一个人，语气和话题都跟着换。
  // 关系说明跟着标签走，并带上当前角色名——它描述的是选中的那一张卡，
  // 不是整排卡；放在卡片下方居中会让人误读成整组介绍，还多占一行高度。
  const pick = el('div', 'welcome-pick');
  const labelRow = el('div', 'welcome-pick-label-row');
  labelRow.append(el('span', 'welcome-pick-label', t('role.pickLabel')));
  const rel = el('span', 'welcome-pick-rel');
  rel.append(el('b', undefined, coachLabel(role)));
  rel.append(document.createTextNode(` · ${roleRelation(role)}`));
  labelRow.append(rel);
  pick.append(labelRow);
  pick.append(rolePicker());
  wrap.append(pick);

  // 评分维度不在这里摆：输入区上方的目标栏已经常驻写着那四个维度，
  // 同一份清单摆两处只是重复，还把下面的话题按钮挤到屏幕外。

  // 话题来自当前角色：跟谁练，就聊谁的场景。
  wrap.append(topicChips(role));
  box.append(wrap);
}

/** 助力模式的欢迎页：不选角色、不摆话题模板库，给几句随手能聊的开场。 */
function boostWelcome(wrap: HTMLElement): HTMLElement {
  const art = el('div', 'welcome-art');
  art.innerHTML = mascotImg('kou-listen', 'welcome-mark');
  wrap.append(art);
  wrap.append(el('h2', undefined, t('welcome.boostTitle')));
  wrap.append(el('p', undefined, t('welcome.boostBody')));
  const chips = el('div', 'chips');
  for (const topic of TEMPLATES.slice(0, 3)) {
    chips.append(topicChip(topic));
  }
  wrap.append(chips);
  return wrap;
}

function writingWelcome(wrap: HTMLElement): HTMLElement {
  const art = el('div', 'welcome-art');
  art.innerHTML = mascotImg('kou-listen', 'welcome-mark');
  wrap.append(
    art,
    el('h2', undefined, t('writing.welcomeTitle')),
    el('p', undefined, t('writing.welcomeBody')),
  );
  return wrap;
}

/** 一个可点的话题按钮：点一下填进输入框，用户还能改。 */
function topicChip(topic: string): HTMLElement {
  const chip = el('button', 'chip', topic);
  chip.type = 'button';
  chip.addEventListener('click', () => {
    const input = byId<HTMLTextAreaElement>('input');
    input.value = topic;
    input.focus();
    updateSendState();
  });
  return chip;
}

/** 角色自带的话题（后端下发），取不到时退回兜底模板。 */
function topicChips(role: ReturnType<typeof currentRole>): HTMLElement {
  const topics = roleTopics(role);
  const list = topics.length > 0 ? topics : TEMPLATES;
  const chips = el('div', 'chips');
  for (const topic of list.slice(0, 3)) chips.append(topicChip(topic));
  return chips;
}

export interface SystemAction {
  label: string;
  onClick: () => void;
}

/**
 * 对话流里的系统提示。
 *
 * 带 `action` 时改成一块可点的提示：光说「去设置里改」等于把活推给用户，
 * 能一键解决的事就别让他自己找路。
 */
export function system(text: string, action?: SystemAction): void {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const row = el('div', action ? 'msg msg-notice' : 'msg msg-system');
  if (action) {
    const body = el('div', 'notice');
    body.append(el('span', 'notice-text', text));
    const btn = el('button', 'btn btn--ghost btn--sm', action.label);
    btn.type = 'button';
    btn.addEventListener('click', () => {
      row.remove();
      action.onClick();
    });
    body.append(btn);
    row.append(body);
  } else {
    row.append(el('div', 'sys', text));
  }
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
  avatar.innerHTML = mascotImg(roleAvatar(), 'avatar-coach-img');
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
 * 聆听态：当前陪练在对话流里探头，说"正在听"。
 * 识别开始时插入、结束时移除，不占用对话历史的行。
 */
export function showListening(): void {
  hideListening();
  const box = byId('messages');
  const row = el('div', 'msg msg-system mascot-listen-row');
  const art = el('div', 'mascot-listen-art');
  art.innerHTML = mascotImg(roleAvatar());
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
  // 译文要挂回它翻译的那条用户消息：同轮里最近的一条用户气泡。
  const lastUserRow = new Map<string, HTMLElement | null>();
  const messages = [...history.messages].sort((a, b) => a.created_at - b.created_at);
  for (const msg of messages) {
    if (msg.role === 'hint') {
      // 中文提示是陪练里的第二个角色，回看时也要还原成她自己的气泡。
      addMessage('hint', msg.content);
      continue;
    }
    // 译文 / 更优表达本就是用户那条消息的一部分：还原成气泡下方的辅助块，不单独成行。
    if (msg.role === 'translation' || msg.role === 'upgrade') {
      const kind = msg.role === 'translation' ? 'translation' : 'upgrade';
      const row = lastUserRow.get(msg.turn_id);
      const body = row?.querySelector<HTMLElement>('.msg-body');
      if (body) {
        // 每次都是「插到气泡正下方」：一轮里可能有多条用户消息，
        // 全都要各带自己的辅助表达，不能聚成一块。
        const block = mountAux(body, kind);
        if (kind === 'translation') fillTranslation(block, msg.content);
        else fillUpgrade(block, msg.content);
      }
      continue;
    }
    if (msg.role !== 'user') {
      addMessage('coach', msg.content);
      continue;
    }
    const bubble = addMessage('user', msg.content);
    const row = bubble.closest<HTMLElement>('.msg');
    lastUserRow.set(msg.turn_id, row);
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
