/**
 * OpenSay 桌面聊天界面。
 *
 * 布局采用「导航轨 + 对话画布 + 底部输入区」，
 * 顶部可切「对话 / 轨迹」两个视图。
 * 业务规则不在这里：打分/判定/落库全在 Rust core，UI 只负责呈现与调用命令。
 */
import { createBrowserAsr } from './asr/browser';
import { blobToBase64, startRecording, type Recorder } from './asr/recorder';
import { ApiError, api, desktopReady, onToken, onTts } from './bridge';
import { applyI18n, getLang, loadLang, setLang, t, type Lang } from './i18n';
import { brandMark } from './brand';
import { icon, setIcon } from './icons';
import { verdictOf } from './state/scoring';
import { createBrowserTts } from './tts/browser';
import type { AsrEngine, Config, Persona, ProviderId, TtsEngine } from './types/config';
import type {
  ChatMessage,
  LanStatus,
  MachineSnapshot,
  MessageRecord,
  MistakeItem,
  ProgressScore,
  ScoreRecord,
  ScoreReport,
  Session,
  SessionExport,
  SessionFilter,
  SessionHistory,
  SessionSort,
} from './types/desktop';

type Role = 'user' | 'coach' | 'system';
type View = 'chat' | 'timeline';
type Mode = 'coach' | 'free';
type Theme = 'system' | 'light' | 'dark';

const PROVIDERS: Array<{
  id: ProviderId;
  baseUrl?: string;
  needsKey: boolean;
}> = [
  { id: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1', needsKey: false },
  { id: 'deepseek', baseUrl: 'https://api.deepseek.com/v1', needsKey: true },
  { id: 'openai', baseUrl: 'https://api.openai.com/v1', needsKey: true },
  { id: 'azure', needsKey: true },
  { id: 'moonshot', baseUrl: 'https://api.moonshot.cn/v1', needsKey: true },
  { id: 'zhipu', baseUrl: 'https://open.bigmodel.cn/api/paas/v4', needsKey: true },
  {
    id: 'dashscope',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    needsKey: true,
  },
  { id: 'custom', needsKey: false },
];

const PROVIDER_LABEL_KEYS: Partial<Record<ProviderId, string>> = {
  ollama: 'provider.ollama',
  moonshot: 'provider.moonshot',
  zhipu: 'provider.zhipu',
  dashscope: 'provider.dashscope',
  custom: 'provider.custom',
};

function providerLabel(id: string): string {
  const key = PROVIDER_LABEL_KEYS[id as ProviderId];
  return key ? t(key) : id;
}

const STATE_KEYS: Record<string, string> = {
  idle: 'state.idle',
  awaiting_score: 'state.awaiting_score',
  needs_correction: 'state.needs_correction',
  turn_complete: 'state.turn_complete',
};

function stateLabel(state: string): string {
  const key = STATE_KEYS[state];
  return key ? t(key) : state;
}

const VERDICT_KEYS: Record<string, string> = {
  auto_passed: 'verdict.auto_passed',
  confirmed: 'verdict.confirmed',
  needs_correction: 'verdict.needs_correction',
};

const VERDICT_TONE: Record<string, string> = {
  auto_passed: 'good',
  confirmed: 'warn',
  needs_correction: 'bad',
};

function verdictLabel(verdict: string): { text: string; tone: string } {
  const key = VERDICT_KEYS[verdict];
  return { text: key ? t(key) : verdict, tone: VERDICT_TONE[verdict] ?? 'warn' };
}

const ACTION_KEYS: Record<string, string> = {
  submit: 'action.submit',
  score: 'action.score',
  next_turn: 'action.next_turn',
  reset: 'action.reset',
  restore: 'action.restore',
  start: 'action.start',
};

function actionLabel(action: string): string {
  const key = ACTION_KEYS[action];
  return key ? t(key) : action;
}

const DIM_KEYS: Record<string, string> = {
  语法: 'dim.grammar',
  用词地道性: 'dim.natural',
  句式多样性: 'dim.variety',
  连贯性: 'dim.coherence',
};

/** 后端维度名仍是中文；已知名称按当前语言展示，自定义维度保持原样。 */
function dimensionLabel(name: string): string {
  const key = DIM_KEYS[name.trim()];
  return key ? t(key) : name;
}

const TEMPLATES = [
  'Describe your weekend',
  'Introduce yourself',
  'Talk about your favorite food',
  'Explain a recent project you worked on',
  'What do you usually do on weekends?',
];

const ACTIVE_KEY = 'opensay.activeSession';
const SORT_KEY = 'opensay.sessionSort';
const THEME_KEY = 'opensay.theme';
const systemThemeQuery = window.matchMedia('(prefers-color-scheme: dark)');

let config: Config | null = null;
let sessions: Session[] = [];
let session: Session | null = null;
let snapshot: MachineSnapshot | null = null;
let busy = false;
let streamTarget: HTMLElement | null = null;
let mode: Mode = 'coach';
let autoSpeak = false;
let collapsed = false;
let searchTimer: number | undefined;
let sortMode: SessionSort = 'recent';
let sessionFilter: SessionFilter = 'all';
let sessionLimit = 50;
let mistakeLimit = 30;
let theme: Theme = 'system';
/** 最近一次提交的回答行：评分失败重试时复用它，避免重复气泡。 */
let lastAnswerRow: HTMLElement | null = null;
/** 对话上下文：陪练与自由模式共用，保证多轮连贯。 */
let chatHistory: ChatMessage[] = [];

/** 语音输入状态；识别结果只回填输入框，不自动提交。 */
type MicState = 'idle' | 'starting' | 'listening' | 'transcribing';
let micState: MicState = 'idle';
let browserAsr: ReturnType<typeof createBrowserAsr> | null = null;
let recorder: Recorder | null = null;
let lanStatus: LanStatus | null = null;

// --- DOM helpers -----------------------------------------------------------

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function byId<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`缺少元素 #${id}`);
  return node as T;
}

function iconLabelButton(className: string, name: Parameters<typeof icon>[0], label: string): HTMLButtonElement {
  const button = el('button', className);
  button.type = 'button';
  setIcon(button, name);
  button.append(el('span', undefined, label));
  return button;
}

