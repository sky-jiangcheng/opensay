/**
 * 静态外壳：DOM 骨架模板 + 顶栏/目标条的渲染。
 * 只负责呈现，不含业务规则。
 */
import { FAMILY_MEMBERS, familyMemberHtml, mascotImg } from '../mascots';
import { desktopReady, appVersion, APP_VERSION } from '../bridge';
import { el, byId } from '../lib/dom';
import { dimensionLabel, providerLabel, PROVIDERS, stateLabel } from '../lib/labels';
import { thresholds, store } from '../state/store';
import { t } from '../i18n';
import { icon, setIcon } from '../icons';
import type { Theme } from '../lib/types';

export const THEME_KEY = 'opensay.theme';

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
  const select = document.getElementById('f-theme') as HTMLSelectElement | null;
  if (select) select.value = store.theme;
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

/** 折叠 / 展开侧栏，并记住用户的选择。 */
export function setCollapsed(next: boolean): void {
  store.collapsed = next;
  document.querySelector('.shell')?.classList.toggle('collapsed', next);
  const btn = byId('btn-collapse');
  const mark = btn.querySelector('.brand-mark');
  if (mark) mark.innerHTML = mascotImg('kou-avatar', 'brand-mark-img');
  btn.title = next ? t('side.expand') : t('side.collapse');
  btn.setAttribute('aria-label', btn.title);
  btn.setAttribute('aria-expanded', String(!next));
  localStorage.setItem('opensay.sidebarCollapsed', next ? '1' : '0');
}


