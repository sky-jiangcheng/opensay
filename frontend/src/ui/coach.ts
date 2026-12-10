/**
 * 教练对话流：提交、打分、老师回复、自由对话。
 *
 * 打分判定完全由后端给出：实时路径读状态机最后一次 `apply_score` 转移的 verdict，
 * 这里不再按阈值重算。
 */
import { api, ApiError } from '../bridge';
import { t } from '../i18n';
import { byId, el } from '../lib/dom';
import { followUpQuestion } from '../lib/feedback';
import { stateLabel } from '../lib/labels';
import { authoritativeVerdict, wasReleased } from '../lib/verdict';
import { isSnapshot, store } from '../state/store';
import type { MachineSnapshot } from '../types/desktop';
import {
  addMessage,
  announce,
  clearError,
  errorMessage,
  failTranslation,
  fillTranslation,
  fillTyping,
  failUpgrade,
  fillUpgrade,
  mountTranslation,
  mountUpgrade,
  showError,
  showThinking,
  showWelcome,
  system,
  addWritingDraft,
  markWritingAdopted,
  showWritingResult,
  type ErrorAction,
  type WritingCardActions,
} from './messages';
import { openSettings } from './settings';
import { renderGoal, renderHeader, updateSendState, showChatView } from './shell';
import { attachScore } from './score';
import { refreshAwards } from './family';
import { refreshAssessment } from './assessment';
import { ACTIVE_KEY, refreshSessions, renderSessions } from './sessions';
import { renderTimeline } from './timeline';

/** 老师回复（流式）。 */
export async function streamCoachReply(
  prompt: string,
  opts: { pushUser?: boolean } = {},
): Promise<string> {
  const { pushUser = true } = opts;
  if (pushUser) store.chatHistory.push({ role: 'user', content: prompt });
  const target = addMessage('coach', '');
  fillTyping(target, t('coach.thinking'));
  store.streamTarget = target;
  let full = '';
  try {
    full = await api.chat(store.chatHistory, store.mode);
  } catch (e) {
    target.closest('.msg')?.remove();
    throw e;
  } finally {
    store.streamTarget = null;
  }
  const streamed = target.textContent ?? '';
  const text = full || streamed;
  if (!text.trim()) {
    // 模型偶尔一个字都没吐。留着空气泡用户只会以为界面坏了——
    // 移除它，交给调用方的错误卡给出「重试 / 设置」入口。
    target.closest('.msg')?.remove();
    throw new ApiError(t('chat.emptyReply'), 'empty', true);
  }
  target.classList.remove('typing');
  target.replaceChildren();
  target.textContent = text;
  store.chatHistory.push({ role: 'assistant', content: text });
  if (text.trim()) {
    // 先落库再返回，保证下一轮创建前回复已经归属当前轮次。
    await api.recordMessage('assistant', text).catch(() => undefined);
  }
  if (store.autoSpeak && store.config?.tts?.enabled !== false && text.trim()) {
    void api.speak(text).catch(() => undefined);
  }
  if (text.trim()) announce(text);
  return text;
}

/**
 * 翻译模式的一轮：用户写母语 → 气泡下面出译文 → 对方用目标语言接话。
 *
 * 译文与对方回复**合并成一次模型调用**：两者同源同时返回，界面一次填充，
 * 不会再出现「对话内容先出来、译文反而更晚」的卡顿。译文落库用
 * `translation` 角色，恢复会话时挂回同一条用户气泡，且不混进对话上下文
 * （否则对方会把译文再抄一遍）。
 */
