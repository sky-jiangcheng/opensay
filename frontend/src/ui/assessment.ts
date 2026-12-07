/**
 * 洞察页的智能评估：不时告诉用户「你现在大概什么水平、该跟谁练、练什么」。
 *
 * 评估结果由模型根据**真实练习记录**给出，后端只负责取材与容错解析；
 * 推荐的角色与话题必须真实存在，否则一键设置会落到一个不存在的对象上。
 *
 * 渲染目标从侧栏的常驻卡改为「洞察」视图里的 sub-tab（#assessment-host）：
 * 侧栏不再被评估卡挤占，评估按需查看，与错题/进步合在同一页。
 */
import { api } from '../bridge';
import { t } from '../i18n';
import { el, byId } from '../lib/dom';
import { setIcon } from '../icons';
import { errorMessage } from './messages';
import { coachLabel } from './roles';
import { store } from '../state/store';
import type { LevelAssessment } from '../types/desktop';

/** 两次自动评估之间的最小间隔：评估要调模型，不能每说一句话就跑一次。 */
const AUTO_REFRESH_MS = 15 * 60 * 1000;

/** 卡片展开状态记在本地：下次进来还是那样，不用每次重新展开。 */
const EXPAND_KEY = 'opensay.assessmentExpanded';

let expanded = localStorage.getItem(EXPAND_KEY) === '1';
let lastAutoAt = 0;
let loading = false;
let assessment: LevelAssessment | null = null;

/** 评估卡的宿主：洞察视图里的那块（mountInsights 创建）。缺失时安全返回 null。 */
function host(): HTMLElement | null {
  const node = document.getElementById('assessment-host');
  return node ? (node as HTMLElement) : null;
}

/** 把评估卡的宿主清空；没数据时不占地方。 */
export function mountAssessment(): void {
  const hostEl = host();
  if (!hostEl) return;
  hostEl.replaceChildren();
}

/**
 * 评估当前水平。
 *
 * `auto` 为真时按间隔节流：每轮练完都评估既慢又费额度。
 * `silent` 为真时失败也不出声——启动时还没练过，后端会直接拒绝，
 * 那不是错误，安静收起来就行。
 */
export async function refreshAssessment(auto = false, silent = false): Promise<void> {
  const hostEl = host();
  if (!hostEl) return;
  if (auto) {
    const now = Date.now();
    if (now - lastAutoAt < AUTO_REFRESH_MS || loading) return;
    lastAutoAt = now;
  }
  if (loading) return;
  loading = true;
  try {
    const result = await api.assessLevel();
    assessment = result;
    renderAssessment(hostEl, result);
  } catch (e) {
    if (!auto && !silent) {
      if (assessment) {
        // 上一次的结果还在，就别把它抹掉，只补一条提示。
        hostEl.append(el('div', 'assessment-hint', t('assessment.failed', { msg: errorMessage(e) })));
      } else {
        hostEl.replaceChildren(el('div', 'assessment-hint', t('assessment.failed', { msg: errorMessage(e) })));
      }
    }
  } finally {
    loading = false;
  }
}

/**
 * 语言切换后重绘卡片：用缓存的结果，不重新调模型。
 */
export function rerenderAssessment(): void {
  const hostEl = host();
  if (!hostEl || !assessment) return;
  renderAssessment(hostEl, assessment);
}

/**
 * 画评估卡片。
 *
 * 默认只露一行（标题 + 等级），点开才看细节——侧栏的空间是会话列表的，
 * 评估卡不该把它挤没了。展开状态记在本地，下次进来还是那样。
 */
function renderAssessment(host: HTMLElement, result: LevelAssessment): void {
  host.replaceChildren();
  host.classList.remove('hidden');

  const head = el('button', 'assessment-head');
  head.type = 'button';
  head.setAttribute('aria-expanded', String(expanded));
  head.append(el('span', 'assessment-title', t('assessment.title')));
  head.append(el('span', 'assessment-level', result.level || t('assessment.unknown')));
  const chevron = el('span', 'assessment-chevron');
  setIcon(chevron, expanded ? 'chevron-down' : 'chevron-right');
  head.append(chevron);
  head.addEventListener('click', () => {
    expanded = !expanded;
    localStorage.setItem(EXPAND_KEY, expanded ? '1' : '0');
    renderAssessment(host, result);
  });

  const refresh = el('button', 'assessment-refresh');
  refresh.type = 'button';
  refresh.textContent = '↻';
  refresh.title = t('assessment.refresh');
  refresh.setAttribute('aria-label', t('assessment.refresh'));
  refresh.addEventListener('click', (event) => {
    event.stopPropagation();
    void refreshAssessment();
  });

  // 标题与刷新键**并排**排在一行里：早先把刷新键绝对定位在标题右上角，
  // 结果它盖住了标题里的折叠箭头——点箭头变成了点刷新。
  const row = el('div', 'assessment-row');
  row.append(head, refresh);
  host.append(row);

  const body = el('div', 'assessment-body');
  if (!expanded) {
    body.classList.add('hidden');
    host.append(body);
    return;
  }

  if (result.score_range) {
    body.append(el('div', 'assessment-range', result.score_range));
  }
  if (result.evidence) {
    body.append(el('div', 'assessment-evidence', result.evidence));
  }

  if (result.strengths.length || result.weaknesses.length) {
    const list = el('div', 'assessment-points');
    for (const item of result.strengths) {
      list.append(el('div', 'assessment-point assessment-point--good', `+ ${item}`));
    }
    for (const item of result.weaknesses) {
      list.append(el('div', 'assessment-point assessment-point--weak', `− ${item}`));
    }
    body.append(list);
  }

  const rec = el('div', 'assessment-rec');
  if (result.recommended_role) {
    rec.append(el('span', 'assessment-rec-role', t('assessment.role', { name: coachLabel(result.recommended_role) })));
  }
  if (result.recommended_topics.length) {
    rec.append(el('span', 'assessment-rec-topics', result.recommended_topics.join(' · ')));
  }
  if (rec.childElementCount > 0) body.append(rec);

  const apply = el('button', 'assessment-apply', t('assessment.apply'));
  apply.type = 'button';
  apply.disabled = !result.recommended_role && result.recommended_topics.length === 0;
  apply.addEventListener('click', () => void applyAssessment(result));
  body.append(apply);
  host.append(body);
}

/**
 * 一键应用推荐：换陪练对象 + 把推荐话题填进输入框。
 *
 * 只改角色，不自动开新会话：正在进行的对话不该被建议打断，
 * 用户自己决定什么时候换、换到哪一段。
 */
async function applyAssessment(result: LevelAssessment): Promise<void> {
  const role = result.recommended_role;
  if (role) {
    try {
      store.config = await api.setRole(role);
    } catch (e) {
      const note = byId('review-note');
      note.textContent = t('assessment.applyFailed', { msg: errorMessage(e) });
      return;
    }
  }
  const topic = result.recommended_topics[0];
  if (topic) {
    const input = document.getElementById('input') as HTMLTextAreaElement | null;
    if (input) {
      input.value = topic;
      input.focus();
    }
  }
  document.dispatchEvent(new CustomEvent('opensay:role-change'));
  const hostEl = host();
  if (hostEl) {
    const hint = el('div', 'assessment-applied', t('assessment.applied', { name: role ? coachLabel(role) : coachLabel() }));
    hostEl.append(hint);
    window.setTimeout(() => hint.remove(), 4000);
  }
}