function clock(): string {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

/** 会话分组的日期：中文用「M月D日」，英文用「MMM D」。 */
function monthDayLabel(d: Date): string {
  if (getLang() === 'en') {
    return new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(d);
  }
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}

function monthDayShort(d: Date): string {
  if (getLang() === 'en') {
    return new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(d);
  }
  return `${d.getMonth() + 1}/${d.getDate()}`;
}

// --- shell -----------------------------------------------------------------

function mountShell(): void {
  byId('app').innerHTML = `
    <div class="shell">
      <aside class="sidebar">
        <button class="brand-toggle" id="btn-collapse" data-i18n-title="side.collapse" data-i18n-aria-label="side.collapse" aria-expanded="true">
          <span class="brand-mark">${brandMark()}</span>
          <span class="brand-copy">
            <span class="brand-name">OpenSay</span>
            <span class="brand-ver">v0.3.0</span>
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
              <button class="ghost-btn" id="btn-lan-stop" type="button" disabled data-i18n="lan.stop">关闭</button>
              <button class="ghost-btn" id="btn-lan-copy" type="button" disabled data-i18n="lan.copy">复制地址</button>
            </div>
            <div class="form-note" id="lan-note" data-i18n="lan.note">iOS 端需同时填写地址与配对码；只返回剔除密钥后的配置。</div>
          </div>
          <div class="form-note" data-i18n="settings.keyNote">API Key 加密保存到本地配置，不明文落盘；配置与 CLI 共用同一份文件。</div>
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
          <button class="ghost-btn" id="btn-refresh-progress" type="button" data-i18n="progress.refresh">刷新</button>
        </div>
      </div>
    </div>
    <div class="sr-only" id="live" aria-live="polite" aria-atomic="true"></div>
  `;

  renderProviderOptions();
}

function renderProviderOptions(): void {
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

// --- rendering -------------------------------------------------------------

function dayLabel(ts: number): string {
  const d = new Date(ts);
  const now = new Date();
  const sameDay = (a: Date, b: Date): boolean =>
    a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  const yesterday = new Date(now.getTime() - 86400000);
  if (sameDay(d, now)) return t('date.today');
  if (sameDay(d, yesterday)) return t('date.yesterday');
  return monthDayLabel(d);
}

function renderSessions(): void {
  const list = byId('session-list');
  list.replaceChildren();
  const query =
    (document.getElementById('session-search') as HTMLInputElement | null)?.value.trim() ?? '';
  if (sessions.length === 0) {
    const empty = query
      ? t('sessions.emptySearch', { query })
      : sessionFilter !== 'all'
        ? t('sessions.emptyFilter')
        : t('sessions.empty');
    list.append(el('div', 'side-empty', empty));
    return;
  }

  // 后端已把置顶排在最前；这里单独成组，避免按日期分组把它们拆散。
  const pinned = sessions.filter((s) => s.pinned);
  const rest = sessions.filter((s) => !s.pinned);
  if (pinned.length > 0) {
    const head = el('div', 'group-label pinned-label');
    const caret = el('span', 'caret');
    setIcon(caret, 'chevron-down');
    head.append(caret);
    head.append(el('span', undefined, t('sessions.pinned')));
    list.append(head);
    for (const s of pinned) list.append(sessionRow(s));
  }

  let group = '';
  for (const s of rest) {
    const label = dayLabel(s.started_at);
    if (label !== group) {
      group = label;
      const head = el('div', 'group-label');
      const caret = el('span', 'caret');
    setIcon(caret, 'chevron-down');
    head.append(caret);
      head.append(el('span', undefined, label));
      list.append(head);
    }
    list.append(sessionRow(s));
  }

  if (sessions.length >= sessionLimit) {
    const more = el('button', 'side-more', t('sessions.loadMore', { count: sessions.length }));
    more.type = 'button';
    more.addEventListener('click', () => {
      sessionLimit += 50;
      void refreshSessions();
    });
    list.append(more);
  }
}

function sessionRow(s: Session): HTMLElement {
  const row = el('div', 'session-row');
  row.dataset.id = s.id;
  if (session?.id === s.id) row.classList.add('active');
  if (s.pinned) row.classList.add('pinned');

  const main = el('button', 'session-main');
  main.title = s.topic;
  main.append(el('span', 'session-topic', s.topic));
  main.append(el('span', 'session-meta', clockOf(s.started_at)));
  main.addEventListener('click', () => void openSession(s));
  row.append(main, sessionActions(s));
  return row;
}

/** 每行的更多操作菜单：重命名 / 导出 / 删除。 */
function sessionActions(s: Session): HTMLElement {
  const wrap = el('div', 'row-actions');
  const more = el('button', 'row-more');
  setIcon(more, 'more');
  more.type = 'button';
  more.title = t('session.actions');
  more.setAttribute('aria-label', t('session.actionsFor', { topic: s.topic }));
  more.setAttribute('aria-haspopup', 'true');
  more.setAttribute('aria-expanded', 'false');

  const menu = el('div', 'row-menu hidden');
  const close = (): void => {
    menu.classList.add('hidden');
    more.setAttribute('aria-expanded', 'false');
  };

  const item = (label: string, onClick: () => void, danger = false): HTMLElement => {
    const btn = el('button', danger ? 'row-menu-item danger' : 'row-menu-item', label);
    btn.type = 'button';
    btn.addEventListener('click', (e) => {
      e.stopPropagation();
      close();
      onClick();
    });
    return btn;
  };

  more.addEventListener('click', (e) => {
    e.stopPropagation();
    document.querySelectorAll('.row-menu:not(.hidden)').forEach((n) => n.classList.add('hidden'));
    document
      .querySelectorAll('.row-more[aria-expanded="true"]')
      .forEach((n) => n.setAttribute('aria-expanded', 'false'));
    const willOpen = menu.classList.contains('hidden');
    menu.classList.toggle('hidden', !willOpen);
    more.setAttribute('aria-expanded', String(willOpen));
  });

  menu.append(item(s.pinned ? t('session.unpin') : t('session.pin'), () => void togglePin(s)));
  menu.append(item(t('session.rename'), () => startRename(s)));
  menu.append(item(t('session.exportMarkdown'), () => void exportSession(s, 'markdown')));
  menu.append(item(t('session.exportJson'), () => void exportSession(s, 'json')));
  menu.append(item(t('session.delete'), () => void removeSession(s), true));

  wrap.append(more, menu);
  return wrap;
}

/** 按搜索框内容与当前排序刷新列表；空串回到最近会话。 */
async function refreshSessions(): Promise<void> {
  const input = document.getElementById('session-search') as HTMLInputElement | null;
  const query = input?.value.trim() ?? '';
  try {
    sessions = query
      ? await api.searchSessions(query, sessionLimit, sortMode, sessionFilter)
      : await api.listSessions(sessionLimit, sortMode, sessionFilter);
    renderSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }
}

function loadSortMode(): SessionSort {
  const raw = localStorage.getItem(SORT_KEY);
  return raw === 'oldest' || raw === 'topic' ? raw : 'recent';
}

function startRename(s: Session): void {
  const row = Array.from(byId('session-list').querySelectorAll<HTMLElement>('.session-row')).find(
    (r) => r.dataset.id === s.id,
  );
  const main = row?.querySelector<HTMLElement>('.session-main');
  if (!main) return;

  const input = el('input', 'rename-input');
  input.value = s.topic;
  input.setAttribute('aria-label', t('rename.label'));
  main.replaceChildren(input);
  input.focus();
  input.select();

  let done = false;
  const commit = async (): Promise<void> => {
    if (done) return;
    done = true;
    const topic = input.value.trim();
    if (!topic || topic === s.topic) {
      renderSessions();
      return;
    }
    try {
      const updated = await api.renameSession(s.id, topic);
      if (session?.id === s.id) session = updated;
      renderHeader();
      announce(t('rename.done', { topic: updated.topic }));
    } catch (e) {
      system(t('rename.failed', { msg: errorMessage(e) }));
    }
    await refreshSessions();
  };

  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') {
      e.preventDefault();
      void commit();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      done = true;
      renderSessions();
    }
  });
  input.addEventListener('click', (e) => e.stopPropagation());
  input.addEventListener('blur', () => void commit());
}

