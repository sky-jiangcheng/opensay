/**
 * 静态外壳：DOM 骨架模板 + 顶栏/目标条的渲染。
 * 只负责呈现，不含业务规则。
 */
import { desktopReady } from '../bridge';
import { el, byId } from '../lib/dom';
import { dimensionLabel, providerLabel, stateLabel } from '../lib/labels';
import { clampSideWidth, parseSideWidth, SIDE_WIDTH_DEFAULT, SIDE_WIDTH_MAX, SIDE_WIDTH_MIN } from '../lib/sidebar';
import { thresholds, store } from '../state/store';
import { t } from '../i18n';
import { icon, setIcon } from '../icons';
import type { Mode, Theme } from '../lib/types';
import { profileBlock, renderAwards } from './family';
import { coachLabel } from './roles';

export const THEME_KEY = 'opensay.theme';

/** 侧栏宽度的存储键。 */
export const SIDE_WIDTH_KEY = 'opensay.sidebarWidth';

const systemThemeQuery = window.matchMedia('(prefers-color-scheme: dark)');

export function loadTheme(): Theme {
  const raw = localStorage.getItem(THEME_KEY);
  return raw === 'light' || raw === 'dark' || raw === 'system' ? raw : 'system';
}

export function resolveTheme(): 'light' | 'dark' {
  if (store.theme === 'light' || store.theme === 'dark') return store.theme;
  return systemThemeQuery.matches ? 'dark' : 'light';
}

/** 主题只作用于本机界面，立即生效并持久化。 */
export function applyTheme(): void {
  const resolved = resolveTheme();
  const root = document.documentElement;
  root.dataset.theme = resolved;
  root.style.colorScheme = resolved;

  const btn = document.getElementById('btn-theme');
  if (btn) {
    setIcon(btn, resolved === 'dark' ? 'moon' : 'sun');
    const suffix =
      store.theme === 'system'
        ? t('theme.current', { mode: resolved === 'dark' ? t('theme.dark') : t('theme.light') })
        : '';
    btn.title = t('theme.label', { label: t(`theme.${store.theme}`) }) + suffix;
    btn.setAttribute('aria-label', t('theme.clickToSwitch', { title: btn.title }));
  }
  // 设置页的主题是分段控件，不是下拉：同步高亮当前项。
  for (const item of document.querySelectorAll<HTMLElement>('#f-theme .segmented-item')) {
    const on = item.dataset.value === store.theme;
    item.classList.toggle('active', on);
    item.setAttribute('aria-checked', String(on));
  }
}

export function setTheme(next: Theme): void {
  store.theme = next;
  localStorage.setItem(THEME_KEY, next);
  applyTheme();
}

export function cycleTheme(): void {
  const order: Theme[] = ['system', 'light', 'dark'];
  const index = order.indexOf(store.theme);
  setTheme(order[(index + 1) % order.length]);
}

/** 展开或收起输入区的「更多工具」分组。 */
export function setToolsOpen(open: boolean): void {
  byId('composer-extra').classList.toggle('open', open);
  const btn = byId('btn-tools');
  btn.classList.toggle('on', open);
  btn.setAttribute('aria-expanded', String(open));
}

/**
 * 折叠 / 展开侧栏，并记住用户的选择。
 *
 * 折叠就是**整个藏起来**，不留图标窄条：窄条里那几个图标既点不准，
 * 又和标题栏的按钮重复。收起后想回来，点标题栏交通灯右边那颗按钮即可。
 */
export function setCollapsed(next: boolean): void {
  store.collapsed = next;
  document.querySelector('.shell')?.classList.toggle('collapsed', next);
  const btn = byId('btn-collapse');
  setIcon(btn, next ? 'panel-right' : 'panel');
  btn.title = next ? t('side.expand') : t('side.collapse');
  btn.setAttribute('aria-label', btn.title);
  btn.setAttribute('aria-expanded', String(!next));
  localStorage.setItem('opensay.sidebarCollapsed', next ? '1' : '0');
}

