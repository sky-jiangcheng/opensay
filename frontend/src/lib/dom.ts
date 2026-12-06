/** DOM 构造与查找的小工具；只做节点搬运，不含业务规则。 */
import { setIcon, type IconName } from '../icons';

/** 创建元素；`text` 传 undefined 时不写 textContent。 */
export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

/** 按 id 取元素；缺失时抛错，避免后续静默失败。 */
export function byId<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`缺少元素 #${id}`);
  return node as T;
}

/** 图标 + 文字的按钮。 */
export function iconLabelButton(
  className: string,
  name: IconName,
  label: string,
): HTMLButtonElement {
  const button = el('button', className);
  button.type = 'button';
  setIcon(button, name);
  button.append(el('span', undefined, label));
  return button;
}

/** 把消息区滚到底部。 */
export function scrollBottom(): void {
  const box = document.getElementById('messages');
  if (box) box.scrollTop = box.scrollHeight;
}

/** 触发浏览器下载；文件名与内容由调用方给出。 */
export function downloadFile(filename: string, content: string, type: string): void {
  const blob = new Blob([content], { type });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  document.body.append(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}
