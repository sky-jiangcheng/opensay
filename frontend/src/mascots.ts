/**
 * 「开口家族」in-app 插画接入层。
 *
 * 资产在 frontend/public/mascots/，由 brand/prompts/generate_family.py 生成，
 * 设计规范见 brand/FAMILY.md。
 *
 * 家族成员与职责：
 *   阿叩 Kou    鼓励型教练 —— 欢迎、达标反馈、每条教练消息的头像
 *   格瑞 Grey   严谨纠错老师 —— 低分反馈、strict 人格下的头像
 *   小卡 Ka     空状态伙伴 —— 还没有记录的时候陪你等
 *   噗噜 Pulu   聆听状态 —— 正在听、正在识别、正在想
 */

export type MascotName =
  | 'kou-listen'
  | 'kou-cheer'
  | 'grey-mark'
  | 'ka-blank'
  | 'pulu-speak'
  | 'kou-avatar'
  | 'grey-avatar';

export const MASCOT_SRC: Record<MascotName, string> = {
  'kou-listen': '/mascots/kou-listen.png',
  'kou-cheer': '/mascots/kou-cheer.png',
  'grey-mark': '/mascots/grey-mark.png',
  'ka-blank': '/mascots/ka-blank.png',
  'pulu-speak': '/mascots/pulu-speak.png',
  'kou-avatar': '/mascots/kou-avatar.png',
  'grey-avatar': '/mascots/grey-avatar.png',
};

export type Persona = 'encouraging' | 'strict';
/** 教练头像随人格切换：鼓励型是阿叩，严谨型是格瑞。 */
export function coachMascot(persona: Persona | undefined): MascotName {
  return persona === 'strict' ? 'grey-avatar' : 'kou-avatar';
}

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

/** 家族名册：设置面板里把四位成员摆出来，让人知道界面里都有谁。 */
export const FAMILY_MEMBERS: FamilyMember[] = [
  { art: 'kou-listen', nameKey: 'family.who.kou', roleKey: 'family.role.kou' },
  { art: 'grey-mark', nameKey: 'family.who.grey', roleKey: 'family.role.grey' },
  { art: 'ka-blank', nameKey: 'family.who.ka', roleKey: 'family.role.ka' },
  { art: 'pulu-speak', nameKey: 'family.who.pulu', roleKey: 'family.role.pulu' },
];

/** 名册里的一个成员：插画 + 名字 + 职责。名字与职责交给 i18n 填充。 */
export function familyMemberHtml(member: FamilyMember): string {
  return `<div class="family-member">
    ${mascotImg(member.art, 'family-member-art')}
    <span class="family-member-name" data-i18n="${member.nameKey}"></span>
    <span class="family-member-role" data-i18n="${member.roleKey}"></span>
  </div>`;
}