function downloadFile(filename: string, content: string, type: string): void {
  const blob = new Blob([content], { type });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.append(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

async function exportSession(s: Session, format: 'markdown' | 'json'): Promise<void> {
  let data: SessionExport;
  try {
    data = await api.exportSession(s.id, format);
  } catch (e) {
    system(t('export.failed', { msg: errorMessage(e) }));
    return;
  }
  const type = format === 'json' ? 'application/json;charset=utf-8' : 'text/markdown;charset=utf-8';
  try {
    downloadFile(data.filename, data.content, type);
    announce(t('export.done', { topic: s.topic }));
  } catch {
    try {
      await navigator.clipboard.writeText(data.content);
      system(t('export.copied'));
    } catch (e) {
      system(t('export.failed', { msg: errorMessage(e) }));
    }
  }
}

async function removeSession(s: Session): Promise<void> {
  if (!window.confirm(t('delete.confirm', { topic: s.topic }))) return;
  try {
    await api.deleteSession(s.id);
    const wasCurrent = session?.id === s.id;
    sessions = sessions.filter((x) => x.id !== s.id);
    if (wasCurrent) {
      session = null;
      snapshot = null;
      chatHistory = [];
      localStorage.removeItem(ACTIVE_KEY);
      showWelcome();
      renderHeader();
      renderGoal();
      renderTimeline();
      updateSendState();
    }
    renderSessions();
    announce(t('delete.done', { topic: s.topic }));
  } catch (e) {
    system(t('delete.failed', { msg: errorMessage(e) }));
  }
}

async function togglePin(s: Session): Promise<void> {
  const next = !s.pinned;
  try {
    await api.setSessionPinned(s.id, next);
    await refreshSessions();
    announce(next ? t('pin.done', { topic: s.topic }) : t('unpin.done', { topic: s.topic }));
  } catch (e) {
    system(t('pin.failed', { msg: errorMessage(e) }));
  }
}

function clockOf(ts: number): string {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return '';
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function thresholds(): { confirm: number; auto: number; max: number } {
  const t = config?.correction?.thresholds;
  return {
    confirm: t?.confirm_score ?? 80,
    auto: t?.auto_pass_score ?? 90,
    max: t?.max_attempts ?? 3,
  };
}

function renderHeader(): void {
  byId('topic-title').textContent = session?.topic ?? t('top.defaultTitle');
  const sub = byId('topic-sub');
  sub.replaceChildren();

  const parts: string[] = [];
  if (session) {
    parts.push(t('header.round', { round: snapshot?.round ?? 1 }));
    const prompt = snapshot?.prompt.trim() || session.topic.trim();
    if (prompt && prompt !== session.topic) parts.push(t('header.prompt', { prompt }));
    parts.push(t('header.passLine', { score: thresholds().confirm }));
    if (mode === 'free') parts.push(t('mode.free'));
  }
  parts.forEach((text, i) => {
    if (i > 0) sub.append(el('span', 'sep', '·'));
    sub.append(el('span', undefined, text));
  });
  if (parts.length === 0) sub.append(el('span', undefined, t('top.defaultSub')));

  const pill = byId('state-pill');
  pill.textContent = busy
    ? t('state.processing')
    : (!session
      ? t('state.ready')
      : stateLabel(snapshot?.state ?? 'idle') || snapshot?.state || t('state.ready'));
  pill.classList.toggle('busy', busy);
  pill.classList.toggle('good', !busy && snapshot?.state === 'turn_complete');

  const input = byId<HTMLTextAreaElement>('input');
  input.placeholder = session
    ? t('placeholder.answer')
    : mode === 'free'
      ? t('placeholder.freeChat')
      : t('placeholder.topic');
  input.disabled = busy;
  updateSendState();
}

function updateSendState(): void {
  const input = byId<HTMLTextAreaElement>('input');
  byId<HTMLButtonElement>('btn-send').disabled = busy || input.value.trim().length === 0;
}

function renderGoal(): void {
  const bar = byId('goal-bar');
  bar.replaceChildren();
  const dims = config?.correction?.rubric.dimensions ?? [];
  const dimsText =
    dims.map((d) => dimensionLabel(d.name)).join(' / ') || t('goal.dimsFallback');

  if (!session) {
    bar.append(el('span', undefined, t('goal.selectTopic')));
    bar.append(el('span', 'sep goal-dim-sep', '·'));
    bar.append(el('span', 'goal-dims', t('goal.dims', { dims: dimsText })));
    return;
  }

  if (mode === 'free') {
    bar.append(el('span', undefined, t('mode.free')));
    bar.append(el('span', 'sep', '·'));
    bar.append(el('span', undefined, t('goal.freeNote')));
    return;
  }
  const limits = thresholds();
  bar.append(el('span', undefined, t('goal.target')));
  bar.append(el('b', undefined, t('goal.answer')));
  bar.append(el('span', 'sep', '·'));
  bar.append(el('b', undefined, t('goal.pass', { score: limits.confirm })));
  bar.append(el('span', 'sep goal-dim-sep', '·'));
  bar.append(el('span', 'goal-dims', t('goal.dims', { dims: dimsText })));
  if (snapshot && snapshot.attempts > 0) {
    bar.append(el('span', 'sep', '·'));
    bar.append(
      el('span', undefined, t('goal.attempted', { n: snapshot.attempts, max: limits.max })),
    );
  }
}

function renderModel(): void {
  const chip = byId('model-chip');
  if (!config) {
    chip.textContent = desktopReady ? t('model.configMissing') : t('model.preview');
    return;
  }
  const provider = config.model.provider ?? 'custom';
  chip.textContent = `${providerLabel(provider)} · ${config.model.model_id}`;
  chip.title = chip.textContent;
  const ttsOff = config.tts.enabled === false;
  byId('btn-speak').classList.toggle('hidden', ttsOff);
  if (ttsOff && autoSpeak) {
    autoSpeak = false;
    byId('btn-speak').classList.remove('on');
    byId('btn-speak').setAttribute('aria-pressed', 'false');
    localStorage.setItem('opensay.autoSpeak', '0');
  }
  renderPrivacy();
}

function renderPrivacy(): void {
  const note = byId('privacy-note');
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

function renderTimeline(): void {
  const box = byId('timeline');
  box.replaceChildren();
  const rows = snapshot?.history ?? [];
  if (rows.length === 0) {
    box.append(el('div', 'tl-empty', t('timeline.empty')));
    return;
  }
  const head = el('div', 'tl-head');
  for (const label of [
    t('timeline.seq'),
    t('timeline.action'),
    t('timeline.state'),
    t('timeline.score'),
  ]) {
    head.append(el('div', undefined, label));
  }
  box.append(head);

  for (const r of rows) {
    const row = el('div', 'tl-row');
    row.append(el('div', 'tl-seq', `#${r.seq}`));
    row.append(el('div', 'tl-note', r.note || actionLabel(r.action)));
    row.append(el('div', 'tl-state', stateLabel(r.to)));
    const total = el('div', 'tl-total');
    if (typeof r.total === 'number') {
      const v = r.total;
      total.textContent = `${v}`;
      total.classList.add(v >= thresholds().confirm ? 'score-good' : 'score-bad');
    } else {
      total.textContent = '—';
      total.style.color = 'var(--text-faint)';
    }
    row.append(total);
    box.append(row);
  }
}

function scrollBottom(): void {
  const box = byId('messages');
  box.scrollTop = box.scrollHeight;
}

function scoreDetails(report: ScoreReport): HTMLElement {
  const limits = thresholds();
  const card = el('div', 'score-card');
  const gap = report.total - limits.confirm;
  card.append(
    el(
      'div',
      'score-detail-meta',
      gap >= 0
        ? t('score.above', { gap, n: report.dimensions.length })
        : t('score.below', { gap: -gap, n: report.dimensions.length }),
    ),
  );

  const grid = el('div', 'score-grid');
  for (const d of report.dimensions) {
    const cell = el('div', 'dim');
    const top = el('div', 'dim-top');
    const nameWrap = el('span');
    nameWrap.append(el('span', 'dim-name', dimensionLabel(d.name)));
    nameWrap.append(el('span', 'dim-weight', `×${d.weight.toFixed(2)}`));
    top.append(nameWrap);
    const sc = el('span', 'dim-score', String(d.score));
    sc.style.color = d.score >= limits.confirm ? 'var(--good)' : d.score >= limits.confirm - 10 ? 'var(--warn)' : 'var(--bad)';
    top.append(sc);
    cell.append(top);

    const track = el('div', 'dim-track');
    const fill = el('div', 'dim-fill');
    if (d.score < limits.confirm - 10) fill.classList.add('bad');
    else if (d.score < limits.confirm) fill.classList.add('warn');
    fill.style.width = `${Math.max(0, Math.min(100, d.score))}%`;
    track.append(fill);
    cell.append(track);

    if (d.comment) cell.append(el('div', 'dim-comment', d.comment));
    grid.append(cell);
  }
  card.append(grid);

  if (report.comments.length) {
    const notes = el('div', 'score-notes');
    notes.append(el('div', 'score-notes-title', t('score.improve')));
    for (const c of report.comments) notes.append(el('div', 'score-note', c));
    card.append(notes);
  }
  return card;
}

/** 默认只显示分数胶囊；点击后在回答下方展开维度与建议。 */
function scoreSummary(
  report: ScoreReport,
  opts: { attempt?: number; released?: boolean } = {},
): HTMLElement {
  const limits = thresholds();
  const verdict = verdictOf(report, {
    confirm_score: limits.confirm,
    auto_pass_score: limits.auto,
    max_attempts: limits.max,
  });
  const v = opts.released ? { text: t('verdict.released'), tone: 'warn' } : verdictLabel(verdict);

  const wrap = el('div', 'answer-score');
  const btn = el('button', 'score-pill');
  btn.type = 'button';
  btn.setAttribute('aria-expanded', 'false');
  btn.append(el('span', 'score-pill-total', String(report.total)));
  btn.append(el('span', 'score-pill-unit', '/100'));
  btn.append(el('span', `score-pill-verdict ${v.tone}`, v.text));
  if (opts.attempt && opts.attempt > 1) {
    btn.append(el('span', 'score-pill-attempt', t('score.attempt', { n: opts.attempt })));
  }
  btn.append(el('span', 'score-pill-label', t('score.label')));
  const chevron = el('span', 'score-pill-chevron');
  setIcon(chevron, 'chevron-down');
  btn.append(chevron);

  const detail = el('div', 'score-detail hidden');
  detail.append(scoreDetails(report));
  btn.addEventListener('click', () => {
    const open = detail.classList.contains('hidden');
    detail.classList.toggle('hidden', !open);
    btn.setAttribute('aria-expanded', String(open));
    wrap.classList.toggle('open', open);
  });

  wrap.append(btn, detail);
  return wrap;
}

function attachScore(
  row: HTMLElement | null,
  report: ScoreReport,
  opts: { attempt?: number; released?: boolean; scroll?: boolean } = {},
): void {
  if (!row) return;
  const body = row.querySelector<HTMLElement>('.msg-body');
  if (!body) return;
  body.append(scoreSummary(report, { attempt: opts.attempt, released: opts.released }));
  if (opts.scroll !== false) scrollBottom();
}

function addMessage(role: Role, text: string): HTMLElement {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();

  const row = el('div', `msg msg-${role}`);
  if (role === 'coach') {
    const avatar = el('div', 'avatar-coach');
    avatar.innerHTML = brandMark();
    row.append(avatar);
  }

  const body = el('div', 'msg-body');
  const meta = el('div', 'msg-meta');
  meta.append(el('span', 'msg-role', role === 'coach' ? t('role.coach') : t('role.user')));
  meta.append(el('span', 'msg-time', clock()));
  body.append(meta);
  const bubble = el('div', 'bubble', text);
  body.append(bubble);
  row.append(body);

  if (role === 'coach') {
    const actions = el('div', 'msg-actions');
    const copy = iconLabelButton('act-btn', 'copy', t('action.copy'));
    copy.addEventListener('click', () => {
      void navigator.clipboard?.writeText(text);
    });
    actions.append(copy);
    if (text.trim()) {
      const speak = iconLabelButton('act-btn', 'volume', t('action.speak'));
      speak.addEventListener('click', () => {
        void api.speak(text).catch((e: unknown) => system(t('speak.failed', { msg: errorMessage(e) })));
      });
      actions.append(speak);
    }
    body.append(actions);
  }

  box.append(row);
  scrollBottom();
  return bubble;
}

function showWelcome(): void {
  const box = byId('messages');
  box.replaceChildren();
  box.classList.add('welcome-mode');
  setToolsOpen(true);
  const wrap = el('div', 'welcome');
  const mark = el('div', 'welcome-mark');
  mark.innerHTML = brandMark();
  wrap.append(mark);
  wrap.append(el('h2', undefined, t('welcome.title')));
  wrap.append(
    el('p', undefined, t('welcome.body')),
  );
  const dims = el('div', 'welcome-dims');
  const names = config?.correction?.rubric.dimensions.map((d) => dimensionLabel(d.name)) ?? [
    t('dim.grammar'),
    t('dim.natural'),
    t('dim.variety'),
    t('dim.coherence'),
  ];
  for (const n of names) dims.append(el('span', undefined, n));
  wrap.append(dims);

  const chips = el('div', 'chips');
  for (const topic of TEMPLATES.slice(0, 3)) {
    const chip = el('button', 'chip', topic);
    chip.addEventListener('click', () => {
      const input = byId<HTMLTextAreaElement>('input');
      input.value = topic;
      input.focus();
      updateSendState();
    });
    chips.append(chip);
  }
  wrap.append(chips);
  box.append(wrap);
}

function system(text: string): void {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const row = el('div', 'msg msg-system');
  row.append(el('div', 'sys', text));
  box.append(row);
  scrollBottom();
  announce(text);
}

/** 恢复会话后在对话流内高亮当前待答问题，避免只靠顶部小字。 */
function currentPromptCard(prompt: string): void {
  if (!prompt.trim()) return;
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const row = el('div', 'msg msg-prompt');
  row.append(el('div', 'prompt-label', t('restore.currentPrompt')));
  row.append(el('div', 'prompt-text', prompt));
  box.append(row);
}

function announce(text: string): void {
  const live = document.getElementById('live');
  if (live) live.textContent = text;
}

/** 评分/对话中的行内指示，避免用户只看到右上角的小 pill。 */
function showThinking(label: string): HTMLElement {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  const row = el('div', 'msg msg-coach thinking-row');
  const avatar = el('div', 'avatar-coach');
  avatar.innerHTML = brandMark();
  row.append(avatar);
  const body = el('div', 'msg-body');
  const bubble = el('div', 'bubble');
  fillTyping(bubble, label);
  body.append(bubble);
  row.append(body);
  box.append(row);
  scrollBottom();
  announce(label);
  return row;
}

interface ErrorAction {
  label: string;
  onClick: () => void;
}

/** 可操作的行内错误卡，替代灰色的一行系统提示。 */
function showError(title: string, message: string, actions: ErrorAction[] = []): void {
  const box = byId('messages');
  box.classList.remove('welcome-mode');
  box.querySelector('.welcome')?.remove();
  box.querySelector('.error-card')?.closest('.msg')?.remove();

  const row = el('div', 'msg msg-system');
  const card = el('div', 'error-card');
  card.setAttribute('role', 'alert');
  const errorTitle = el('div', 'error-title');
  setIcon(errorTitle, 'alert');
  errorTitle.append(el('span', undefined, title));
  card.append(errorTitle);
  card.append(el('div', 'error-message', message));
  if (actions.length > 0) {
    const bar = el('div', 'error-actions');
    for (const action of actions) {
      const btn = el('button', 'error-btn', action.label);
      btn.addEventListener('click', action.onClick);
      bar.append(btn);
    }
    card.append(bar);
  }
  row.append(card);
  box.append(row);
  scrollBottom();
  announce(t('system.announce', { title, message }));
}

function clearError(): void {
  byId('messages').querySelector('.error-card')?.closest('.msg')?.remove();
}

function errorMessage(e: unknown): string {
  if (e instanceof ApiError) return e.message;
  const text = String(e);
  return text.replace(/^Error:\s*/, '');
}

// --- flow ------------------------------------------------------------------

function fillTyping(node: HTMLElement, label: string): void {
  node.classList.add('typing');
  node.setAttribute('aria-label', label);
  for (let i = 0; i < 3; i += 1) node.append(el('span', 'typing-dot'));
}

function reportFromScore(score: ScoreRecord): ScoreReport {
  return { dimensions: score.dimensions, total: score.total, comments: [] };
}

/** 恢复会话：按时间重放对话，并把每次评分挂回对应的用户回答。 */
function renderRestoredHistory(history: SessionHistory): void {
  const box = byId('messages');
  box.replaceChildren();
  box.classList.remove('welcome-mode');

  const scoresByTurn = new Map<string, ScoreRecord[]>();
  const sortedScores = [...history.scores].sort(
    (a, b) => a.created_at - b.created_at || a.attempt - b.attempt,
  );
  for (const score of sortedScores) {
    const list = scoresByTurn.get(score.turn_id) ?? [];
    list.push(score);
    scoresByTurn.set(score.turn_id, list);
  }

  const turnsById = new Map(history.turns.map((turn) => [turn.id, turn]));
  const released = (score: ScoreRecord): boolean => {
    const turn = turnsById.get(score.turn_id);
    return (
      turn?.state === 'turn_complete' &&
      score.attempt === turn.attempts &&
      score.verdict === 'needs_correction'
    );
  };
  const used = new Map<string, number>();
  const messages = [...history.messages].sort((a, b) => a.created_at - b.created_at);
  for (const msg of messages) {
    if (msg.role !== 'user') {
      addMessage('coach', msg.content);
      continue;
    }
    const bubble = addMessage('user', msg.content);
    const row = bubble.closest<HTMLElement>('.msg');
    const list = scoresByTurn.get(msg.turn_id) ?? [];
    const index = used.get(msg.turn_id) ?? 0;
    const score = list[index];
    if (score) {
      attachScore(row, reportFromScore(score), {
        attempt: score.attempt,
        released: released(score),
        scroll: false,
      });
      used.set(msg.turn_id, index + 1);
    }
  }

  // 兜底：有评分但缺少对应消息时，仍把评分展示出来。
  const orphaned = sortedScores.filter((s) => (used.get(s.turn_id) ?? 0) === 0);
  if (orphaned.length > 0) {
    const bubble = addMessage('user', t('walk.orphan'));
    const row = bubble.closest<HTMLElement>('.msg');
    for (const score of orphaned) {
      attachScore(row, reportFromScore(score), {
        attempt: score.attempt,
        released: released(score),
        scroll: false,
      });
    }
  }

  if (messages.length === 0 && orphaned.length === 0) {
    box.append(el('div', 'restore-empty', t('walk.empty')));
  }
  scrollBottom();
}

async function openSession(s: Session): Promise<void> {
  if (busy) return;
  busy = true;
  renderHeader();
  try {
    session = s;
    chatHistory = [];
    lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, s.id);
    snapshot = await api.restoreSession(s.id);

    let history: SessionHistory | null = null;
    try {
      history = await api.sessionHistory(s.id);
    } catch {
      history = null;
    }
    if (history) {
      renderRestoredHistory(history);
      chatHistory = history.messages
        .filter((m: MessageRecord) => m.role === 'user' || m.role === 'assistant')
        .map((m) => ({ role: m.role, content: m.content }));
    } else {
      showWelcome();
      if (snapshot.last_report) {
        const bubble = addMessage('user', t('walk.prevAnswer'));
        attachScore(bubble.closest<HTMLElement>('.msg'), snapshot.last_report);
      }
    }

    renderSessions();
    renderHeader();
    renderGoal();
    renderTimeline();
    system(t('restore.done', { topic: s.topic, round: snapshot.round }));
    if (mode !== 'free' && snapshot.state !== 'turn_complete') {
      const prompt = snapshot.prompt.trim() || s.topic.trim();
      if (prompt) currentPromptCard(prompt);
    }
    scrollBottom();
  } catch (e) {
    system(t('restore.failed', { msg: errorMessage(e) }));
  } finally {
    busy = false;
    renderHeader();
    updateSendState();
  }
}

async function newSession(): Promise<void> {
  if (busy) return;
  session = null;
  snapshot = null;
  chatHistory = [];
  lastAnswerRow = null;
  localStorage.removeItem(ACTIVE_KEY);
  showWelcome();
  renderSessions();
  renderHeader();
  renderGoal();
  renderTimeline();
  updateSendState();
  byId<HTMLTextAreaElement>('input').focus();
}

async function streamCoachReply(
  prompt: string,
  opts: { pushUser?: boolean } = {},
): Promise<string> {
  const { pushUser = true } = opts;
  if (pushUser) chatHistory.push({ role: 'user', content: prompt });
  const target = addMessage('coach', '');
  fillTyping(target, t('coach.thinking'));
  streamTarget = target;
  let full = '';
  try {
    full = await api.chat(chatHistory);
  } catch (e) {
    target.closest('.msg')?.remove();
    throw e;
  } finally {
    streamTarget = null;
  }
  const streamed = target.textContent ?? '';
  const text = full || streamed;
  target.classList.remove('typing');
  target.replaceChildren();
  target.textContent = text;
  chatHistory.push({ role: 'assistant', content: text });
  if (text.trim()) {
    // 先落库再返回，保证下一轮创建前回复已经归属当前轮次。
    await api.recordMessage('assistant', text).catch(() => undefined);
  }
  if (autoSpeak && config?.tts?.enabled !== false && text.trim()) {
    void api.speak(text).catch(() => undefined);
  }
  if (text.trim()) announce(text);
  return text;
}

async function restartRound(seedText = ''): Promise<void> {
  if (busy) return;
  busy = true;
  renderHeader();
  try {
    snapshot = await api.reset();
    clearError();
    if (seedText) {
      const input = byId<HTMLTextAreaElement>('input');
      input.value = seedText;
      input.focus();
    }
    system(t('restart.done'));
    renderHeader();
    renderGoal();
    renderTimeline();
  } catch (e) {
    showError(t('restart.failed'), errorMessage(e), [
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
  } finally {
    busy = false;
    renderHeader();
    updateSendState();
  }
}

async function continueTurn(): Promise<void> {
  if (busy) return;
  busy = true;
  renderHeader();
  try {
    snapshot = await api.nextTurn(session?.topic);
    clearError();
    system(t('next.done'));
    renderHeader();
    renderGoal();
    renderTimeline();
  } catch (e) {
    showError(t('next.failed'), errorMessage(e), [
      { label: t('action.retry'), onClick: () => void continueTurn() },
    ]);
  } finally {
    busy = false;
    renderHeader();
    updateSendState();
  }
}

async function runFreeChat(text: string, opts: { appendUser?: boolean } = {}): Promise<void> {
  if (!session || busy) return;
  const { appendUser = true } = opts;
  clearError();
  busy = true;
  renderHeader();
  if (appendUser) {
    addMessage('user', text);
    await api.recordMessage('user', text).catch(() => undefined);
  }
  try {
    await streamCoachReply(text, { pushUser: appendUser });
  } catch (e) {
    showError(t('chat.failed'), errorMessage(e), [
      {
        label: t('action.retry'),
        onClick: () => {
          clearError();
          void runFreeChat(text, { appendUser: false });
        },
      },
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
  } finally {
    busy = false;
    renderHeader();
    updateSendState();
  }
}

/** 从老师回复的末尾提取追问；没有追问时本轮继续沿用原话题。 */
function followUpQuestion(reply: string): string | null {
  const lines = reply.split('\n').reverse();
  for (const line of lines) {
    const clean = line.replace(/^[-*#>\s]+/, '').trim();
    const questions = clean.match(/[^。！？!?]*[?？]/g);
    if (!questions?.length) continue;
    const question = questions[questions.length - 1].trim().replace(/^[*_]+|[*_]+$/g, '');
    if (question) return question.slice(0, 500);
  }
  return null;
}

/** 对话反馈必须看到评分，避免低分回答收到完全相反的口头评价。 */
function coachFeedbackPrompt(prompt: string, answer: string, report: ScoreReport): string {
  const dimensions = report.dimensions
    .map((d) => `- ${d.name}：${d.score}/100${d.comment ? `；${d.comment}` : ''}`)
    .join('\n');
  return `当前问题：${prompt}\n我的回答：${answer}\n\n本次评分：${report.total}/100\n${dimensions}\n请结合以上评分回应，语气与分数保持一致，并自然提出一个下一步问题。`;
}

function wasReleased(snapshot: MachineSnapshot): boolean {
  return (
    snapshot.state === 'turn_complete' &&
    snapshot.attempts >= snapshot.max_attempts &&
    (snapshot.last_report?.total ?? 100) < thresholds().confirm
  );
}

async function runScore(text: string, opts: { appendUser?: boolean } = {}): Promise<void> {
  if (!session || busy) return;
  const { appendUser = true } = opts;
  const topic = snapshot?.prompt.trim() || session.topic;
  clearError();
  busy = true;
  renderHeader();
  updateSendState();
  if (appendUser || !lastAnswerRow) {
    const bubble = addMessage('user', text);
    lastAnswerRow = bubble.closest<HTMLElement>('.msg');
  }
  const thinking = showThinking(t('score.thinking'));

  let scored: MachineSnapshot;
  try {
    await api.submit();
    scored = await api.score(topic, text);
  } catch (e) {
    thinking.remove();
    try {
      snapshot = await api.cancelSubmit();
    } catch {
      try {
        snapshot = await api.snapshot();
      } catch {
        // 保持原快照，至少让 UI 可继续操作。
      }
    }
    busy = false;
    renderHeader();
    renderGoal();
    updateSendState();
    const actions: ErrorAction[] = [];
    if (!(e instanceof ApiError) || e.retryable) {
      actions.push({
        label: t('action.retryScore'),
        onClick: () => {
          clearError();
          void runScore(text, { appendUser: false });
        },
      });
    }
    actions.push({ label: t('action.restartRound'), onClick: () => void restartRound(text) });
    actions.push({ label: t('action.openSettings'), onClick: openSettings });
    showError(t('score.failed'), errorMessage(e), actions);
    return;
  }

  thinking.remove();
  snapshot = scored;
  const released = wasReleased(scored);
  if (scored.last_report) {
    attachScore(lastAnswerRow, scored.last_report, { attempt: scored.attempts, released });
  }
  renderHeader();
  renderGoal();
  renderTimeline();
  const total = scored.last_report?.total;
  announce(
    total != null
      ? t('score.announceTotal', {
        total,
        verdict: released ? t('verdict.released') : stateLabel(scored.state),
      })
      : t('score.announceState', { state: stateLabel(scored.state) }),
  );

  if (scored.state === 'turn_complete') {
    try {
      const reply = await streamCoachReply(
        scored.last_report ? coachFeedbackPrompt(topic, text, scored.last_report) : `当前问题：${topic}\n我的回答：${text}`,
      );
      const nextPrompt = followUpQuestion(reply) ?? session.topic;
      snapshot = await api.nextTurn(nextPrompt);
      system(released ? t('score.releasedNext') : t('next.done'));
      renderHeader();
      renderGoal();
      renderTimeline();
    } catch (e) {
      showError(t('score.finishFailed'), errorMessage(e), [
        { label: t('action.continueNext'), onClick: () => void continueTurn() },
      ]);
    }
  } else if (scored.state === 'needs_correction') {
    system(
      t('score.needsCorrection', { n: scored.attempts, max: scored.max_attempts }),
    );
  }

  try {
    await refreshSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }
  busy = false;
  renderHeader();
  updateSendState();
}

async function send(): Promise<void> {
  const input = byId<HTMLTextAreaElement>('input');
  const text = input.value.trim();
  if (!text || busy) return;
  input.value = '';
  input.style.height = 'auto';
  updateSendState();

  if (!session && mode === 'free') {
    await startFreeSession(text);
    return;
  }

  if (!session) {
    busy = true;
    renderHeader();
    try {
      const created = await api.startSession(text);
      session = created;
      lastAnswerRow = null;
      localStorage.setItem(ACTIVE_KEY, created.id);
      snapshot = await api.snapshot();
      const intro = t('chat.intro', { topic: text });
      addMessage('user', text);
      addMessage('coach', intro);
      chatHistory = [
        { role: 'user', content: `话题：${text}` },
        { role: 'assistant', content: intro },
      ];
      await api.recordMessage('assistant', intro).catch(() => undefined);
      await refreshSessions();
      renderHeader();
      renderGoal();
      announce(t('chat.started', { topic: text }));
    } catch (e) {
      input.value = text;
      updateSendState();
      showError(t('chat.createFailed'), errorMessage(e), [
        { label: t('action.openSettings'), onClick: openSettings },
      ]);
    } finally {
      busy = false;
      renderHeader();
      updateSendState();
    }
    return;
  }

  if (mode === 'free') {
    await runFreeChat(text);
    return;
  }
  await runScore(text);
}

/**
 * 自由对话没有会话时，先建一个「自由对话」会话再发送；
 * 不能把用户的第一句话当成话题，否则侧栏会出现一句被误命名为话题的聊天。
 */
async function startFreeSession(first: string): Promise<void> {
  busy = true;
  renderHeader();
  try {
    const created = await api.startSession(t('chat.freeTopic'));
    session = created;
    lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, created.id);
    snapshot = await api.snapshot();
    chatHistory = [];
    system(t('chat.freeStarted'));
    await refreshSessions();
    renderHeader();
    renderGoal();
  } catch (e) {
    byId<HTMLTextAreaElement>('input').value = first;
    showError(t('chat.freeCreateFailed'), errorMessage(e), [
      { label: t('action.openSettings'), onClick: openSettings },
    ]);
    busy = false;
    renderHeader();
    updateSendState();
    return;
  }
  busy = false;
  await runFreeChat(first);
}

// --- settings --------------------------------------------------------------

function setFormError(text: string): void {
  const node = byId('f-error');
  node.textContent = text;
  node.classList.toggle('hidden', !text);
}

function openSettings(): void {
  byId<HTMLSelectElement>('f-provider').value = config?.model.provider ?? 'custom';
  byId<HTMLInputElement>('f-model').value = config?.model.model_id ?? '';
  byId<HTMLInputElement>('f-key').value = '';
  byId<HTMLInputElement>('f-url').value = config?.model.base_url ?? '';
  byId<HTMLInputElement>('f-temp').value = String(config?.model.temperature ?? 0.3);
  byId<HTMLInputElement>('f-chat-model').value = config?.model.chat?.model_id ?? '';
  byId<HTMLInputElement>('f-chat-temp').value = '';

  const thresholds = config?.correction?.thresholds;
  byId<HTMLSelectElement>('f-persona').value =
    config?.correction?.persona ?? config?.app.persona ?? 'encouraging';
  byId<HTMLInputElement>('f-confirm').value = String(thresholds?.confirm_score ?? 85);
  byId<HTMLInputElement>('f-auto').value = String(thresholds?.auto_pass_score ?? 90);
  byId<HTMLInputElement>('f-max').value = String(thresholds?.max_attempts ?? 3);
  byId<HTMLInputElement>('f-tts-enabled').checked = config?.tts?.enabled !== false;
  setSelect('f-tts-engine', config?.tts?.engine ?? 'browser', 'browser');
  byId<HTMLInputElement>('f-asr-enabled').checked = config?.asr?.enabled !== false;
  setSelect('f-asr-engine', config?.asr?.engine ?? 'browser', 'browser');
  setSelect('f-asr-lang', config?.asr?.language ?? '', '');

  byId<HTMLSelectElement>('f-theme').value = theme;
  byId<HTMLSelectElement>('f-ui-lang').value = getLang();
  setFormError('');
  byId('settings-mask').classList.remove('hidden');
  void refreshLan();
  byId<HTMLInputElement>('f-model').focus();
}

/** 下拉兜底：配置里出现当前 UI 未提供的引擎时，回退到可用项。 */
function setSelect(id: string, value: string, fallback: string): void {
  const select = byId<HTMLSelectElement>(id);
  const exists = Array.from(select.options).some((opt) => opt.value === value);
  select.value = exists ? value : fallback;
}

function closeSettings(): void {
  byId('settings-mask').classList.add('hidden');
  setFormError('');
}

// --- 错题本 ----------------------------------------------------------------

function closeMistakes(): void {
  byId('mistakes-mask').classList.add('hidden');
  byId('nav-mistakes').classList.remove('active');
}

async function openMistakes(): Promise<void> {
  mistakeLimit = 30;
  byId('mistakes-mask').classList.remove('hidden');
  byId('nav-mistakes').classList.add('active');
  await refreshMistakes();
}

async function refreshMistakes(): Promise<void> {
  const list = byId('mistakes-list');
  list.replaceChildren(el('div', 'side-empty', t('common.loading')));
  const below = config?.correction?.thresholds?.confirm_score ?? 85;
  try {
    const items = await api.listMistakes(below, mistakeLimit);
    list.replaceChildren();
    if (items.length === 0) {
      list.append(el('div', 'side-empty', t('mistakes.none', { below })));
      byId('mistakes-note').textContent = '';
      return;
    }
    byId('mistakes-note').textContent = t('mistakes.note', { n: items.length, below });
    for (const item of items) list.append(mistakeRow(item));
    if (items.length >= mistakeLimit) {
      const more = el('button', 'ghost-btn mistakes-more', t('common.loadMore'));
      more.type = 'button';
      more.addEventListener('click', () => {
        mistakeLimit += 30;
        void refreshMistakes();
      });
      list.append(more);
    }
  } catch (e) {
    list.replaceChildren(el('div', 'side-empty', t('common.loadFailed', { msg: errorMessage(e) })));
  }
}

function mistakeRow(item: MistakeItem): HTMLElement {
  const row = el('button', 'mistake-row');
  row.type = 'button';
  const head = el('div', 'mistake-head');
  head.append(el('span', 'mistake-topic', item.topic));
  head.append(
    el('span', 'mistake-score', item.score ? t('mistake.score', { total: item.score.total }) : t('mistake.unscored')),
  );
  const verdict = item.score
    ? verdictLabel(item.score.verdict).text
    : t('mistake.unscored');
  row.append(
    head,
    el(
      'div',
      'mistake-meta',
      t('mistake.meta', {
        n: item.turn.ordinal,
        state: stateLabel(item.turn.state),
        verdict,
      }),
    ),
  );
  row.addEventListener('click', async () => {
    try {
      const s = await api.getSession(item.turn.session_id);
      closeMistakes();
      await openSession(s);
      system(t('mistake.from', { topic: item.topic, n: item.turn.ordinal }));
    } catch (e) {
      showError(t('mistakes.openFailed'), errorMessage(e));
    }
  });
  return row;
}

// --- 长期进步 --------------------------------------------------------------

function closeProgress(): void {
  byId('progress-mask').classList.add('hidden');
  byId('nav-progress').classList.remove('active');
}

async function openProgress(): Promise<void> {
  byId('progress-mask').classList.remove('hidden');
  byId('nav-progress').classList.add('active');
  await refreshProgress();
}

/** 按本地时区分日聚合；只取最近 14 个有数据的日子。 */
function dailyAverages(
  scores: ProgressScore[],
): Array<{ label: string; short: string; avg: number; count: number }> {
  const buckets = new Map<
    string,
    { at: number; label: string; short: string; sum: number; count: number }
  >();
  for (const score of scores) {
    const date = new Date(score.at);
    const key = `${date.getFullYear()}-${date.getMonth() + 1}-${date.getDate()}`;
    const bucket = buckets.get(key) ?? {
      at: score.at,
      label: monthDayLabel(date),
      short: monthDayShort(date),
      sum: 0,
      count: 0,
    };
    bucket.sum += score.total;
    bucket.count += 1;
    bucket.at = Math.min(bucket.at, score.at);
    buckets.set(key, bucket);
  }
  return Array.from(buckets.values())
    .sort((a, b) => a.at - b.at)
    .slice(-14)
    .map((b) => ({ label: b.label, short: b.short, avg: b.sum / b.count, count: b.count }));
}

function dimensionAverages(scores: ProgressScore[]): Array<{ name: string; avg: number }> {
  const map = new Map<string, { sum: number; count: number }>();
  for (const score of scores) {
    for (const dimension of score.dimensions) {
      const cur = map.get(dimension.name) ?? { sum: 0, count: 0 };
      cur.sum += dimension.score;
      cur.count += 1;
      map.set(dimension.name, cur);
    }
  }
  return Array.from(map.entries()).map(([name, v]) => ({ name, avg: v.sum / v.count }));
}

function progressStat(label: string, value: string, hint?: string): HTMLElement {
  const card = el('div', 'progress-stat');
  card.append(el('span', 'progress-stat-label', label), el('b', 'progress-stat-value', value));
  if (hint) card.append(el('span', 'progress-stat-hint', hint));
  return card;
}

async function refreshProgress(): Promise<void> {
  const body = byId('progress-body');
  body.replaceChildren(el('div', 'side-empty', t('common.loading')));
  try {
    const data = await api.progressOverview(200);
    body.replaceChildren();
    if (data.scores.length === 0) {
      body.append(el('div', 'side-empty', t('progress.empty')));
      byId('progress-note').textContent = '';
      return;
    }

    const confirm = config?.correction?.thresholds?.confirm_score ?? 85;
    const average = data.scores.reduce((sum, s) => sum + s.total, 0) / data.scores.length;
    const best = Math.max(...data.scores.map((s) => s.total));
    const passed = data.scores.filter((s) => s.total >= confirm).length;

    const stats = el('div', 'progress-stats');
    stats.append(
      progressStat(t('progress.sessions'), String(data.sessions)),
      progressStat(t('progress.scores'), String(data.scores.length)),
      progressStat(t('progress.average'), average.toFixed(1)),
      progressStat(t('progress.best'), String(best)),
      progressStat(
        t('progress.passRate'),
        `${Math.round((passed / data.scores.length) * 100)}%`,
        t('progress.passHint', { score: confirm, passed, total: data.scores.length }),
      ),
    );
    body.append(stats);

    const recent = data.scores.slice(-10);
    const previous = data.scores.slice(-20, -10);
    if (previous.length > 0) {
      const avgOf = (list: ProgressScore[]): number =>
        list.reduce((sum, s) => sum + s.total, 0) / list.length;
      const delta = avgOf(recent) - avgOf(previous);
      const sign = delta >= 0 ? '+' : '';
      body.append(
        el(
          'h3',
          'progress-h',
          t('progress.delta', { sign, delta: delta.toFixed(1) }),
        ),
      );
    }

    const days = dailyAverages(data.scores);
    body.append(el('h3', 'progress-h', t('progress.recent')));
    const bars = el('div', 'progress-bars');
    for (const day of days) {
      const col = el('div', 'progress-bar-col');
      col.title = t('progress.barTitle', {
        label: day.label,
        avg: day.avg.toFixed(1),
        count: day.count,
      });
      const bar = el('div', 'progress-bar');
      bar.style.height = `${Math.max(4, Math.round(day.avg))}%`;
      bar.classList.toggle('low', day.avg < confirm);
      col.append(bar, el('span', 'progress-bar-label', day.short));
      bars.append(col);
    }
    body.append(bars);

    const dims = dimensionAverages(data.scores);
    body.append(el('h3', 'progress-h', t('progress.dimAvg')));
    const dimBox = el('div', 'progress-dims');
    for (const dim of dims) {
      const row = el('div', 'progress-dim');
      const head = el('div', 'progress-dim-head');
      head.append(el('span', undefined, dimensionLabel(dim.name)), el('b', undefined, dim.avg.toFixed(1)));
      const track = el('div', 'progress-track');
      const fill = el('div', 'progress-fill');
      fill.style.width = `${Math.round(dim.avg)}%`;
      track.append(fill);
      row.append(head, track);
      dimBox.append(row);
    }
    body.append(dimBox);

    byId('progress-note').textContent = t('progress.note', {
      sessions: data.sessions,
      turns: data.turns,
    });
  } catch (e) {
    body.replaceChildren(el('div', 'side-empty', t('common.loadFailed', { msg: errorMessage(e) })));
  }
}

/** 备份全部会话为单个 JSON；会话内容仍由后端导出，避免前端重建格式。 */
async function backupAllSessions(): Promise<void> {
  const note = byId('progress-note');
  note.textContent = t('progress.packing');
  try {
    const all = await api.listSessions(1000, 'recent', 'all');
    const sessions: unknown[] = [];
    for (const s of all) {
      const data = await api.exportSession(s.id, 'json');
      try {
        sessions.push(JSON.parse(data.content));
      } catch {
        sessions.push({ topic: s.topic, content: data.content });
      }
    }
    const payload = {
      app: 'opensay',
      exported_at: new Date().toISOString(),
      sessions,
    };
    downloadFile(
      `opensay-backup-${new Date().toISOString().slice(0, 10)}.json`,
      JSON.stringify(payload, null, 2),
      'application/json;charset=utf-8',
    );
    note.textContent = t('progress.backupDone', { n: sessions.length });
    announce(t('progress.backupAnnounce', { n: sessions.length }));
  } catch (e) {
    note.textContent = t('progress.backupFailed', { msg: errorMessage(e) });
  }
}

async function saveSettings(): Promise<void> {
  const provider = byId<HTMLSelectElement>('f-provider').value as ProviderId;
  const modelId = byId<HTMLInputElement>('f-model').value.trim();
  if (!modelId) {
    setFormError(t('settings.needModel'));
    return;
  }
  const num = (id: string): number | null => {
    const raw = byId<HTMLInputElement>(id).value.trim();
    if (!raw) return null;
    const v = Number(raw);
    return Number.isFinite(v) ? v : null;
  };
  const str = (id: string): string | null => byId<HTMLInputElement>(id).value.trim() || null;
  const int = (id: string, fallback: number): number => {
    const raw = byId<HTMLInputElement>(id).value.trim();
    const value = Number(raw);
    return raw && Number.isFinite(value) ? Math.trunc(value) : fallback;
  };

  const confirmScore = int('f-confirm', 85);
  const autoPassScore = int('f-auto', 90);
  const maxAttempts = int('f-max', 3);
  if (confirmScore < 0 || confirmScore > 100 || autoPassScore < 0 || autoPassScore > 100) {
    setFormError(t('settings.thresholdRange'));
    return;
  }
  if (confirmScore > autoPassScore) {
    setFormError(t('settings.confirmAboveAuto'));
    return;
  }
  if (maxAttempts < 1) {
    setFormError(t('settings.maxAttemptsMin'));
    return;
  }

  try {
    config = await api.configure({
      provider,
      modelId,
      apiKey: str('f-key'),
      baseUrl: str('f-url'),
      temperature: num('f-temp'),
      chatModelId: str('f-chat-model'),
      chatTemperature: num('f-chat-temp'),
    });
    config = await api.savePreferences({
      persona: byId<HTMLSelectElement>('f-persona').value as Persona,
      confirmScore,
      autoPassScore,
      maxAttempts,
      ttsEnabled: byId<HTMLInputElement>('f-tts-enabled').checked,
      ttsEngine: byId<HTMLSelectElement>('f-tts-engine').value as TtsEngine,
      asrEnabled: byId<HTMLInputElement>('f-asr-enabled').checked,
      asrEngine: byId<HTMLSelectElement>('f-asr-engine').value as AsrEngine,
      asrLanguage: str('f-asr-lang'),
    });
    if (!config.tts.enabled) {
      autoSpeak = false;
      localStorage.setItem('opensay.autoSpeak', '0');
    }
    closeSettings();
    renderModel();
    renderGoal();
    renderHeader();
    renderMic();
    system(t('settings.saved'));
  } catch (e) {
    setFormError(errorMessage(e));
  }
}

// --- 语音输入（Phase 2.5） --------------------------------------------------

/** 识别语种：优先 asr.language，其次跟随 app.language。 */
function asrLanguage(): string {
  const raw = config?.asr?.language ?? config?.app?.language ?? 'en';
  return raw === 'en' ? 'en-US' : raw;
}

function setMicState(next: MicState): void {
  micState = next;
  const btn = byId<HTMLButtonElement>('btn-mic');
  btn.classList.toggle('recording', next !== 'idle');
  btn.disabled = next === 'starting' || next === 'transcribing';
  // 只更新文字节点，保留挂载时插入的麦克风图标（textContent 会清掉 SVG）。
  const label = btn.querySelector('span');
  const text =
    next === 'idle'
      ? t('mic.idle')
      : next === 'starting'
        ? t('mic.preparing')
        : next === 'listening'
          ? t('mic.listening')
          : t('mic.transcribing');
  if (label) label.textContent = text;
  else btn.textContent = text;
  btn.setAttribute('aria-pressed', String(next !== 'idle'));
}

/** 根据配置决定是否显示麦克风；浏览器引擎不可用时给出明确提示。 */
function renderMic(): void {
  const btn = byId<HTMLButtonElement>('btn-mic');
  const asr = config?.asr;
  const show = desktopReady && asr?.enabled !== false;
  btn.classList.toggle('hidden', !show);
  if (!show) return;
  if (asr?.engine === 'browser') {
    browserAsr ??= createBrowserAsr();
    const supported = browserAsr.supported();
    btn.title = supported
      ? t('mic.titleBrowser')
      : t('mic.titleUnsupported');
  } else {
    btn.title = t('mic.titleHttp');
  }
  btn.setAttribute('aria-label', btn.title);
}

/** 把识别文本追加到输入框，保留已有草稿。 */
function appendTranscript(text: string): void {
  const clean = text.trim();
  if (!clean) return;
  const input = byId<HTMLTextAreaElement>('input');
  const gap = input.value.length > 0 && !input.value.endsWith(' ') ? ' ' : '';
  input.value = `${input.value}${gap}${clean}`;
  input.style.height = 'auto';
  input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
  input.focus();
  updateSendState();
}

function startBrowserMic(): void {
  browserAsr ??= createBrowserAsr();
  if (!browserAsr.supported()) {
    system(t('mic.browserUnsupported'));
    return;
  }
  setMicState('listening');
  browserAsr.start({
    lang: asrLanguage(),
    onResult: (text, isFinal) => {
      if (isFinal) appendTranscript(text);
    },
    onError: (message) => {
      setMicState('idle');
      system(message);
    },
    onEnd: () => setMicState('idle'),
  });
}

async function startHttpMic(): Promise<void> {
  setMicState('starting');
  try {
    recorder = await startRecording();
    setMicState('listening');
    announce(t('mic.recording'));
  } catch (e) {
    setMicState('idle');
    system(t('mic.recordFailed', { msg: errorMessage(e) }));
  }
}

async function finishHttpMic(): Promise<void> {
  const active = recorder;
  recorder = null;
  if (!active) return;
  setMicState('transcribing');
  try {
    const blob = await active.stop();
    if (blob.size === 0) throw new Error(t('mic.noAudio'));
    const result = await api.transcribe(await blobToBase64(blob));
    appendTranscript(result.text);
    announce(t('mic.transcribed', { text: result.text }));
  } catch (e) {
    system(t('mic.transcribeFailed', { msg: errorMessage(e) }));
  } finally {
    setMicState('idle');
  }
}

async function toggleMic(): Promise<void> {
  const asr = config?.asr;
  if (!asr || asr.enabled === false) {
    system(t('mic.disabled'));
    return;
  }
  if (micState === 'starting' || micState === 'transcribing') return;
  if (micState === 'listening') {
    if (asr.engine === 'browser') browserAsr?.stop();
    else await finishHttpMic();
    return;
  }
  if (asr.engine === 'browser') startBrowserMic();
  else await startHttpMic();
}

// --- 局域网同步（Phase 3） --------------------------------------------------

async function refreshLan(): Promise<void> {
  if (!desktopReady) {
    byId('lan-box').classList.add('hidden');
    return;
  }
  try {
    lanStatus = await api.lanStatus();
  } catch {
    lanStatus = null;
  }
  renderLan();
}

function renderLan(): void {
  const running = !!lanStatus?.running;
  byId('lan-status').textContent = running ? t('lan.running') : t('lan.offLocal');
  const state = byId('lan-state');
  state.textContent = running ? 'ON' : 'OFF';
  state.classList.toggle('on', running);
  byId('lan-detail').classList.toggle('hidden', !running);
  byId('lan-url').textContent = lanStatus?.url ?? '';
  byId('lan-code').textContent = lanStatus?.code ?? '';
  byId<HTMLButtonElement>('btn-lan-start').disabled = running;
  byId<HTMLButtonElement>('btn-lan-stop').disabled = !running;
  byId<HTMLButtonElement>('btn-lan-copy').disabled = !running;
}

async function toggleLan(start: boolean): Promise<void> {
  const note = byId('lan-note');
  try {
    lanStatus = start ? await api.lanStart() : await api.lanStop();
    renderLan();
    note.textContent = start
      ? t('lan.started')
      : t('lan.stopped');
  } catch (e) {
    note.textContent = t('lan.failed', { msg: errorMessage(e) });
  }
}

async function copyLan(): Promise<void> {
  if (!lanStatus?.running || !lanStatus.url) return;
  const text = `${lanStatus.url}/snapshot?code=${lanStatus.code ?? ''}`;
  try {
    await navigator.clipboard.writeText(text);
    byId('lan-note').textContent = t('lan.copied');
  } catch {
    byId('lan-note').textContent = t('lan.copyFailed', { url: text });
  }
}

// --- boot ------------------------------------------------------------------

function switchView(next: View): void {
  byId('messages').classList.toggle('hidden', next !== 'chat');
  byId('timeline').classList.toggle('hidden', next !== 'timeline');
  byId('tab-chat').classList.toggle('active', next === 'chat');
  byId('tab-timeline').classList.toggle('active', next === 'timeline');
  byId('tab-chat').setAttribute('aria-selected', String(next === 'chat'));
  byId('tab-timeline').setAttribute('aria-selected', String(next === 'timeline'));
  byId('nav-chat').classList.toggle('active', next === 'chat');
  byId('nav-timeline').classList.toggle('active', next === 'timeline');
  byId('nav-mistakes').classList.remove('active');
  byId('nav-progress').classList.remove('active');
  if (next === 'timeline') renderTimeline();
}

function setMode(next: Mode): void {
  mode = next;
  byId('mode-coach').classList.toggle('active', next === 'coach');
  byId('mode-free').classList.toggle('active', next === 'free');
  byId('mode-coach').setAttribute('aria-pressed', String(next === 'coach'));
  byId('mode-free').setAttribute('aria-pressed', String(next === 'free'));
  renderGoal();
  renderHeader();
}

function setCollapsed(next: boolean): void {
  collapsed = next;
  document.querySelector('.shell')?.classList.toggle('collapsed', next);
  const btn = byId('btn-collapse');
  const mark = btn.querySelector('.brand-mark');
  if (mark) mark.innerHTML = brandMark();
  btn.title = next ? t('side.expand') : t('side.collapse');
  btn.setAttribute('aria-label', btn.title);
  btn.setAttribute('aria-expanded', String(!next));
  localStorage.setItem('opensay.sidebarCollapsed', next ? '1' : '0');
}

function loadTheme(): Theme {
  const raw = localStorage.getItem(THEME_KEY);
  return raw === 'light' || raw === 'dark' || raw === 'system' ? raw : 'system';
}

function resolveTheme(): 'light' | 'dark' {
  if (theme === 'light' || theme === 'dark') return theme;
  return systemThemeQuery.matches ? 'dark' : 'light';
}

/** 主题只作用于本机界面，立即生效并持久化。 */
function applyTheme(): void {
  const resolved = resolveTheme();
  const root = document.documentElement;
  root.dataset.theme = resolved;
  root.style.colorScheme = resolved;

  const btn = document.getElementById('btn-theme');
  if (btn) {
    setIcon(btn, resolved === 'dark' ? 'moon' : 'sun');
    const suffix =
      theme === 'system'
        ? t('theme.current', { mode: resolved === 'dark' ? t('theme.dark') : t('theme.light') })
        : '';
    btn.title = t('theme.label', { label: t(`theme.${theme}`) }) + suffix;
    btn.setAttribute('aria-label', t('theme.clickToSwitch', { title: btn.title }));
  }
  const select = document.getElementById('f-theme') as HTMLSelectElement | null;
  if (select) select.value = theme;
}

function setTheme(next: Theme): void {
  theme = next;
  localStorage.setItem(THEME_KEY, next);
  applyTheme();
}

function cycleTheme(): void {
  const order: Theme[] = ['system', 'light', 'dark'];
  const index = order.indexOf(theme);
  setTheme(order[(index + 1) % order.length]);
}

function setToolsOpen(open: boolean): void {
  byId('composer-extra').classList.toggle('open', open);
  const btn = byId('btn-tools');
  btn.classList.toggle('on', open);
  btn.setAttribute('aria-expanded', String(open));
}

function showTemplates(): void {
  const bar = byId('goal-bar');
  const existing = document.querySelector('.template-row');
  if (existing) {
    existing.remove();
    return;
  }
  const row = el('div', 'template-row goal-bar');
  for (const topic of TEMPLATES) {
    const chip = el('button', 'chip', topic);
    chip.addEventListener('click', () => {
      const input = byId<HTMLTextAreaElement>('input');
      input.value = topic;
      input.focus();
      updateSendState();
    });
    row.append(chip);
  }
  bar.parentElement?.insertBefore(row, bar.nextSibling);
}

/** 切换界面语言后立即重绘所有动态区域，无需刷新页面。 */
function switchLang(lang: Lang): void {
  if (lang === getLang()) return;
  setLang(lang);
  applyI18n();
  applyTheme();
  setCollapsed(collapsed);
  renderProviderOptions();
  renderHeader();
  renderGoal();
  renderSessions();
  renderTimeline();
  renderModel();
  renderMic();
  setMicState(micState);
  renderLan();
  updateSendState();

  // 欢迎页没有历史消息，可以随语言重绘；已追加的消息保持原样。
  if (document.querySelector('.welcome')) showWelcome();
  if (!byId('progress-mask').classList.contains('hidden')) void refreshProgress();
  if (!byId('mistakes-mask').classList.contains('hidden')) void refreshMistakes();
}

async function boot(): Promise<void> {
  theme = loadTheme();
  setLang(loadLang());
  applyTheme();
  mountShell();
  applyI18n();
  applyTheme();
  sortMode = loadSortMode();
  byId<HTMLSelectElement>('session-sort').value = sortMode;
  const storedSide = localStorage.getItem('opensay.sidebarCollapsed');
  setCollapsed(storedSide === '1' || (storedSide === null && window.innerWidth < 900));
  autoSpeak = localStorage.getItem('opensay.autoSpeak') === '1';
  byId('btn-speak').classList.toggle('on', autoSpeak);
  byId('btn-speak').setAttribute('aria-pressed', String(autoSpeak));
  byId('mode-coach').setAttribute('aria-pressed', 'true');
  byId('mode-free').setAttribute('aria-pressed', 'false');

  byId('btn-collapse').addEventListener('click', () => setCollapsed(!collapsed));
  byId('btn-theme').addEventListener('click', cycleTheme);
  byId<HTMLSelectElement>('f-theme').addEventListener('change', (e) => {
    setTheme((e.target as HTMLSelectElement).value as Theme);
  });
  byId<HTMLSelectElement>('f-ui-lang').addEventListener('change', (e) => {
    switchLang((e.target as HTMLSelectElement).value as Lang);
  });
  byId('btn-tools').addEventListener('click', () => {
    setToolsOpen(!byId('composer-extra').classList.contains('open'));
  });
  systemThemeQuery.addEventListener('change', () => {
    if (theme === 'system') applyTheme();
  });
  byId('btn-send').addEventListener('click', () => void send());
  byId('btn-new').addEventListener('click', () => void newSession());

  byId<HTMLInputElement>('session-search').addEventListener('input', () => {
    window.clearTimeout(searchTimer);
    sessionLimit = 50;
    searchTimer = window.setTimeout(() => void refreshSessions(), 180);
  });
  const sortSelect = byId<HTMLSelectElement>('session-sort');
  sortSelect.addEventListener('change', () => {
    sortMode =
      sortSelect.value === 'oldest' || sortSelect.value === 'topic'
        ? sortSelect.value
        : 'recent';
    localStorage.setItem(SORT_KEY, sortMode);
    sessionLimit = 50;
    void refreshSessions();
  });

  const filterChips = Array.from(
    document.querySelectorAll<HTMLButtonElement>('.filter-chip'),
  );
  for (const chip of filterChips) {
    chip.addEventListener('click', () => {
      const next = chip.dataset.filter;
      sessionFilter =
        next === 'pinned' || next === 'low_score' || next === 'recent' ? next : 'all';
      for (const c of filterChips) {
        const active = c === chip;
        c.classList.toggle('active', active);
        c.setAttribute('aria-pressed', String(active));
      }
      sessionLimit = 50;
      void refreshSessions();
    });
  }
  document.addEventListener('click', () => {
    document.querySelectorAll('.row-menu:not(.hidden)').forEach((n) => n.classList.add('hidden'));
    document
      .querySelectorAll('.row-more[aria-expanded="true"]')
      .forEach((n) => n.setAttribute('aria-expanded', 'false'));
  });
  byId('nav-settings').addEventListener('click', openSettings);
  byId('nav-mistakes').addEventListener('click', () => void openMistakes());
  byId('btn-close-mistakes').addEventListener('click', closeMistakes);
  byId('btn-refresh-mistakes').addEventListener('click', () => void refreshMistakes());
  byId('mistakes-mask').addEventListener('click', (e) => {
    if (e.target === byId('mistakes-mask')) closeMistakes();
  });
  byId('nav-progress').addEventListener('click', () => void openProgress());
  byId('btn-close-progress').addEventListener('click', closeProgress);
  byId('btn-refresh-progress').addEventListener('click', () => void refreshProgress());
  byId('btn-backup').addEventListener('click', () => void backupAllSessions());
  byId('progress-mask').addEventListener('click', (e) => {
    if (e.target === byId('progress-mask')) closeProgress();
  });
  // 切换供应商时清空端点与密钥输入，避免旧值被误当成新供应商的配置。
  byId<HTMLSelectElement>('f-provider').addEventListener('change', (e) => {
    const id = (e.target as HTMLSelectElement).value as ProviderId;
    const spec = PROVIDERS.find((p) => p.id === id);
    const url = byId<HTMLInputElement>('f-url');
    const key = byId<HTMLInputElement>('f-key');
    url.value = spec?.baseUrl ?? '';
    url.placeholder = spec?.baseUrl ?? 'https://…/v1';
    key.value = '';
    key.placeholder = spec?.needsKey === false ? t('settings.noKey') : 'sk-…';
    setFormError('');
  });
  byId('btn-close-settings').addEventListener('click', closeSettings);
  byId('btn-cancel-settings').addEventListener('click', closeSettings);
  byId('btn-save-settings').addEventListener('click', () => void saveSettings());
  byId('settings-mask').addEventListener('click', (e) => {
    if (e.target === byId('settings-mask')) closeSettings();
  });

  byId('tab-chat').addEventListener('click', () => switchView('chat'));
  byId('tab-timeline').addEventListener('click', () => switchView('timeline'));
  byId('nav-chat').addEventListener('click', () => switchView('chat'));
  byId('nav-timeline').addEventListener('click', () => switchView('timeline'));
  byId('mode-coach').addEventListener('click', () => setMode('coach'));
  byId('mode-free').addEventListener('click', () => setMode('free'));
  byId('btn-templates').addEventListener('click', showTemplates);
  byId('btn-mic').addEventListener('click', () => void toggleMic());
  byId('btn-lan-start').addEventListener('click', () => void toggleLan(true));
  byId('btn-lan-stop').addEventListener('click', () => void toggleLan(false));
  byId('btn-lan-copy').addEventListener('click', () => void copyLan());
  byId('btn-speak').addEventListener('click', () => {
    autoSpeak = !autoSpeak;
    byId('btn-speak').classList.toggle('on', autoSpeak);
    byId('btn-speak').setAttribute('aria-pressed', String(autoSpeak));
    localStorage.setItem('opensay.autoSpeak', autoSpeak ? '1' : '0');
  });

  const input = byId<HTMLTextAreaElement>('input');
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      void send();
    }
  });
  input.addEventListener('input', () => {
    input.style.height = 'auto';
    input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
    updateSendState();
  });

  document.addEventListener('keydown', (e) => {
    const mask = byId('settings-mask');
    const settingsOpen = !mask.classList.contains('hidden');
    const mistakesOpen = !byId('mistakes-mask').classList.contains('hidden');
    const progressOpen = !byId('progress-mask').classList.contains('hidden');
    if (progressOpen && e.key === 'Escape') {
      closeProgress();
      return;
    }
    if (mistakesOpen && e.key === 'Escape') {
      closeMistakes();
      return;
    }
    if (settingsOpen && e.key === 'Escape') {
      closeSettings();
      return;
    }
    if (settingsOpen && e.key === 'Tab') {
      const nodes = Array.from(
        mask.querySelectorAll<HTMLElement>('select, input, button'),
      ).filter((node) => !node.hasAttribute('disabled') && node.offsetParent !== null);
      const first = nodes[0];
      const last = nodes[nodes.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last?.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first?.focus();
      }
    }
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 't') {
      e.preventDefault();
      void newSession();
    }
  });

  if (desktopReady) {
    const tts = createBrowserTts();
    void onToken((delta) => {
      if (streamTarget) {
        if (streamTarget.classList.contains('typing')) {
          streamTarget.classList.remove('typing');
          streamTarget.replaceChildren();
        }
        streamTarget.textContent = (streamTarget.textContent ?? '') + delta;
        scrollBottom();
      }
    });
    void onTts((req) => tts.speak(req));
  }

  showWelcome();
  renderHeader();
  renderGoal();

  if (!desktopReady) {
    renderModel();
    renderMic();
    return;
  }

  try {
    config = await api.config();
    renderModel();
    renderGoal();
    renderMic();
  } catch (e) {
    renderModel();
    renderMic();
    system(t('app.configLoadFailed', { msg: errorMessage(e) }));
  }

  const warnings = await api.startupWarnings().catch(() => [] as string[]);
  const banner = byId('startup-banner');
  banner.replaceChildren(...warnings.map((warning) => el('div', 'startup-warning', warning)));
  banner.classList.toggle('hidden', warnings.length === 0);

  try {
    await refreshSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }

  const activeId = localStorage.getItem(ACTIVE_KEY);
  const active = sessions.find((s) => s.id === activeId);
  if (active) {
    await openSession(active);
  } else {
    try {
      snapshot = await api.snapshot();
      renderHeader();
      renderTimeline();
    } catch {
      snapshot = null;
    }
  }
  renderHeader();
  renderGoal();
  updateSendState();
  input.focus();
}

void boot();
