/**
 * 对话复盘：把一整段对话拆开看——哪里说得好、哪里卡壳、下一步练什么。
 *
 * 打分看的是「这一句」，复盘看的是「整段对话」，所以这里拿的是整段记录，
 * 由后端交给模型分析，前端只负责把结论摆出来。
 */
import { api } from '../bridge';
import { t } from '../i18n';
import { el, byId } from '../lib/dom';
import { errorMessage } from './messages';
import type { Session, SessionReview } from '../types/desktop';

/** 当前正在复盘的会话；重新复盘时用得上。 */
let current: Session | null = null;

export function closeReview(): void {
  byId('review-mask').classList.add('hidden');
  current = null;
}

export async function openReview(session: Session): Promise<void> {
  current = session;
  byId('review-mask').classList.remove('hidden');
  byId('review-sub').textContent = session.topic;
  byId('review-note').textContent = '';
  await refreshReview();
}

export async function refreshReview(): Promise<void> {
  const body = byId('review-body');
  const note = byId('review-note');
  if (!current) {
    body.replaceChildren(el('div', 'side-empty', t('review.noSession')));
    return;
  }
  body.replaceChildren(el('div', 'side-empty', t('review.loading')));
  note.textContent = '';
  try {
    const review = await api.analyzeSession(current.id);
    body.replaceChildren(renderReview(review));
    note.textContent = t('review.note');
  } catch (e) {
    body.replaceChildren(el('div', 'side-empty', t('review.failed', { msg: errorMessage(e) })));
  }
}

function renderReview(review: SessionReview): HTMLElement {
  const wrap = el('div', 'review');

  if (review.summary) {
    wrap.append(el('p', 'review-summary', review.summary));
  }

  if (review.highlights.length) {
    const block = el('section', 'review-block');
    block.append(el('h3', 'review-block-title', t('review.highlights')));
    const list = el('ul', 'review-list');
    for (const item of review.highlights) list.append(el('li', undefined, item));
    block.append(list);
    wrap.append(block);
  }

  if (review.issues.length) {
    const block = el('section', 'review-block');
    block.append(el('h3', 'review-block-title', t('review.issues')));
    for (const issue of review.issues) {
      const card = el('div', 'review-issue');
      if (issue.quote) card.append(el('div', 'review-issue-quote', issue.quote));
      if (issue.problem) card.append(el('div', 'review-issue-problem', issue.problem));
      if (issue.better) {
        const better = el('div', 'review-issue-better');
        better.append(el('span', 'review-issue-better-tag', t('review.better')));
        better.append(el('span', undefined, issue.better));
        const use = el('button', 'score-upgrade-use', t('score.upgradeUse'));
        use.type = 'button';
        use.addEventListener('click', () => fillInput(issue.better));
        better.append(use);
        card.append(better);
      }
      block.append(card);
    }
    wrap.append(block);
  }

  if (review.next_steps.length) {
    const block = el('section', 'review-block');
    block.append(el('h3', 'review-block-title', t('review.nextSteps')));
    const list = el('ul', 'review-list');
    for (const item of review.next_steps) list.append(el('li', undefined, item));
    block.append(list);
    wrap.append(block);
  }

  if (review.recommended_topics.length) {
    const block = el('section', 'review-block');
    block.append(el('h3', 'review-block-title', t('review.topics')));
    const chips = el('div', 'review-topics');
    for (const topic of review.recommended_topics) {
      const chip = el('button', 'chip', topic);
      chip.type = 'button';
      chip.addEventListener('click', () => fillInput(topic));
      chips.append(chip);
    }
    block.append(chips);
    wrap.append(block);
  }

  return wrap;
}

/** 把一句话填进输入框：复盘里看到更好的说法，可以直接改一改再说一遍。 */
function fillInput(text: string): void {
  const input = document.getElementById('input') as HTMLTextAreaElement | null;
  if (!input) return;
  input.value = text;
  input.style.height = 'auto';
  input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
  input.focus();
}