/**
 * 用户拖出来的侧栏宽度偏好。
 *
 * 它只是「偏好」，实际宽度还要再过一道**视口上限**（`--side-cap`）：
 * 窄屏时上限由 CSS 断点压低，所以用户拖过的宽度不会把主区挤没。
 */
let sideWidthPref = SIDE_WIDTH_DEFAULT;

/** 读取保存过的侧栏宽度；没有或越界就回落到默认值。 */
export function loadSideWidth(): number {
  sideWidthPref = parseSideWidth(localStorage.getItem(SIDE_WIDTH_KEY));
  applySideWidth();
  return sideWidthPref;
}

/** 把宽度夹到可用范围内：拖得太狠不能把界面拖崩。 */
export { clampSideWidth } from '../lib/sidebar';

/** 当前窗口宽度下侧栏的上限（由 CSS 断点决定）。 */
function sideCap(): number {
  const sidebar = document.querySelector('.sidebar') as HTMLElement | null;
  if (!sidebar) return SIDE_WIDTH_MAX;
  const raw = Number.parseFloat(getComputedStyle(sidebar).getPropertyValue('--side-cap'));
  return Number.isFinite(raw) && raw > 0 ? raw : SIDE_WIDTH_MAX;
}

/** 把偏好落到实际宽度：偏好与视口上限取小。 */
function applySideWidth(): void {
  const shell = document.querySelector('.shell') as HTMLElement | null;
  if (!shell) return;
  const effective = Math.round(Math.min(sideWidthPref, sideCap()));
  shell.style.setProperty('--side-w', `${effective}px`);
}

/** 应用侧栏宽度：写到 CSS 变量上，主区自己让位。 */
export function setSideWidth(width: number, persist = true): void {
  sideWidthPref = clampSideWidth(width);
  if (persist) localStorage.setItem(SIDE_WIDTH_KEY, String(sideWidthPref));
  applySideWidth();
}

/**
 * 拖动侧栏边缘改宽度。
 *
 * 限位有两道：用户偏好夹在 [220, 440]，实际宽度再受视口上限约束——
 * 窗口窄的时候侧栏不会把主区挤没，界面不会崩。
 * 键盘方向键也能调，不给鼠标用的人留死角。
 */
export function bindSideResize(): void {
  const handle = byId('side-resize');
  const sidebar = document.querySelector('.sidebar') as HTMLElement | null;
  if (!handle || !sidebar) return;

  let startX = 0;
  let startWidth = 264;
  let dragging = false;

  const currentWidth = (): number => sidebar.getBoundingClientRect().width;

  handle.addEventListener('pointerdown', (event) => {
    dragging = true;
    startX = event.clientX;
    startWidth = currentWidth();
    handle.classList.add('dragging');
    handle.setPointerCapture(event.pointerId);
    document.body.classList.add('resizing');
    event.preventDefault();
  });

  handle.addEventListener('pointermove', (event) => {
    if (!dragging) return;
    const limit = sideCap();
    const lower = Math.min(SIDE_WIDTH_MIN, limit);
    const next = Math.min(limit, Math.max(lower, startWidth + (event.clientX - startX)));
    const shell = document.querySelector('.shell') as HTMLElement | null;
    shell?.style.setProperty('--side-w', `${Math.round(next)}px`);
  });

  const stop = (event: PointerEvent): void => {
    if (!dragging) return;
    dragging = false;
    handle.classList.remove('dragging');
    document.body.classList.remove('resizing');
    if (handle.hasPointerCapture(event.pointerId)) {
      handle.releasePointerCapture(event.pointerId);
    }
    setSideWidth(currentWidth());
  };
  handle.addEventListener('pointerup', stop);
  handle.addEventListener('pointercancel', stop);

  handle.addEventListener('keydown', (event) => {
    const step = event.shiftKey ? 32 : 8;
    if (event.key === 'ArrowLeft') {
      setSideWidth(currentWidth() - step);
      event.preventDefault();
    } else if (event.key === 'ArrowRight') {
      setSideWidth(currentWidth() + step);
      event.preventDefault();
    }
  });

  // 窗口变了，视口上限也变了：重新算一次实际宽度。
  window.addEventListener('resize', () => applySideWidth());
}