export function mountShell(): void {
  byId('app').innerHTML = `
    <div class="shell">
      <aside class="sidebar">
        <button class="brand-toggle" id="btn-collapse" data-i18n-title="side.collapse" data-i18n-aria-label="side.collapse" aria-expanded="true">
          <span class="brand-mark">${mascotImg('kou-avatar', 'brand-mark-img')}</span>
          <span class="brand-copy">
            <span class="brand-name">OpenSay</span>
            <span class="brand-ver">v${APP_VERSION}</span>
          </span>
        </button>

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
          <div class="avatar-me" aria-hidden="true">${icon('user')}</div>
          <div class="me-info">
            <div class="me-name" data-i18n="side.meName">练习者</div>
            <div class="me-sub" id="privacy-note" data-i18n="privacy.local">本地运行 · 数据不出本机</div>
          </div>
          <button class="side-btn settings-btn" id="nav-settings" data-i18n-title="nav.settings" data-i18n-aria-label="nav.settings">${icon('settings')}</button>
        </div>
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
    </div>

    <div class="modal-mask hidden" id="settings-mask">
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="settings-title">
        <div class="modal-head">
          <h2 id="settings-title" data-i18n="settings.title">设置</h2>
          <button class="icon-btn" id="btn-close-settings" data-i18n-aria-label="settings.close">${icon('close')}</button>
        </div>
        <div class="modal-body">
          <div class="form-error hidden" id="f-error" role="alert"></div>
          <div class="modal-divider" data-i18n="settings.appearance">外观</div>
          <label><span data-i18n="settings.theme">主题</span>
            <select id="f-theme">
              <option value="system" data-i18n="theme.system">跟随系统</option>
              <option value="light" data-i18n="theme.light">浅色</option>
              <option value="dark" data-i18n="theme.dark">深色</option>
            </select>
          </label>
          <div class="form-note" data-i18n="settings.themeNote">主题只影响本机桌面界面，不写入共享配置。</div>
          <label>界面语言 / Interface language
            <select id="f-ui-lang">
              <option value="zh">中文</option>
              <option value="en">English</option>
            </select>
          </label>
          <div class="modal-divider" data-i18n="settings.model">模型</div>
          <label><span data-i18n="settings.provider">供应商</span><select id="f-provider"></select></label>
          <div class="form-note" data-i18n="settings.providerNote">切换供应商会清空端点与 API Key，避免把上一家的密钥带到新供应商。</div>
          <label><span data-i18n="settings.scoreModel">打分模型 ID</span><input id="f-model" placeholder="deepseek-chat" /></label>
          <label><span data-i18n="settings.apiKey">API Key（同一供应商留空不修改）</span><input id="f-key" type="password" placeholder="sk-…" /></label>
          <label><span data-i18n="settings.baseUrl">base_url（custom / azure 必填）</span><input id="f-url" placeholder="http://127.0.0.1:11434/v1" /></label>
          <label><span data-i18n="settings.temperature">打分温度</span><input id="f-temp" type="number" step="0.1" min="0" max="2" placeholder="0.3" /></label>
          <div class="modal-divider" data-i18n="settings.chatModelSection">对话模型（可选，留空则沿用打分模型）</div>
          <label><span data-i18n="settings.chatModel">对话模型 ID</span><input id="f-chat-model" placeholder="gpt-4o-mini" /></label>
          <label><span data-i18n="settings.chatTemp">对话温度</span><input id="f-chat-temp" type="number" step="0.1" min="0" max="2" placeholder="0.7" /></label>
          <div class="modal-divider" data-i18n="settings.practiceVoice">练习与语音</div>
          <label><span data-i18n="settings.persona">老师风格</span>
            <select id="f-persona">
              <option value="encouraging" data-i18n="persona.encouraging">鼓励型</option>
              <option value="strict" data-i18n="persona.strict">严谨型</option>
            </select>
          </label>
          <label><span data-i18n="settings.confirmLine">达标线（0-100）</span><input id="f-confirm" type="number" min="0" max="100" step="1" /></label>
          <label><span data-i18n="settings.autoLine">自动放行线（0-100）</span><input id="f-auto" type="number" min="0" max="100" step="1" /></label>
          <label><span data-i18n="settings.maxAttempts">每轮最多提交次数</span><input id="f-max" type="number" min="1" max="10" step="1" /></label>
          <label class="check-row"><input id="f-tts-enabled" type="checkbox" /> <span data-i18n="settings.ttsEnabled">启用语音朗读（关闭后隐藏朗读入口）</span></label>
          <label><span data-i18n="settings.ttsEngine">朗读引擎</span>
            <select id="f-tts-engine">
              <option value="browser" data-i18n="settings.ttsBrowser">浏览器 / 系统语音</option>
              <option value="openai">OpenAI TTS</option>
              <option value="azure">Azure TTS</option>
            </select>
          </label>
          <label class="check-row"><input id="f-asr-enabled" type="checkbox" /> <span data-i18n="settings.asrEnabled">启用语音输入</span></label>
          <label><span data-i18n="settings.asrEngine">识别引擎</span>
            <select id="f-asr-engine">
              <option value="browser" data-i18n="settings.asrBrowser">浏览器识别</option>
              <option value="http" data-i18n="settings.asrHttp">HTTP 端点</option>
              <option value="custom" data-i18n="settings.asrCustom">自定义</option>
            </select>
          </label>
          <label><span data-i18n="settings.asrLanguage">识别语言</span>
            <select id="f-asr-lang">
              <option value="" data-i18n="settings.asrFollow">跟随应用</option>
              <option value="en-US">en-US</option>
              <option value="en-GB">en-GB</option>
              <option value="en">en</option>
            </select>
          </label>
          <div class="form-note" data-i18n="settings.voiceNote">阈值与语音会写入共享配置，CLI 立即生效；语音服务地址仍在配置文件中维护。</div>
          <div class="modal-divider" data-i18n="settings.lanTitle">局域网同步（只读，默认关闭）</div>
          <div class="lan-box" id="lan-box">
            <div class="lan-head">
              <span id="lan-status" data-i18n="lan.off">未开启</span>
              <span class="lan-state" id="lan-state">OFF</span>
            </div>
            <div class="lan-detail hidden" id="lan-detail">
              <div class="lan-row"><span class="lan-label" data-i18n="lan.address">地址</span><code id="lan-url"></code></div>
              <div class="lan-row"><span class="lan-label" data-i18n="lan.code">配对码</span><code id="lan-code"></code></div>
            </div>
            <div class="lan-actions">
              <button class="ghost-btn" id="btn-lan-start" type="button" data-i18n="lan.start">开启</button>
              <button class="ghost-btn" id="btn-lan-stop" type="button" data-i18n="lan.stop">关闭</button>
              <button class="ghost-btn" id="btn-lan-copy" type="button" data-i18n="lan.copy">复制地址</button>
            </div>
            <div class="form-note" id="lan-note" data-i18n="lan.note">iOS 端需同时填写地址与配对码；只返回剔除密钥后的配置。</div>
          </div>
          <div class="form-note" data-i18n="settings.keyNote">API Key 加密保存到本地配置，不明文落盘；配置与 CLI 共用同一份文件。</div>
          <div class="modal-divider" data-i18n="family.settings.title">开口家族</div>
          <div class="family-strip">${FAMILY_MEMBERS.map(familyMemberHtml).join('')}</div>
          <div class="form-note" data-i18n="family.settings.note">界面里的每个角色都有分工，认脸比记图标快。</div>
        </div>
        <div class="modal-foot">
          <button class="ghost-btn" id="btn-cancel-settings" data-i18n="settings.cancel">取消</button>
          <button class="primary-btn" id="btn-save-settings" data-i18n="settings.save">保存</button>
        </div>
      </div>
    </div>
    <div class="modal-mask hidden" id="mistakes-mask">
      <div class="modal modal-wide" role="dialog" aria-modal="true" aria-labelledby="mistakes-title">
        <div class="modal-head">
          <h2 id="mistakes-title" data-i18n="mistakes.title">错题本</h2>
          <button class="icon-btn" id="btn-close-mistakes" data-i18n-aria-label="mistakes.close">${icon('close')}</button>
        </div>
        <div class="modal-body mistakes-body" id="mistakes-list"></div>
        <div class="modal-foot">
          <span class="form-note" id="mistakes-note"></span>
          <button class="ghost-btn" id="btn-refresh-mistakes" data-i18n="mistakes.refresh">刷新</button>
        </div>
      </div>
    </div>
    <div class="modal-mask hidden" id="progress-mask">
      <div class="modal modal-wide" role="dialog" aria-modal="true" aria-labelledby="progress-title">
        <div class="modal-head">
          <h2 id="progress-title" data-i18n="progress.title">长期进步</h2>
          <button class="icon-btn" id="btn-close-progress" data-i18n-aria-label="progress.close">${icon('close')}</button>
        </div>
        <div class="modal-body progress-body" id="progress-body"></div>
        <div class="modal-foot">
          <span class="form-note" id="progress-note"></span>
          <button class="ghost-btn" id="btn-backup" type="button" data-i18n="progress.backup">备份全部会话</button>
          <button class="ghost-btn" id="btn-refresh-progress" data-i18n="progress.refresh">刷新</button>
        </div>
      </div>
    </div>
    <div class="sr-only" id="live" aria-live="polite" aria-atomic="true"></div>
  `;

  renderProviderOptions();
  void renderVersion();
}

