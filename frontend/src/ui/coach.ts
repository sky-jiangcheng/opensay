/**
 * 教练对话流：提交、打分、老师回复、自由对话。
 *
 * 打分判定完全由后端给出：实时路径读状态机最后一次 `apply_score` 转移的 verdict，
 * 这里不再按阈值重算。
 */
import { api, ApiError } from '../bridge';
import { t } from '../i18n';
import { byId } from '../lib/dom';
import { coachFeedbackPrompt, followUpQuestion } from '../lib/feedback';
import { stateLabel } from '../lib/labels';
import { authoritativeVerdict, wasReleased } from '../lib/verdict';
import { store } from '../state/store';
import type { MachineSnapshot } from '../types/desktop';
import {
  addMessage,
  announce,
  clearError,
  errorMessage,
  fillTyping,
  showError,
  showThinking,
  showWelcome,
  system,
  type ErrorAction,
} from './messages';
import { openSettings } from './settings';
import { renderGoal, renderHeader, updateSendState } from './shell';
import { attachScore } from './score';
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
    full = await api.chat(store.chatHistory);
  } catch (e) {
    target.closest('.msg')?.remove();
    throw e;
  } finally {
    store.streamTarget = null;
  }
  const streamed = target.textContent ?? '';
  const text = full || streamed;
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

export async function runFreeChat(
  text: string,
  opts: { appendUser?: boolean } = {},
): Promise<void> {
  if (!store.session || store.busy) return;
  const { appendUser = true } = opts;
  clearError();
  store.busy = true;
  renderHeader();
  if (appendUser) {
    addMessage('user', text);
    await api.recordMessage('user', text).catch(() => undefined);
  }
  try {
    await streamCoachReply(text, { pushUser: appendUser });
  } catch (e) {
    showError(t('chat.failed'), errorMessage(e), [
      {
        label: t('action.retry'),
        onClick: () => {
          clearError();
          void runFreeChat(text, { appendUser: false });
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

/** 陪练主流程：提交 → 打分 → 展示权威判定 → 老师回复 → 下一轮。 */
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
  try {
    await api.submit();
    scored = await api.score(topic, text);
  } catch (e) {
    thinking.remove();
    try {
      store.snapshot = await api.cancelSubmit();
    } catch {
      try {
        store.snapshot = await api.snapshot();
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
  const total = scored.last_report?.total;
  announce(
    total != null
      ? t('score.announceTotal', {
        total,
        verdict: released ? t('verdict.released') : stateLabel(scored.state),
      })
      : t('score.announceState', { state: stateLabel(scored.state) }),
  );

  if (scored.state === 'turn_complete') {
    try {
      const reply = await streamCoachReply(
        scored.last_report
          ? coachFeedbackPrompt(topic, text, scored.last_report)
          : `当前问题：${topic}\n我的回答：${text}`,
      );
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
  store.lastAnswerRow = null;
  localStorage.removeItem(ACTIVE_KEY);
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

  if (!store.session && store.mode === 'free') {
    await startFreeSession(text);
    return;
  }

  if (!store.session) {
    store.busy = true;
    renderHeader();
    try {
      const created = await api.startSession(text);
      store.session = created;
      store.lastAnswerRow = null;
      localStorage.setItem(ACTIVE_KEY, created.id);
      store.snapshot = await api.snapshot();
      const intro = t('chat.intro', { topic: text });
      addMessage('user', text);
      addMessage('coach', intro);
      store.chatHistory = [
        { role: 'user', content: `话题：${text}` },
        { role: 'assistant', content: intro },
      ];
      await api.recordMessage('assistant', intro).catch(() => undefined);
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

  if (store.mode === 'free') {
    await runFreeChat(text);
    return;
  }
  await runScore(text);
}

/**
 * 自由对话没有会话时，先建一个「自由对话」会话再发送；
 * 不能把用户的第一句话当成话题，否则侧栏会出现一句被误命名为话题的聊天。
 */
export async function startFreeSession(first: string): Promise<void> {
  store.busy = true;
  renderHeader();
  try {
    const created = await api.startSession(t('chat.freeTopic'));
    store.session = created;
    store.lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, created.id);
    store.snapshot = await api.snapshot();
    store.chatHistory = [];
    system(t('chat.freeStarted'));
    await refreshSessions();
    renderHeader();
    renderGoal();
  } catch (e) {
    byId<HTMLTextAreaElement>('input').value = first;
    showError(t('chat.freeCreateFailed'), errorMessage(e), [
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
    store.busy = false;
    renderHeader();
    updateSendState();
    return;
  }
  store.busy = false;
  await runFreeChat(first);
}