export function mountShell(): void {
  byId('app').innerHTML = `
    <div class="shell">
      <header class="titlebar" data-tauri-drag-region="deep">
        <button class="tb-btn" id="btn-collapse" type="button" data-i18n-title="side.collapse" data-i18n-aria-label="side.collapse" aria-expanded="true">
          ${icon('panel')}
        </button>
        <span class="tb-title" data-i18n="app.title">开口 OpenSay</span>
      </header>

      <div class="shell-body">
      <aside class="sidebar">
        <button class="new-chat" id="btn-new" data-i18n-title="nav.newTitle" data-i18n-aria-label="nav.new">
          ${icon('plus')}
          <span class="new-label" data-i18n="nav.newLabel">新对话</span>
          <span class="kbd">⌘T</span>
        </button>

        <nav class="side-nav">
          <button class="nav-item active" id="nav-chat" data-i18n-title="nav.chat" data-i18n-aria-label="nav.chat">${icon('chat')}<span class="nav-label" data-i18n="nav.chat">对话记录</span></button>
          <button class="nav-item" id="nav-timeline" data-i18n-title="nav.timeline" data-i18n-aria-label="nav.timeline">${icon('history')}<span class="nav-label" data-i18n="nav.timeline">练习轨迹</span></button>
          <button class="nav-item" id="nav-mistakes" data-i18n-title="nav.mistakes" data-i18n-aria-label="nav.mistakes">${icon('book')}<span class="nav-label" data-i18n="nav.mistakes">错题本</span></button>
          <button class="nav-item" id="nav-progress" data-i18n-title="nav.progress" data-i18n-aria-label="nav.progress">${icon('chart')}<span class="nav-label" data-i18n="nav.progress">长期进步</span></button>
        </nav>

        <div id="assessment" class="assessment hidden"></div>

        <div class="side-section-title" data-i18n="side.history">会话</div>
        <div class="side-tools">
          <div class="search-field">
            ${icon('search', 'search-icon')}
            <input id="session-search" type="search" data-i18n-placeholder="session.search" data-i18n-aria-label="session.searchLabel" autocomplete="off" />
          </div>
          <select id="session-sort" data-i18n-aria-label="session.sortLabel">
            <option value="recent" data-i18n="session.sortRecent">最近</option>
            <option value="oldest" data-i18n="session.sortOldest">最早</option>
            <option value="topic" data-i18n="session.sortTopic">名称</option>
          </select>
        </div>

        <div class="session-filters" role="group" data-i18n-aria-label="session.filterLabel">
          <button class="filter-chip active" type="button" data-filter="all" aria-pressed="true" data-i18n="session.filterAll">全部</button>
          <button class="filter-chip" type="button" data-filter="pinned" aria-pressed="false" data-i18n="session.filterPinned">置顶</button>
          <button class="filter-chip" type="button" data-filter="low_score" aria-pressed="false" data-i18n="session.filterLow">有低分</button>
          <button class="filter-chip" type="button" data-filter="recent" aria-pressed="false" data-i18n="session.filterRecent">最近7天</button>
        </div>

        <div class="side-scroll" id="session-list"></div>

        <div class="side-foot">
          <div class="side-foot-body">
            <div id="side-profile"></div>
            <div class="me-sub" id="privacy-note" data-i18n="privacy.local">本地运行 · 数据不出本机</div>
          </div>
          <button class="side-btn settings-btn" id="nav-settings" data-i18n-title="nav.settings" data-i18n-aria-label="nav.settings">${icon('settings')}</button>
        </div>

        <div class="side-resize" id="side-resize" role="separator" aria-orientation="vertical" tabindex="0" data-i18n-aria-label="side.resize" data-i18n-title="side.resize"></div>
      </aside>

      <main class="main">
        <header class="topbar">
          <div class="top-title">
            <h1 id="topic-title" data-i18n="top.defaultTitle">新的练习</h1>
            <div class="top-sub" id="topic-sub" data-i18n="top.defaultSub">设定一个话题，开始开口练习</div>
          </div>
          <div class="viewtabs" role="tablist" data-i18n-aria-label="view.switcher">
            <button class="viewtab active" id="tab-chat" role="tab" aria-selected="true">${icon('chat')}<span data-i18n="view.chat">对话</span></button>
            <button class="viewtab" id="tab-timeline" role="tab" aria-selected="false">${icon('history')}<span data-i18n="view.trail">轨迹</span></button>
          </div>
          <button class="theme-btn" id="btn-dict" type="button" data-i18n-title="dict.open" data-i18n-aria-label="dict.open">${icon('book')}</button>
          <button class="theme-btn" id="btn-theme" type="button" data-i18n-title="theme.initial" data-i18n-aria-label="theme.toggleLabel">${icon('moon')}</button>
          <span class="pill" id="state-pill" aria-live="polite" data-i18n="state.ready">就绪</span>
        </header>

        <div class="startup-banner hidden" id="startup-banner" role="alert"></div>
        <div class="messages" id="messages"></div>
        <div class="timeline hidden" id="timeline"></div>

        <div class="composer-wrap">
          <div class="goal-bar" id="goal-bar"></div>
          <div class="composer">
            <textarea id="input" rows="1" data-i18n-placeholder="input.topicPlaceholder"></textarea>
            <div class="composer-tools">
              <button class="tool-btn tools-toggle" id="btn-tools" data-i18n-title="tools.label" data-i18n-aria-label="tools.label" aria-expanded="false">${icon('more')}</button>
              <div class="composer-extra" id="composer-extra">
                <button class="tool-btn" id="btn-templates">${icon('template')}<span data-i18n="tools.templates">模板</span></button>
                <button class="tool-btn hidden" id="btn-mic" data-i18n-title="tools.micTitle" data-i18n-aria-label="tools.micTitle" aria-pressed="false">${icon('mic')}<span data-i18n="tools.mic">语音</span></button>
                <button class="tool-btn" id="btn-speak" data-i18n-title="tools.speakTitle" data-i18n-aria-label="tools.speakTitle" aria-pressed="false">${icon('volume')}<span data-i18n="tools.speak">朗读</span></button>
                <span class="model-chip" id="model-chip" data-i18n="model.loading">模型加载中…</span>
              </div>
              <div class="mode-switch">
                <button id="mode-coach" class="active" data-i18n="mode.coach">陪练</button>
                <button id="mode-free" data-i18n="mode.free">自由对话</button>
              </div>
              <button class="send" id="btn-send" data-i18n-title="send.title" data-i18n-aria-label="send.label">${icon('send')}</button>
            </div>
          </div>
        </div>
      </main>

      <aside class="dict-panel hidden" id="dict-panel" aria-label="dictionary"></aside>
      </div>
    </div>

    <div class="modal-mask hidden" id="settings-mask"></div>
    <div class="modal-mask hidden" id="mistakes-mask">
      <div class="panel panel--wide" role="dialog" aria-modal="true" aria-labelledby="mistakes-title">
        <div class="panel-head">
          <div class="panel-head-text">
            <h2 class="panel-title" id="mistakes-title" data-i18n="mistakes.title">错题本</h2>
          </div>
          <button class="icon-btn" id="btn-close-mistakes" data-i18n-aria-label="mistakes.close">${icon('close')}</button>
        </div>
        <div class="panel-body mistakes-body" id="mistakes-list"></div>
        <div class="panel-foot">
          <span class="note" id="mistakes-note"></span>
          <div class="panel-foot-actions">
            <button class="btn btn--ghost" id="btn-refresh-mistakes" data-i18n="mistakes.refresh">刷新</button>
          </div>
        </div>
      </div>
    </div>
    <div class="modal-mask hidden" id="progress-mask">
      <div class="panel panel--wide" role="dialog" aria-modal="true" aria-labelledby="progress-title">
        <div class="panel-head">
          <div class="panel-head-text">
            <h2 class="panel-title" id="progress-title" data-i18n="progress.title">长期进步</h2>
          </div>
          <button class="icon-btn" id="btn-close-progress" data-i18n-aria-label="progress.close">${icon('close')}</button>
        </div>
        <div class="panel-body progress-body" id="progress-body"></div>
        <div class="panel-foot">
          <span class="note" id="progress-note"></span>
          <div class="panel-foot-actions">
            <button class="btn btn--ghost" id="btn-backup" type="button" data-i18n="progress.backup">备份全部会话</button>
            <button class="btn btn--ghost" id="btn-refresh-progress" data-i18n="mistakes.refresh">刷新</button>
          </div>
        </div>
      </div>
    </div>

    <div class="modal-mask hidden" id="review-mask">
      <div class="panel panel--wide" role="dialog" aria-modal="true" aria-labelledby="review-title">
        <div class="panel-head">
          <div class="panel-head-text">
            <h2 class="panel-title" id="review-title" data-i18n="review.title">对话复盘</h2>
            <div class="panel-sub" id="review-sub"></div>
          </div>
          <button class="icon-btn" id="btn-close-review" data-i18n-aria-label="review.close">${icon('close')}</button>
        </div>
        <div class="panel-body review-body" id="review-body"></div>
        <div class="panel-foot">
          <span class="note" id="review-note"></span>
          <div class="panel-foot-actions">
            <button class="btn btn--ghost" id="btn-refresh-review" data-i18n="review.refresh">重新复盘</button>
          </div>
        </div>
      </div>
    </div>
    <div class="sr-only" id="live" aria-live="polite" aria-atomic="true"></div>
  `;

  mountProfile();
}