/**
 * 侧边栏版本号：真机跟随安装包版本。
 * 先用兜底常量渲染，再异步换成运行时版本，避免闪一下旧号。
 */
async function renderVersion(): Promise<void> {
  const node = document.querySelector('.brand-ver');
  if (!node) return;
  const v = await appVersion();
  node.textContent = `v${v}`;
}

export function renderProviderOptions(): void {
  const select = byId<HTMLSelectElement>('f-provider');
  const value = select.value;
  select.replaceChildren();
  for (const p of PROVIDERS) {
    const opt = el('option', undefined, providerLabel(p.id));
    opt.value = p.id;
    select.append(opt);
  }
  if (value) select.value = value;
}

export function renderHeader(): void {
  byId('topic-title').textContent = store.session?.topic ?? t('top.defaultTitle');
  const sub = byId('topic-sub');
  sub.replaceChildren();

  const parts: string[] = [];
  if (store.session) {
    parts.push(t('header.round', { round: store.snapshot?.round ?? 1 }));
    const prompt = store.snapshot?.prompt.trim() || store.session.topic.trim();
    if (prompt && prompt !== store.session.topic) {
      parts.push(t('header.prompt', { prompt }));
    }
    parts.push(t('header.passLine', { score: thresholds(store.config).confirm }));
    if (store.mode === 'free') parts.push(t('mode.free'));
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

  if (!store.session) {
    bar.append(el('span', undefined, t('goal.selectTopic')));
    bar.append(el('span', 'sep goal-dim-sep', '·'));
    bar.append(el('span', 'goal-dims', t('goal.dims', { dims: dimsText })));
    return;
  }

  if (store.mode === 'free') {
    bar.append(el('span', undefined, t('mode.free')));
    bar.append(el('span', 'sep', '·'));
    bar.append(el('span', undefined, t('goal.freeNote')));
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
