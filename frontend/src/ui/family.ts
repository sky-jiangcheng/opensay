/**
 * 侧栏个人信息区：阿叩本人 + 等级 + 奖牌。
 *
 * 这一块回答一个问题：「我练了多少、现在什么水平」。
 * 数据来自后端的长期进步汇总，前端只做汇总与展示（规则见 lib/awards.ts）。
 *
 * 同一套渲染服务侧栏与设置面板两处：侧栏是常驻的，
 * 设置面板里再给一份完整的，方便在换模型的时候顺手看看自己到了哪。
 */
import { api } from '../bridge';
import { mascotImg } from '../mascots';
import { t } from '../i18n';
import { el } from '../lib/dom';
import { awardsFrom, MEDAL_ORDER, type MedalTier } from '../lib/awards';
import { thresholds, store } from '../state/store';

/** 奖牌档位 → 配色类。皇冠最高，其次金、银、铜。 */
const MEDAL_CLASS: Record<Exclude<MedalTier, 'none'>, string> = {
  crown: 'award--crown',
  gold: 'award--gold',
  silver: 'award--silver',
  bronze: 'award--bronze',
};

/** 奖牌图标：皇冠是王冠，其余三档是奖牌。 */
function medalIcon(tier: Exclude<MedalTier, 'none'>): string {
  return tier === 'crown'
    ? '<path d="M3.5 18.5h17"/><path d="m4.5 18-1.2-10 5.4 4L12 5.5l3.3 6.5 5.4-4-1.2 10"/>'
    : '<circle cx="12" cy="15" r="5.2"/><path d="m8.8 10.2-2.6-6.2"/><path d="m15.2 10.2 2.6-6.2"/>';
}

/** 奖牌图标节点。 */
export function medalIconNode(tier: Exclude<MedalTier, 'none'>): HTMLElement {
  const span = el('span', 'award-icon');
  span.innerHTML = `<svg class="ui-icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false">${medalIcon(
    tier,
  )}</svg>`;
  return span;
}

/** 当前累计等级（累计总分 / 100 + 1）。 */
export function currentLevel(): number {
  const scores = store.progress?.scores ?? [];
  return awardsFrom(scores, thresholds(store.config).confirm).level;
}

/** 拉一次长期进步数据，用于算等级与奖牌。失败时静默——这块不是关键路径。 */
export async function refreshAwards(): Promise<void> {
  try {
    store.progress = await api.progressOverview(200);
  } catch {
    store.progress = null;
  }
  renderAwards();
}

/**
 * 刷新页面上所有个人信息区（侧栏 + 设置面板）。
 *
 * 用类名找而不是 id：两处同时存在时 id 会撞，类名不会。
 */
export function renderAwards(): void {
  const blocks = document.querySelectorAll<HTMLElement>('.profile-block');
  if (blocks.length === 0) return;
  const scores = store.progress?.scores ?? [];
  const awards = awardsFrom(scores, thresholds(store.config).confirm);

  for (const block of blocks) {
    const level = block.querySelector<HTMLElement>('.profile-level');
    if (level) level.textContent = t('profile.level', { level: String(awards.level) });

    const medals = block.querySelector<HTMLElement>('.profile-medals');
    if (medals) {
      medals.replaceChildren();
      for (const tier of MEDAL_ORDER) {
        const count = awards.medals[tier];
        const chip = el(
          'span',
          `award ${MEDAL_CLASS[tier]}${count > 0 ? '' : ' is-empty'}`,
        );
        chip.title = t(`award.${tier}`, { count: String(count) });
        chip.setAttribute('aria-label', chip.title);
        chip.append(medalIconNode(tier));
        chip.append(el('span', 'award-count', count > 0 ? String(count) : '0'));
        medals.append(chip);
      }
    }

    const best = block.querySelector<HTMLElement>('.profile-best');
    if (best) {
      best.textContent = awards.best > 0 ? t('profile.best', { score: String(awards.best) }) : '';
    }
  }
}

/**
 * 个人信息区：阿叩的头像 + 等级 + 奖牌行 + 最高分。
 *
 * 这里出现的是**用户本人**——阿叩是主角，不是陪练。
 */
export function profileBlock(): HTMLElement {
  const block = el('button', 'profile-block');
  block.type = 'button';
  const avatar = el('div', 'profile-avatar');
  avatar.innerHTML = mascotImg('kou-avatar', 'avatar-user-img');
  const info = el('div', 'profile-info');
  const name = el('div', 'profile-name');
  name.append(el('span', 'profile-name-text', t('profile.name')));
  name.append(el('span', 'profile-level', t('profile.level', { level: String(currentLevel()) })));
  info.append(name);
  const medals = el('div', 'profile-medals');
  info.append(medals);
  const best = el('div', 'profile-best');
  info.append(best);
  block.append(avatar, info);
  return block;
}

/**
 * 换语言后重绘个人信息区。
 *
 * 名字与等级徽标是用 DOM 拼的，`applyI18n` 只管带 `data-i18n` 的静态节点，
 * 英文界面里如果留着「阿叩」就是漏网之鱼。
 */
export function refreshProfileBlocks(): void {
  for (const block of document.querySelectorAll<HTMLElement>('.profile-block')) {
    const fresh = profileBlock();
    block.replaceChildren(...Array.from(fresh.childNodes));
  }
  // 侧栏那块是「把 profileBlock 的子节点塞进 #side-profile」，本身没有 .profile-block，
  // 早先只刷 .profile-block，于是英文界面里侧栏永远留着「阿叩」。
  const side = document.querySelector<HTMLElement>('#side-profile');
  if (side) side.replaceChildren(...Array.from(profileBlock().childNodes));
  renderAwards();
}