/**
 * 切换输入区模式并同步界面状态。
 *
 * 陪练与自由对话是**两段独立的对话**：模式一旦不同，当前会话就不再适用，
 * 调用方要负责换成另一段会话（见 app.ts 的 switchMode）。
 */
export function applyMode(next: Mode): void {
  store.mode = next;
  byId('mode-coach').classList.toggle('active', next === 'coach');
  byId('mode-free').classList.toggle('active', next === 'free');
  byId('mode-coach').setAttribute('aria-pressed', String(next === 'coach'));
  byId('mode-free').setAttribute('aria-pressed', String(next === 'free'));
  renderGoal();
  renderHeader();
}

/**
 * 侧栏个人信息区：阿叩本人 + 等级 + 奖牌。
 *
 * 这块得是主角的脸——用户在整个产品里就是「阿叩」这个角色，
 * 侧栏、用户气泡、品牌标识是同一张脸。
 */
function mountProfile(): void {
  const host = byId('side-profile');
  if (!host) return;
  host.replaceChildren(profileBlock());
  renderAwards();
}

export function renderHeader(): void {
  byId('topic-title').textContent = store.session?.topic ?? t('top.defaultTitle');
  const sub = byId('topic-sub');
  sub.replaceChildren();

  const parts: string[] = [];
  // 现在是谁在跟你说话——换角色后这一行会跟着变。
  parts.push(t('header.partner', { name: coachLabel() }));
  if (store.session) {
    if (store.mode === 'free') {
      // 自由对话不打分：轮次、题目、达标线对它没有意义。
      parts.push(t('mode.free'));
    } else {
      parts.push(t('header.round', { round: store.snapshot?.round ?? 1 }));
      const prompt = store.snapshot?.prompt.trim() || store.session.topic.trim();
      if (prompt && prompt !== store.session.topic) {
        parts.push(t('header.prompt', { prompt }));
      }
      parts.push(t('header.passLine', { score: thresholds(store.config).confirm }));
    }
  }
  parts.forEach((text, i) => {
    if (i > 0) sub.append(el('span', 'sep', '·'));
    sub.append(el('span', undefined, text));
  });
  if (parts.length === 0) sub.append(el('span', undefined, t('top.defaultSub')));

  const pill = byId('state-pill');
  pill.textContent = store.busy
    ? t('state.processing')
    : (!store.session
      ? t('state.ready')
      : stateLabel(store.snapshot?.state ?? 'idle') ||
        store.snapshot?.state ||
        t('state.ready'));
  pill.classList.toggle('busy', store.busy);
  pill.classList.toggle('good', !store.busy && store.snapshot?.state === 'turn_complete');

  const input = byId<HTMLTextAreaElement>('input');
  input.placeholder = store.session
    ? t('placeholder.answer')
    : store.mode === 'free'
      ? t('placeholder.freeChat')
      : t('placeholder.topic');
  input.disabled = store.busy;
  updateSendState();
}