export async function runTranslateChat(
  text: string,
  opts: { appendUser?: boolean; translation?: HTMLElement | null } = {},
): Promise<void> {
  if (!store.session || store.busy) return;
  const { appendUser = true } = opts;
  clearError();
  store.busy = true;
  renderHeader();
  updateSendState();

  let block = opts.translation ?? null;
  if (!block && appendUser) {
    const bubble = addMessage('user', text);
    const body = bubble.closest<HTMLElement>('.msg')?.querySelector<HTMLElement>('.msg-body');
    if (body) block = mountTranslation(body);
    await api.recordMessage('user', text).catch(() => undefined);
  }

  try {
    const { translation, reply } = await api.translateChat(store.chatHistory, text, 'translate');

    if (block) {
      const translated = translation.trim();
      if (translated) {
        fillTranslation(block, translated);
        // 自动朗读在这一句上是**译文**：用户说的是母语，念原文没有意义。
        if (store.autoSpeak && store.config?.tts?.enabled !== false) {
          void api.speak(translated).catch(() => undefined);
        }
        await api.recordMessage('translation', translated).catch(() => undefined);
      } else {
        failTranslation(block, () => void retryTranslation(block as HTMLElement, text));
      }
    }

    if (reply.trim()) {
      store.chatHistory.push({ role: 'user', content: text });
      store.chatHistory.push({ role: 'assistant', content: reply });
      addMessage('coach', reply);
      await api.recordMessage('assistant', reply).catch(() => undefined);
      if (store.autoSpeak && store.config?.tts?.enabled !== false) {
        void api.speak(reply).catch(() => undefined);
      }
      announce(reply);
    } else {
      showError(t('chat.failed'), t('chat.emptyReply'), [
        {
          label: t('action.retry'),
          onClick: () => {
            clearError();
            void runTranslateChat(text, { appendUser: false, translation: block });
          },
        },
        { label: t('action.openSettings'), onClick: openSettings },
      ]);
    }
  } catch (e) {
    showError(t('chat.failed'), errorMessage(e), [
      {
        label: t('action.retry'),
        onClick: () => {
          clearError();
          void runTranslateChat(text, { appendUser: false, translation: block });
        },
      },
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
  } finally {
    store.busy = false;
    renderHeader();
    updateSendState();
  }
  try {
    await refreshSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }
}

/** 让用户点「重试翻译」时只重跑译文，不重发对话。 */
async function retryTranslation(block: HTMLElement, text: string): Promise<void> {
  try {
    const translated = (await api.translate(text, 'translate')).trim();
    if (!translated) {
      failTranslation(block, () => void retryTranslation(block, text));
      return;
    }
    fillTranslation(block, translated);
    await api.recordMessage('translation', translated).catch(() => undefined);
  } catch {
    failTranslation(block, () => void retryTranslation(block, text));
  }
}

export async function restartRound(seedText = ''): Promise<void> {
  if (store.busy) return;
  store.busy = true;
  renderHeader();
  try {
    store.snapshot = await api.reset();
    clearError();
    if (seedText) {
      const input = byId<HTMLTextAreaElement>('input');
      input.value = seedText;
      input.focus();
    }
    system(t('restart.done'));
    renderHeader();
    renderGoal();
    renderTimeline();
  } catch (e) {
    showError(t('restart.failed'), errorMessage(e), [
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
  } finally {
    store.busy = false;
    renderHeader();
    updateSendState();
  }
}

export async function continueTurn(): Promise<void> {
  if (store.busy) return;
  store.busy = true;
  renderHeader();
  try {
    store.snapshot = await api.nextTurn(store.session?.topic);
    clearError();
    system(t('next.done'));
    renderHeader();
    renderGoal();
    renderTimeline();
  } catch (e) {
    showError(t('next.failed'), errorMessage(e), [
      { label: t('action.retry'), onClick: () => void continueTurn() },
    ]);
  } finally {
    store.busy = false;
    renderHeader();
    updateSendState();
  }
}

/**
 * 助力模式的一轮：用户说一句 → 气泡下给出更高级、更地道的表达 →
 * 对方直接用目标语言接话续聊。
 *
 * 更优表达与对话回复**合并成一次模型调用**，两者同时回来，界面一次填充，
 * 不会出现「对话已说完、表达还没到」的等待。回复里会按语境提出问题，
 * 自然引导对话继续。
 */
export async function runBoostChat(
  text: string,
  opts: { appendUser?: boolean; upgrade?: HTMLElement | null } = {},
): Promise<void> {
  if (!store.session || store.busy) return;
  const { appendUser = true } = opts;
  clearError();
  store.busy = true;
  renderHeader();
  let block: HTMLElement | null = opts.upgrade ?? null;
  if (appendUser) {
    const bubble = addMessage('user', text);
    const body = bubble.closest<HTMLElement>('.msg')?.querySelector<HTMLElement>('.msg-body');
    block = body ? mountUpgrade(body) : null;
    await api.recordMessage('user', text).catch(() => undefined);
  }

  try {
    const { upgrade, reply } = await api.boostChat(store.chatHistory, text, 'boost');

    if (block) {
      const polished = upgrade.trim();
      if (polished) {
        fillUpgrade(block, polished);
        await api.recordMessage('upgrade', polished).catch(() => undefined);
      } else {
        failUpgrade(block, () => void retryUpgrade(block as HTMLElement, text));
      }
    }

    if (reply.trim()) {
      store.chatHistory.push({ role: 'user', content: text });
      store.chatHistory.push({ role: 'assistant', content: reply });
      addMessage('coach', reply);
      await api.recordMessage('assistant', reply).catch(() => undefined);
      if (store.autoSpeak && store.config?.tts?.enabled !== false) {
        void api.speak(reply).catch(() => undefined);
      }
      announce(reply);
    } else {
      showError(t('chat.failed'), t('chat.emptyReply'), [
        {
          label: t('action.retry'),
          onClick: () => {
            clearError();
            void runBoostChat(text, { appendUser: false, upgrade: block });
          },
        },
        { label: t('action.openSettings'), onClick: openSettings },
      ]);
    }
  } catch (e) {
    showError(t('chat.failed'), errorMessage(e), [
      {
        label: t('action.retry'),
        onClick: () => {
          clearError();
          void runBoostChat(text, { appendUser: false, upgrade: block });
        },
      },
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
  } finally {
    store.busy = false;
    renderHeader();
    updateSendState();
  }
  try {
    await refreshSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }
}

/** 让用户点「重试更优表达」时只重跑表达，不重发对话。 */
async function retryUpgrade(block: HTMLElement, text: string): Promise<void> {
  try {
    const { upgrade } = await api.boostChat(store.chatHistory, text, 'boost');
    const polished = upgrade.trim();
    if (!polished) {
      failUpgrade(block, () => void retryUpgrade(block, text));
      return;
    }
    fillUpgrade(block, polished);
    await api.recordMessage('upgrade', polished).catch(() => undefined);
  } catch {
    failUpgrade(block, () => void retryUpgrade(block, text));
  }
}

/**
 * 后端返回的状态机快照必须像个快照。
 *
 * IPC 偶尔会带回 null 或结构不对的值（比如后端版本不一致、命令 panic 后返回空）。
 * 这种情况下不能让它炸在下一行的 `scored.last_report` 上——
 * 整个回合会静默卡住，用户只看到界面不动。按失败处理，才有重试按钮可点。
 */

/** 陪练主流程：提交 → 一次调用拿到打分+接话 → 展示判定 → 下一轮。 */
export async function runScore(
  text: string,
  opts: { appendUser?: boolean } = {},
): Promise<void> {
  if (!store.session || store.busy) return;
  const { appendUser = true } = opts;
  const session = store.session;
  const topic = store.snapshot?.prompt.trim() || session.topic;
  clearError();
  store.busy = true;
  renderHeader();
  updateSendState();
  if (appendUser || !store.lastAnswerRow) {
    const bubble = addMessage('user', text);
    store.lastAnswerRow = bubble.closest<HTMLElement>('.msg');
  }
  const thinking = showThinking(t('score.thinking'));

  let scored: MachineSnapshot;
  let reply = '';
  try {
    await api.submit();
    // 一次交互同时拿到打分与老师接话：分数、评语、回复一起回来，
    // 不再先等打分、再等对话两次推理。
    const recent = store.chatHistory
      .slice(-6)
      .map((m) => `${m.role === 'user' ? '我' : '对方'}：${m.content}`)
      .join('\n');
    const turn = await api.coachTurn(topic, text, recent);
    reply = (turn.reply ?? '').trim();
    // 打分结果照旧走状态机落库，历史与判定和旧链路一致。
    const raw = await api.applyScore(turn.report, topic, text, store.mode);
    if (!isSnapshot(raw)) throw new ApiError(t('score.badResponse'), 'internal', true);
    scored = raw;
  } catch (e) {
    thinking.remove();
    try {
      const cancelled = await api.cancelSubmit();
      if (isSnapshot(cancelled)) store.snapshot = cancelled;
    } catch {
      try {
        const current = await api.snapshot();
        if (isSnapshot(current)) store.snapshot = current;
      } catch {
        // 保持原快照，至少让 UI 可继续操作。
      }
    }
    store.busy = false;
    renderHeader();
    renderGoal();
    updateSendState();
    const actions: ErrorAction[] = [];
    if (!(e instanceof ApiError) || e.retryable) {
      actions.push({
        label: t('action.retryScore'),
        onClick: () => {
          clearError();
          void runScore(text, { appendUser: false });
        },
      });
    }
    actions.push({ label: t('action.restartRound'), onClick: () => void restartRound(text) });
    actions.push({ label: t('action.openSettings'), onClick: openSettings });
    showError(t('score.failed'), errorMessage(e), actions);
    return;
  }

  thinking.remove();
  store.snapshot = scored;
  // 判定与放行都取后端给出的权威结果，前端不再按阈值重算。
  const verdict = authoritativeVerdict(scored);
  const released = wasReleased(scored);
  if (scored.last_report) {
    attachScore(store.lastAnswerRow, scored.last_report, {
      attempt: scored.attempts,
      released,
      verdict,
    });
  }
  renderHeader();
  renderGoal();
  renderTimeline();
  // 这一轮的分数已入库：等级与奖牌要跟着长。
  void refreshAwards();
  // 水平评估是「不时」的：按间隔节流，不每轮都去调模型。
  void refreshAssessment(true);
  const total = scored.last_report?.total;
  announce(
    total != null
      ? t('score.announceTotal', {
        total,
        verdict: released ? t('verdict.released') : stateLabel(scored.state),
      })
      : t('score.announceState', { state: stateLabel(scored.state) }),
  );

  // 老师接话已经随打分一起回来，直接贴进对话流并进入下一轮。
  if (reply) {
    addMessage('coach', reply);
    store.chatHistory.push({ role: 'user', content: text });
    store.chatHistory.push({ role: 'assistant', content: reply });
    await api.recordMessage('assistant', reply).catch(() => undefined);
    if (store.autoSpeak && store.config?.tts?.enabled !== false) {
      void api.speak(reply).catch(() => undefined);
    }
    announce(reply);
  }

  if (scored.state === 'turn_complete') {
    try {
      const nextPrompt = followUpQuestion(reply) ?? session.topic;
      store.snapshot = await api.nextTurn(nextPrompt);
      system(released ? t('score.releasedNext') : t('next.done'));
      renderHeader();
      renderGoal();
      renderTimeline();
    } catch (e) {
      showError(t('score.finishFailed'), errorMessage(e), [
        { label: t('action.continueNext'), onClick: () => void continueTurn() },
      ]);
    }
  } else if (scored.state === 'needs_correction') {
    system(t('score.needsCorrection', { n: scored.attempts, max: scored.max_attempts }));
  }

  // 小译的中文提示：兜底能力，失败不影响主链路。
  const hint = await api.coachHint(topic, text).catch(() => null);
  if (hint && hint.trim()) {
    addMessage('hint', hint.trim());
    await api.recordMessage('hint', hint.trim()).catch(() => undefined);
  }

  try {
    await refreshSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }
  store.busy = false;
  renderHeader();
  updateSendState();
}

export async function newSession(): Promise<void> {
  if (store.busy) return;
  store.session = null;
  store.snapshot = null;
  store.chatHistory = [];
  store.articleParagraphs = [];
  store.lastAnswerRow = null;
  localStorage.removeItem(ACTIVE_KEY);
  // 在轨迹 / 洞察页点「新对话」也要回到对话视图，欢迎页才看得见。
  showChatView();
  showWelcome();
  renderSessions();
  renderHeader();
  renderGoal();
  renderTimeline();
  updateSendState();
  byId<HTMLTextAreaElement>('input').focus();
}

export async function send(): Promise<void> {
  const input = byId<HTMLTextAreaElement>('input');
  const text = input.value.trim();
  if (!text || store.busy) return;
  input.value = '';
  input.style.height = 'auto';
  updateSendState();

  if (!store.session && store.mode === 'boost') {
    await startBoostSession(text);
    return;
  }

  if (!store.session && store.mode === 'translate') {
    await startTranslateSession(text);
    return;
  }

  if (!store.session && store.mode === 'writing') {
    await startWritingSession(text);
    return;
  }

  if (!store.session) {
    store.busy = true;
    renderHeader();
    try {
      const created = await api.startSession(text, null, store.mode);
      store.session = created;
      store.lastAnswerRow = null;
      localStorage.setItem(ACTIVE_KEY, created.id);
      store.snapshot = await api.snapshot();
      // 开场白是角色自己说的话（英文），由后端生成：前端不自己拼措辞，
      // 免得「对方一开口就是中文」，这一轮陪练等于白练。
      const intro = await api.chatOpening(text).catch(() => '');
      addMessage('user', text);
      if (intro) {
        addMessage('coach', intro);
        await api.recordMessage('assistant', intro).catch(() => undefined);
      }
      // 给模型的上下文也必须是英文：中文种子会把模型带偏。
      store.chatHistory = [
        { role: 'user', content: `Topic: ${text}` },
        ...(intro ? [{ role: 'assistant' as const, content: intro }] : []),
      ];
      await refreshSessions();
      renderHeader();
      renderGoal();
      announce(t('chat.started', { topic: text }));
    } catch (e) {
      input.value = text;
      updateSendState();
      showError(t('chat.createFailed'), errorMessage(e), [
        { label: t('action.openSettings'), onClick: openSettings },
      ]);
    } finally {
      store.busy = false;
      renderHeader();
      updateSendState();
    }
    return;
  }

  if (store.mode === 'writing') {
    addWritingDraft(text, writingCardActions());
    return;
  }
  if (store.mode === 'boost') {
    await runBoostChat(text);
    return;
  }
  if (store.mode === 'translate') {
    await runTranslateChat(text);
    return;
  }
  await runScore(text);
}

/**
 * 助力模式还没有会话时，先建一个「助力」会话再发送；
 * 不能把用户的第一句话当成话题，否则侧栏会出现一句被误命名为话题的聊天。
 */
export async function startBoostSession(first: string): Promise<void> {
  store.busy = true;
  renderHeader();
  try {
    const created = await api.startSession(t('chat.boostTopic'), null, 'boost');
    store.session = created;
    store.lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, created.id);
    store.snapshot = await api.snapshot();
    store.chatHistory = [];
    system(t('chat.boostStarted'));
    await refreshSessions();
    renderHeader();
    renderGoal();
  } catch (e) {
    byId<HTMLTextAreaElement>('input').value = first;
    showError(t('chat.boostCreateFailed'), errorMessage(e), [
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
    store.busy = false;
    renderHeader();
    updateSendState();
    return;
  }
  store.busy = false;
  await runBoostChat(first);
}

/**
 * 翻译模式还没有会话时：先建一段「翻译」会话，再跑这一轮。
 *
 * 话题用用户这句话本身：翻译模式的会话没有「题目」，第一句就是内容，
 * 侧栏直接显示这句原话，比一个空洞的「翻译」标题有用得多。
 */
export async function startTranslateSession(first: string): Promise<void> {
  store.busy = true;
  renderHeader();
  try {
    const created = await api.startSession(first, null, 'translate');
    store.session = created;
    store.lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, created.id);
    store.snapshot = await api.snapshot();
    store.chatHistory = [];
    await refreshSessions();
    renderHeader();
    renderGoal();
  } catch (e) {
    byId<HTMLTextAreaElement>('input').value = first;
    showError(t('chat.createFailed'), errorMessage(e), [
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
    store.busy = false;
    renderHeader();
    updateSendState();
    return;
  }
  store.busy = false;
  await runTranslateChat(first);
}

function writingCardActions(): WritingCardActions {
  return {
    onPolish: (card) => void polishWritingDraft(card),
    onEdit: (card) => {
      const input = byId<HTMLTextAreaElement>('input');
      input.value = card.dataset.draft ?? '';
      card.remove();
      input.focus();
      updateSendState();
    },
    onRemove: (card) => card.remove(),
  };
}

export async function startWritingSession(first: string): Promise<void> {
  store.busy = true;
  renderHeader();
  try {
    const created = await api.startSession(t('writing.articleTopic'), null, 'writing');
    store.session = created;
    store.snapshot = await api.snapshot();
    store.chatHistory = [];
    store.articleParagraphs = [];
    store.lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, created.id);
    await refreshSessions();
    renderHeader();
    renderGoal();
  } catch (e) {
    byId<HTMLTextAreaElement>('input').value = first;
    showError(t('chat.createFailed'), errorMessage(e), [
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
    store.busy = false;
    renderHeader();
    updateSendState();
    return;
  }
  store.busy = false;
  addWritingDraft(first, writingCardActions());
  renderHeader();
  updateSendState();
}

async function polishWritingDraft(card: HTMLElement): Promise<void> {
  const draft = card.dataset.draft?.trim() ?? '';
  if (!draft || store.busy || !store.session) return;
  const result = card.querySelector<HTMLElement>('.writing-card-result');
  result?.classList.remove('hidden');
  result?.replaceChildren(el('div', 'writing-card-text typing', t('writing.polishing')));
  clearError();
  store.busy = true;
  renderHeader();
  try {
    const polished = (
      await api.polishParagraph(store.session.topic, draft, [...store.articleParagraphs])
    ).trim();
    if (!polished) throw new Error('Empty polish result');
    showWritingResult(
      card,
      polished,
      () => void adoptWritingParagraph(card, polished),
      () => void polishWritingDraft(card),
    );
  } catch (e) {
    result?.classList.add('hidden');
    showError(t('chat.failed'), errorMessage(e), [
      {
        label: t('action.retry'),
        onClick: () => {
          clearError();
          void polishWritingDraft(card);
        },
      },
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
  } finally {
    store.busy = false;
    renderHeader();
    updateSendState();
  }
}

async function adoptWritingParagraph(card: HTMLElement, polished: string): Promise<void> {
  const draft = card.dataset.draft?.trim() ?? '';
  if (!draft || card.classList.contains('adopted') || store.busy) return;
  clearError();
  store.busy = true;
  renderHeader();
  try {
    await api.recordMessage('user', draft);
    await api.recordMessage('polished', polished);
    store.articleParagraphs.push(polished);
    markWritingAdopted(card, store.articleParagraphs.length, polished);
    await refreshSessions();
  } catch (e) {
    showError(t('chat.failed'), errorMessage(e), [
      {
        label: t('action.retry'),
        onClick: () => {
          clearError();
          void adoptWritingParagraph(card, polished);
        },
      },
    ]);
  } finally {
    store.busy = false;
    renderHeader();
    updateSendState();
  }
}
