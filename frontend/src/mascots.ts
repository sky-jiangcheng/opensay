/**
 * 「开口家族」in-app 插画接入层。
 *
 * 资产在 frontend/public/mascots/，由 brand/prompts/generate_family.py 生成，
 * 设计规范见 brand/prompts/family_style.txt。
 *
 * 家族成员与职责：
 *   阿叩 Kou    主角女孩 —— **就是用户本人**，出现在用户气泡右侧与侧栏个人信息区
 *   格瑞 Grey   英语老师 —— 纠错与课堂示范
 *   小卡 Ka     同桌同学 —— 校园闲聊、互相打气
 *   妈妈 Mum    生活里的唠叨与关心
 *   爸爸 Dad    运动、动手、周末计划
 *   噗噜 Pulu  小鹦鹉好友 —— 天真烂漫，负责逗你笑
 *   小译 Yi     中文提示助手 —— 陪练里用中文讲清楚这一轮
 */

export type MascotName =
  | 'kou-listen'
  | 'kou-cheer'
  | 'grey-mark'
  | 'ka-blank'
  | 'kou-avatar'
  | 'grey-avatar'
  | 'ka-avatar'
  | 'mum-avatar'
  | 'dad-avatar'
  | 'pulu-avatar'
  | 'yi-avatar';

export const MASCOT_SRC: Record<MascotName, string> = {
  'kou-listen': '/mascots/kou-listen.png',
  'kou-cheer': '/mascots/kou-cheer.png',
  'grey-mark': '/mascots/grey-mark.png',
  'ka-blank': '/mascots/ka-blank.png',
  'kou-avatar': '/mascots/kou-avatar.png',
  'grey-avatar': '/mascots/grey-avatar.png',
  'ka-avatar': '/mascots/ka-avatar.png',
  'mum-avatar': '/mascots/mum-avatar.png',
  'dad-avatar': '/mascots/dad-avatar.png',
  'pulu-avatar': '/mascots/pulu-avatar.png',
  'yi-avatar': '/mascots/yi-avatar.png',
};

export type Persona = 'encouraging' | 'strict';

/**
 * 达标给鼓励，没达标请格瑞来看一眼——反馈永远带着具体的人。
 * 不按人格区分纠错角色：格瑞本来就是"帮你挑出问题"的那个，
 * 严谨型只是把话说明白，角色不变。
 */
export function scoreMascot(passed: boolean): MascotName {
  return passed ? 'kou-cheer' : 'grey-mark';
}

/** 插画 <img>。装饰性图片一律 alt=""，避免读屏念出一串无意义的文件名。 */
export function mascotImg(name: MascotName, className = ''): string {
  const classes = ['mascot-img', className].filter(Boolean).join(' ');
  return `<img class="${classes}" src="${MASCOT_SRC[name]}" alt="" draggable="false" />`;
}

export type MascotEmptySize = 'sm' | 'lg';

/**
 * 统一的家族空状态：一张角色插画 + 一句话。
 * 所有"还没有…"的场景都走这里，避免每个地方各写一套。
 */
export function mascotEmpty(
  art: MascotName,
  text: string,
  size: MascotEmptySize = 'sm',
): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = `mascot-empty mascot-empty-${size}`;
  wrap.innerHTML = mascotImg(art, 'mascot-empty-art');
  const label = document.createElement('p');
  label.className = 'mascot-empty-text';
  label.textContent = text;
  wrap.append(label);
  return wrap;
}

export interface FamilyMember {
  art: MascotName;
  nameKey: string;
  roleKey: string;
}

/** 家族名册：设置面板里把成员摆出来，让人知道界面里都有谁。 */
export const FAMILY_MEMBERS: FamilyMember[] = [
  { art: 'kou-avatar', nameKey: 'family.who.kou', roleKey: 'family.role.kou' },
  { art: 'grey-avatar', nameKey: 'family.who.grey', roleKey: 'family.role.grey' },
  { art: 'ka-avatar', nameKey: 'family.who.ka', roleKey: 'family.role.ka' },
  { art: 'mum-avatar', nameKey: 'family.who.mum', roleKey: 'family.role.mum' },
  { art: 'dad-avatar', nameKey: 'family.who.dad', roleKey: 'family.role.dad' },
  { art: 'pulu-avatar', nameKey: 'family.who.pulu', roleKey: 'family.role.pulu' },
  { art: 'yi-avatar', nameKey: 'family.who.yi', roleKey: 'family.role.yi' },
];

/** 名册里的一个成员：插画 + 名字 + 职责。名字与职责交给 i18n 填充。 */
export function familyMemberHtml(member: FamilyMember): string {
  return `<div class="family-member">
    ${mascotImg(member.art, 'family-member-art')}
    <span class="family-member-name" data-i18n="${member.nameKey}"></span>
    <span class="family-member-role" data-i18n="${member.roleKey}"></span>
  </div>`;
}