export function updateSendState(): void {
  const input = byId<HTMLTextAreaElement>('input');
  byId<HTMLButtonElement>('btn-send').disabled =
    store.busy || input.value.trim().length === 0;
}

export function renderGoal(): void {
  const bar = byId('goal-bar');
  bar.replaceChildren();
  const dims = store.config?.correction?.rubric.dimensions ?? [];
  const dimsText =
    dims.map((d) => dimensionLabel(d.name)).join(' / ') || t('goal.dimsFallback');

  // 自由对话不打分：目标栏说清楚这一点，不拿达标线去要求用户。
  if (store.mode === 'free') {
    bar.append(el('span', undefined, t('mode.free')));
    bar.append(el('span', 'sep', '·'));
    bar.append(el('span', undefined, t('goal.freeNote')));
    return;
  }

  if (!store.session) {
    bar.append(el('span', undefined, t('goal.selectTopic')));
    bar.append(el('span', 'sep goal-dim-sep', '·'));
    bar.append(el('span', 'goal-dims', t('goal.dims', { dims: dimsText })));
    return;
  }

  const limits = thresholds(store.config);
  bar.append(el('span', undefined, t('goal.target')));
  bar.append(el('b', undefined, t('goal.answer')));
  bar.append(el('span', 'sep', '·'));
  bar.append(el('b', undefined, t('goal.pass', { score: limits.confirm })));
  bar.append(el('span', 'sep goal-dim-sep', '·'));
  bar.append(el('span', 'goal-dims', t('goal.dims', { dims: dimsText })));
  if (store.snapshot && store.snapshot.attempts > 0) {
    bar.append(el('span', 'sep', '·'));
    bar.append(
      el(
        'span',
        undefined,
        t('goal.attempted', { n: store.snapshot.attempts, max: limits.max }),
      ),
    );
  }
}

