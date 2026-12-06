/**
 * Shared line-icon set.
 *
 * All icons use the same 24px grid, 1.8px stroke, round caps and round joins.
 * Callers only provide the semantic name; color and size come from CSS.
 */

export type IconName =
  | 'alert'
  | 'book'
  | 'chart'
  | 'chat'
  | 'chevron-down'
  | 'chevron-right'
  | 'close'
  | 'copy'
  | 'crown'
  | 'history'
  | 'link'
  | 'medal'
  | 'mic'
  | 'moon'
  | 'more'
  | 'panel'
  | 'panel-right'
  | 'plug'
  | 'plus'
  | 'search'
  | 'send'
  | 'settings'
  | 'sun'
  | 'target'
  | 'template'
  | 'user'
  | 'volume';

const PATHS: Record<IconName, string> = {
  alert:
    '<path d="M12 3.5 21 19H3l9-15.5Z"/><path d="M12 9v4.5"/><path d="M12 16.5h.01"/>',
  book:
    '<path d="M4.5 5.5A2.5 2.5 0 0 1 7 3h12.5v16H7a2.5 2.5 0 0 0-2.5 2.5v-16Z"/><path d="M4.5 19A2.5 2.5 0 0 1 7 16.5h12.5"/><path d="M9 8h6"/>',
  chart:
    '<path d="M4 19.5h16"/><path d="M5.5 16 10 11.5l3 2.5 5.5-7"/><path d="M15.5 7H18.5v3"/>',
  chat:
    '<path d="M5 5.5A3.5 3.5 0 0 1 8.5 2h7A3.5 3.5 0 0 1 19 5.5v6a3.5 3.5 0 0 1-3.5 3.5H12l-4.5 4v-4A3.5 3.5 0 0 1 5 11.5v-6Z"/><path d="M9 7.5h6"/><path d="M9 10.5h4"/>',
  'chevron-down': '<path d="m6.5 9 5.5 5.5L17.5 9"/>',
  'chevron-right': '<path d="m9 6.5 5.5 5.5L9 17.5"/>',
  close: '<path d="M6 6l12 12"/><path d="M18 6 6 18"/>',
  copy:
    '<rect x="8" y="8" width="11" height="11" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/>',
  crown:
    '<path d="M3.5 18.5h17"/><path d="m4.5 18-1.2-10 5.4 4L12 5.5l3.3 6.5 5.4-4-1.2 10"/>',
  medal:
    '<circle cx="12" cy="15" r="5.2"/><path d="m8.8 10.2-2.6-6.2"/><path d="m15.2 10.2 2.6-6.2"/>',
  history:
    '<path d="M4 12a8 8 0 1 0 2.6-5.9"/><path d="M4 4.5v4.2h4.2"/><path d="M12 8v4l2.8 1.8"/>',
  link:
    '<path d="M10.2 13.8a4 4 0 0 0 5.7 0l2.8-2.8a4 4 0 1 0-5.7-5.7l-1.2 1.2"/><path d="M13.8 10.2a4 4 0 0 0-5.7 0l-2.8 2.8a4 4 0 1 0 5.7 5.7l1.2-1.2"/>',
  mic:
    '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0"/><path d="M12 18v3"/><path d="M9 21h6"/>',
  moon: '<path d="M20 15.2A8.5 8.5 0 0 1 8.8 4a8.5 8.5 0 1 0 11.2 11.2Z"/>',
  more: '<circle cx="5" cy="12" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/>',
  panel:
    '<rect x="3.5" y="4" width="17" height="16" rx="2.5"/><path d="M9 4v16"/><path d="m15.5 9-3 3 3 3"/>',
  'panel-right':
    '<rect x="3.5" y="4" width="17" height="16" rx="2.5"/><path d="M9 4v16"/><path d="m12 9 3 3-3 3"/>',
  plug:
    '<path d="M9 3v5"/><path d="M15 3v5"/><path d="M6.5 8h11v3a5.5 5.5 0 0 1-11 0V8Z"/><path d="M12 16.5V21"/>',
  plus: '<path d="M12 5v14"/><path d="M5 12h14"/>',
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>',
  send: '<path d="M12 19V5"/><path d="m6.5 10.5 5.5-5.5 5.5 5.5"/>',
  settings:
    '<path d="M4 7h10"/><path d="M18 7h2"/><circle cx="16" cy="7" r="2"/><path d="M4 17h2"/><path d="M10 17h10"/><circle cx="8" cy="17" r="2"/>',
  sun:
    '<circle cx="12" cy="12" r="3.5"/><path d="M12 2.5v2"/><path d="M12 19.5v2"/><path d="m5.3 5.3 1.4 1.4"/><path d="m17.3 17.3 1.4 1.4"/><path d="M2.5 12h2"/><path d="M19.5 12h2"/><path d="m5.3 18.7 1.4-1.4"/><path d="m17.3 6.7 1.4-1.4"/>',
  target:
    '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="4.5"/><circle cx="12" cy="12" r="1"/>',
  template:
    '<rect x="3.5" y="4" width="17" height="16" rx="2.5"/><path d="M3.5 9h17"/><path d="M9 9v11"/>',
  user:
    '<circle cx="12" cy="8" r="3.5"/><path d="M5 20a7 7 0 0 1 14 0"/>',
  volume:
    '<path d="M4 10v4h3.5l4.5 4V6l-4.5 4H4Z"/><path d="M15.5 9a4 4 0 0 1 0 6"/><path d="M18 6.5a7.5 7.5 0 0 1 0 11"/>',
};

export function icon(name: IconName, className = ''): string {
  const classes = ['ui-icon', className].filter(Boolean).join(' ');
  return `<svg class="${classes}" viewBox="0 0 24 24" aria-hidden="true" focusable="false">${PATHS[name]}</svg>`;
}

export function setIcon(node: Element, name: IconName, className = ''): void {
  node.innerHTML = icon(name, className);
}
