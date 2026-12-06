/**
 * 「开口家族」角色注册表（前端视图层）。
 *
 * 后端 `core/src/roles.rs` 是角色语义的唯一来源（关系、说话方式、场景话题）；
 * 这里负责把每个角色接到**它自己的插画**上，并把当前选择放在共享状态里。
 *
 * 主角阿叩（Kou）不是对话对象，而是用户本人：
 * 她出现在用户气泡的右侧、侧栏个人信息区，以及品牌标识上。
 */
import type { RoleId, RoleInfo } from '../types/config';
import type { MascotName } from '../mascots';
import { mascotImg } from '../mascots';
import { store } from '../state/store';
import { api } from '../bridge';
import { t } from '../i18n';
import { el } from '../lib/dom';

export interface RoleView {
  id: RoleId;
  /** 头像插画（对话气泡左侧、角色选择器）。 */
  avatar: MascotName;
  /** 姓名 i18n 键。 */
  nameKey: string;
  /** 关系 i18n 键。 */
  relationKey: string;
}

/**
 * 角色 → 插画。
 *
 * 顺序就是界面上从左到右的顺序，跟女孩生活圈里的关系由近到远一致。
 */
export const ROLES: RoleView[] = [
  {
    id: 'teacher',
    avatar: 'grey-avatar',
    nameKey: 'family.who.grey',
    relationKey: 'family.role.grey',
  },
  {
    id: 'classmate',
    avatar: 'ka-avatar',
    nameKey: 'family.who.ka',
    relationKey: 'family.role.ka',
  },
  {
    id: 'mum',
    avatar: 'mum-avatar',
    nameKey: 'family.who.mum',
    relationKey: 'family.role.mum',
  },
  {
    id: 'dad',
    avatar: 'dad-avatar',
    nameKey: 'family.who.dad',
    relationKey: 'family.role.dad',
  },
  {
    id: 'friend',
    avatar: 'pulu-avatar',
    nameKey: 'family.who.pulu',
    relationKey: 'family.role.pulu',
  },
];

/** 后端下发的角色信息（名字、关系、话题），按 id 索引。 */
let backendRoles = new Map<RoleId, RoleInfo>();

/** 用后端注册表覆盖本地兜底。 */
export function setRoleInfos(infos: RoleInfo[]): void {
  if (infos.length > 0) {
    backendRoles = new Map(infos.map((r) => [r.id, r]));
  }
}

export function roleInfo(id: RoleId): RoleInfo | undefined {
  return backendRoles.get(id);
}

/** 当前对话对象；没有就退回默认的老师。 */
export function currentRole(): RoleId {
  const role = store.config?.app?.role;
  return role && ROLES.some((r) => r.id === role) ? role : 'teacher';
}

export function roleView(id: RoleId): RoleView {
  return ROLES.find((r) => r.id === id) ?? ROLES[0];
}

/** 角色的场景话题：后端有就用后端的，没有则留空由界面兜底。 */
export function roleTopics(id: RoleId): string[] {
  return roleInfo(id)?.topics ?? [];
}

/**
 * 陪练角色的头像插画。
 *
 * 对话流左侧那一张脸——换角色就换脸，一眼能看出「现在是谁在跟我说话」。
 */
export function roleAvatar(id?: RoleId): MascotName {
  return roleView(id ?? currentRole()).avatar;
}

/**
 * 陪练角色的名字。
 *
 * 优先用界面语言的名字（英文界面显示 Grey 而不是「格瑞老师」），
 * 只有 i18n 里确实没有这个角色时才退回后端下发的名字。
 */
export function coachLabel(id?: RoleId): string {
  const rid = id ?? currentRole();
  const view = roleView(rid);
  const label = t(view.nameKey);
  if (label !== view.nameKey) return label;
  return roleInfo(rid)?.display_name ?? label;
}

/** 角色的一句话关系介绍（界面语言）。 */
export function roleRelation(id?: RoleId): string {
  const rid = id ?? currentRole();
  return t(roleView(rid).relationKey);
}

/**
 * 角色选择器：挑一个跟你说话的人。
 *
 * 换人不是换个头像而已——后端会换掉整套语气与场景话题，
 * 所以这里每一张脸都要带名字，让人知道自己在换什么。
 */
export function rolePicker(): HTMLElement {
  const current = currentRole();
  const picker = el('div', 'role-picker');
  picker.setAttribute('role', 'radiogroup');
  picker.setAttribute('aria-label', t('role.pickLabel'));
  for (const view of ROLES) {
    const active = view.id === current;
    const btn = el('button', `role-btn${active ? ' active' : ''}`);
    btn.type = 'button';
    btn.setAttribute('role', 'radio');
    btn.setAttribute('aria-checked', String(active));
    btn.title = t(view.nameKey);
    const art = el('span', 'role-btn-art');
    art.innerHTML = mascotImg(view.avatar);
    btn.append(art);
    btn.append(el('span', 'role-btn-name', t(view.nameKey)));
    btn.addEventListener('click', () => {
      if (view.id === currentRole()) return;
      void setCurrentRole(view.id);
    });
    picker.append(btn);
  }
  return picker;
}

/**
 * 换陪练对象。
 *
 * 落盘在配置里，同时由后端同步当前会话的角色记录——
 * 这样翻历史时能看出「这句是跟谁说的」。
 * 换完广播 `opensay:role-change`，界面自己重绘。
 */
export async function setCurrentRole(role: RoleId): Promise<void> {
  if (!ROLES.some((r) => r.id === role)) return;
  if (store.config) store.config.app.role = role;
  document.dispatchEvent(new CustomEvent('opensay:role-change', { detail: role }));
  try {
    const config = await api.setRole(role);
    store.config = config;
  } catch {
    // 后端写盘失败不阻断使用：界面已经切过去了，下次启动再落盘。
  }
}

/**
 * 换语言后重绘所有角色选择器。
 *
 * 角色名与关系说明是用 DOM 拼的，`applyI18n` 只管带 `data-i18n` 的静态节点，
 * 动态拼出来的这些得手动重来一遍，否则英文界面里会留一排中文。
 */
export function refreshRolePickers(): void {
  for (const host of document.querySelectorAll<HTMLElement>('.role-picker')) {
    const fresh = rolePicker();
    host.replaceChildren(...Array.from(fresh.childNodes));
  }
}

/** 换语言后重绘对话流里的角色名（陪练名与「你」）。 */
export function refreshCoachLabels(): void {
  for (const node of document.querySelectorAll<HTMLElement>('.msg-coach .msg-role')) {
    node.textContent = coachLabel();
  }
  for (const node of document.querySelectorAll<HTMLElement>('.msg-user .msg-role')) {
    node.textContent = t('role.user');
  }
}