export function renderModel(): void {
  const chip = byId('model-chip');
  const config = store.config;
  if (!config) {
    chip.textContent = desktopReady ? t('model.configMissing') : t('model.preview');
    return;
  }
  const provider = config.model.provider ?? 'custom';
  chip.textContent = `${providerLabel(provider)} · ${config.model.model_id}`;
  chip.title = chip.textContent;
  const ttsOff = config.tts.enabled === false;
  byId('btn-speak').classList.toggle('hidden', ttsOff);
  if (ttsOff && store.autoSpeak) {
    store.autoSpeak = false;
    byId('btn-speak').classList.remove('on');
    byId('btn-speak').setAttribute('aria-pressed', 'false');
    localStorage.setItem('opensay.autoSpeak', '0');
  }
  renderPrivacy();
}

export function renderPrivacy(): void {
  const note = byId('privacy-note');
  const config = store.config;
  if (!config) {
    note.textContent = t('privacy.local');
    return;
  }
  const provider = config.model.provider ?? 'custom';
  const base = config.model.base_url ?? '';
  const local =
    provider === 'ollama' ||
    /(^|\/\/)(127\.0\.0\.1|localhost|\[::1\])(:|\/|$)/.test(base);
  note.textContent = local ? t('privacy.local') : t('privacy.cloud');
  note.title = local ? '' : t('privacy.endpoint', { provider: providerLabel(provider) });
}
