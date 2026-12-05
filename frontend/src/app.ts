/**
 * OpenSay 桌面聊天界面。
 *
 * 布局参考 Agnes Code：左侧分组导航 + 中间对话流 + 底部输入区，
 * 顶部可切「对话 / 轨迹」两个视图。
 * 业务规则不在这里：打分/判定/落库全在 Rust core，UI 只负责呈现与调用命令。
 */
import { createBrowserAsr } from './asr/browser';
import { blobToBase64, startRecording, type Recorder } from './asr/recorder';
import { ApiError, api, desktopReady, onToken, onTts } from './bridge';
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
  label: string;
  baseUrl?: string;
  needsKey: boolean;
}> = [
  { id: 'ollama', label: 'Ollama（本地）', baseUrl: 'http://127.0.0.1:11434/v1', needsKey: false },
  { id: 'deepseek', label: 'DeepSeek', baseUrl: 'https://api.deepseek.com/v1', needsKey: true },
  { id: 'openai', label: 'OpenAI', baseUrl: 'https://api.openai.com/v1', needsKey: true },
  { id: 'azure', label: 'Azure OpenAI', needsKey: true },
  { id: 'moonshot', label: 'Moonshot（Kimi）', baseUrl: 'https://api.moonshot.cn/v1', needsKey: true },
  { id: 'zhipu', label: '智谱 GLM', baseUrl: 'https://open.bigmodel.cn/api/paas/v4', needsKey: true },
  {
    id: 'dashscope',
    label: '百炼（Qwen）',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    needsKey: true,
  },
  { id: 'custom', label: '自定义端点', needsKey: false },
];

const STATE_LABEL: Record<string, string> = {
  idle: '待作答',
  awaiting_score: '评分中',
  needs_correction: '待修改',
  turn_complete: '本轮完成',
};

const VERDICT_LABEL: Record<string, { text: string; tone: string }> = {
  auto_passed: { text: '自动放行', tone: 'good' },
  confirmed: { text: '达标确认', tone: 'warn' },
  needs_correction: { text: '需要修改', tone: 'bad' },
};

const ACTION_LABEL: Record<string, string> = {
  submit: '提交回答',
  score: '模型打分',
  next_turn: '进入下一轮',
  reset: '重新开始',
  restore: '恢复会话',
  start: '开始会话',
};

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
const THEME_LABEL: Record<Theme, string> = {
  system: '跟随系统',
  light: '浅色',
  dark: '深色',
};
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

function clock(): string {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

// --- shell -----------------------------------------------------------------

function mountShell(): void {
  byId('app').innerHTML = `
    <div class="shell">
      <aside class="sidebar">
        <div class="side-brand">
          <span class="brand-mark">开</span>
          <span class="brand-name">OpenSay</span>
          <span class="brand-ver">v0.3.0</span>
          <div class="side-icons">
            <button class="side-btn" id="btn-collapse" title="收起侧栏" aria-label="收起侧栏" aria-expanded="true">▤</button>
          </div>
        </div>

        <button class="new-chat" id="btn-new" title="新对话 ⌘T" aria-label="新对话"><span class="new-label">✦ 新对话</span><span class="kbd">⌘T</span></button>

        <nav class="side-nav">
          <button class="nav-item active" id="nav-chat" title="对话记录" aria-label="对话记录"><span class="nav-icon">◈</span><span class="nav-label">对话记录</span></button>
          <button class="nav-item" id="nav-timeline" title="练习轨迹" aria-label="练习轨迹"><span class="nav-icon">⎔</span><span class="nav-label">练习轨迹</span></button>
          <button class="nav-item" id="nav-mistakes" title="错题本" aria-label="错题本"><span class="nav-icon">◇</span><span class="nav-label">错题本</span></button>
          <button class="nav-item" id="nav-progress" title="长期进步" aria-label="长期进步"><span class="nav-icon">↗</span><span class="nav-label">长期进步</span></button>
          <button class="nav-item" id="nav-settings" title="设置" aria-label="设置"><span class="nav-icon">⚙</span><span class="nav-label">设置</span></button>
        </nav>

        <div class="side-tools">
          <input id="session-search" type="search" placeholder="搜索会话…" aria-label="搜索会话" autocomplete="off" />
          <select id="session-sort" aria-label="会话排序">
            <option value="recent">最近</option>
            <option value="oldest">最早</option>
            <option value="topic">名称</option>
          </select>
        </div>

        <div class="session-filters" role="group" aria-label="会话筛选">
          <button class="filter-chip active" type="button" data-filter="all" aria-pressed="true">全部</button>
          <button class="filter-chip" type="button" data-filter="pinned" aria-pressed="false">置顶</button>
          <button class="filter-chip" type="button" data-filter="low_score" aria-pressed="false">有低分</button>
          <button class="filter-chip" type="button" data-filter="recent" aria-pressed="false">最近7天</button>
        </div>

        <div class="side-scroll" id="session-list"></div>

        <div class="side-foot">
          <div class="avatar-me">练</div>
          <div class="me-info">
            <div class="me-name">练习者</div>
            <div class="me-sub" id="privacy-note">本地运行 · 数据不出本机</div>
          </div>
          <button class="side-btn" id="btn-settings-foot" title="设置" aria-label="设置">⚙</button>
        </div>
      </aside>

      <main class="main">
        <header class="topbar">
          <div class="top-title">
            <h1 id="topic-title">新的练习</h1>
            <div class="top-sub" id="topic-sub">设定一个话题，开始开口练习</div>
          </div>
          <div class="viewtabs" role="tablist" aria-label="视图切换">
            <button class="viewtab active" id="tab-chat" role="tab" aria-selected="true">对话</button>
            <button class="viewtab" id="tab-timeline" role="tab" aria-selected="false">轨迹</button>
          </div>
          <button class="theme-btn" id="btn-theme" type="button" title="主题：跟随系统" aria-label="切换主题">◐</button>
          <span class="pill" id="state-pill" aria-live="polite">就绪</span>
        </header>

        <div class="startup-banner hidden" id="startup-banner" role="alert"></div>
        <div class="messages" id="messages"></div>
        <div class="timeline hidden" id="timeline"></div>

        <div class="composer-wrap">
          <div class="goal-bar" id="goal-bar"></div>
          <div class="composer">
            <textarea id="input" rows="1" placeholder="输入练习话题…"></textarea>
            <div class="composer-tools">
              <button class="tool-btn tools-toggle" id="btn-tools" title="更多工具" aria-label="更多工具" aria-expanded="false">⋯</button>
              <div class="composer-extra" id="composer-extra">
                <button class="tool-btn" id="btn-templates">＋ 模板</button>
                <button class="tool-btn hidden" id="btn-mic" title="语音输入" aria-label="语音输入" aria-pressed="false">🎙 语音</button>
                <button class="tool-btn" id="btn-speak" title="自动朗读老师反馈">🔊 朗读</button>
                <span class="model-chip" id="model-chip">模型加载中…</span>
              </div>
              <div class="mode-switch">
                <button id="mode-coach" class="active">陪练</button>
                <button id="mode-free">自由对话</button>
              </div>
              <button class="send" id="btn-send" title="发送 (Enter)" aria-label="发送回答">↑</button>
            </div>
          </div>
        </div>
      </main>
    </div>

    <div class="modal-mask hidden" id="settings-mask">
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="settings-title">
        <div class="modal-head">
          <h2 id="settings-title">设置</h2>
          <button class="icon-btn" id="btn-close-settings" aria-label="关闭设置">✕</button>
        </div>
        <div class="modal-body">
          <div class="form-error hidden" id="f-error" role="alert"></div>
          <div class="modal-divider">外观</div>
          <label>主题
            <select id="f-theme">
              <option value="system">跟随系统</option>
              <option value="light">浅色</option>
              <option value="dark">深色</option>
            </select>
          </label>
          <div class="form-note">主题只影响本机桌面界面，不写入共享配置。</div>
          <div class="modal-divider">模型</div>
          <label>供应商<select id="f-provider"></select></label>
          <div class="form-note">切换供应商会清空端点与 API Key，避免把上一家的密钥带到新供应商。</div>
          <label>打分模型 ID<input id="f-model" placeholder="deepseek-chat" /></label>
          <label>API Key（同一供应商留空不修改）<input id="f-key" type="password" placeholder="sk-…" /></label>
          <label>base_url（custom / azure 必填）<input id="f-url" placeholder="http://127.0.0.1:11434/v1" /></label>
          <label>打分温度<input id="f-temp" type="number" step="0.1" min="0" max="2" placeholder="0.3" /></label>
          <div class="modal-divider">对话模型（可选，留空则沿用打分模型）</div>
          <label>对话模型 ID<input id="f-chat-model" placeholder="gpt-4o-mini" /></label>
          <label>对话温度<input id="f-chat-temp" type="number" step="0.1" min="0" max="2" placeholder="0.7" /></label>
          <div class="modal-divider">练习与语音</div>
          <label>老师风格
            <select id="f-persona">
              <option value="encouraging">鼓励型</option>
              <option value="strict">严谨型</option>
            </select>
          </label>
          <label>达标线（0-100）<input id="f-confirm" type="number" min="0" max="100" step="1" /></label>
          <label>自动放行线（0-100）<input id="f-auto" type="number" min="0" max="100" step="1" /></label>
          <label>每轮最多提交次数<input id="f-max" type="number" min="1" max="10" step="1" /></label>
          <label class="check-row"><input id="f-tts-enabled" type="checkbox" /> 启用语音朗读（关闭后隐藏朗读入口）</label>
          <label>朗读引擎
            <select id="f-tts-engine">
              <option value="browser">浏览器 / 系统语音</option>
              <option value="openai">OpenAI TTS</option>
              <option value="azure">Azure TTS</option>
            </select>
          </label>
          <label class="check-row"><input id="f-asr-enabled" type="checkbox" /> 启用语音输入</label>
          <label>识别引擎
            <select id="f-asr-engine">
              <option value="browser">浏览器识别</option>
              <option value="http">HTTP 端点</option>
              <option value="custom">自定义</option>
            </select>
          </label>
          <label>识别语言
            <select id="f-asr-lang">
              <option value="">跟随应用</option>
              <option value="en-US">en-US</option>
              <option value="en-GB">en-GB</option>
              <option value="en">en</option>
            </select>
          </label>
          <div class="form-note">阈值与语音会写入共享配置，CLI 立即生效；语音服务地址仍在配置文件中维护。</div>
          <div class="modal-divider">局域网同步（只读，默认关闭）</div>
          <div class="lan-box" id="lan-box">
            <div class="lan-head">
              <span id="lan-status">未开启</span>
              <span class="lan-state" id="lan-state">OFF</span>
            </div>
            <div class="lan-detail hidden" id="lan-detail">
              <div class="lan-row"><span class="lan-label">地址</span><code id="lan-url"></code></div>
              <div class="lan-row"><span class="lan-label">配对码</span><code id="lan-code"></code></div>
            </div>
            <div class="lan-actions">
              <button class="ghost-btn" id="btn-lan-start" type="button">开启</button>
              <button class="ghost-btn" id="btn-lan-stop" type="button" disabled>关闭</button>
              <button class="ghost-btn" id="btn-lan-copy" type="button" disabled>复制地址</button>
            </div>
            <div class="form-note" id="lan-note">iOS 端需同时填写地址与配对码；只返回剔除密钥后的配置。</div>
          </div>
          <div class="form-note">API Key 加密保存到本地配置，不明文落盘；配置与 CLI 共用同一份文件。</div>
        </div>
        <div class="modal-foot">
          <button class="ghost-btn" id="btn-cancel-settings">取消</button>
          <button class="primary-btn" id="btn-save-settings">保存</button>
        </div>
      </div>
    </div>
    <div class="modal-mask hidden" id="mistakes-mask">
      <div class="modal modal-wide" role="dialog" aria-modal="true" aria-labelledby="mistakes-title">
        <div class="modal-head">
          <h2 id="mistakes-title">错题本</h2>
          <button class="icon-btn" id="btn-close-mistakes" aria-label="关闭错题本">✕</button>
        </div>
        <div class="modal-body mistakes-body" id="mistakes-list"></div>
        <div class="modal-foot">
          <span class="form-note" id="mistakes-note"></span>
          <button class="ghost-btn" id="btn-refresh-mistakes">刷新</button>
        </div>
      </div>
    </div>
    <div class="modal-mask hidden" id="progress-mask">
      <div class="modal modal-wide" role="dialog" aria-modal="true" aria-labelledby="progress-title">
        <div class="modal-head">
          <h2 id="progress-title">长期进步</h2>
          <button class="icon-btn" id="btn-close-progress" aria-label="关闭长期进步">✕</button>
        </div>
        <div class="modal-body progress-body" id="progress-body"></div>
        <div class="modal-foot">
          <span class="form-note" id="progress-note"></span>
          <button class="ghost-btn" id="btn-backup" type="button">备份全部会话</button>
          <button class="ghost-btn" id="btn-refresh-progress" type="button">刷新</button>
        </div>
      </div>
    </div>
    <div class="sr-only" id="live" aria-live="polite" aria-atomic="true"></div>
  `;

  const select = byId<HTMLSelectElement>('f-provider');
  for (const p of PROVIDERS) {
    const opt = el('option', undefined, p.label);
    opt.value = p.id;
    select.append(opt);
  }
}

// --- rendering -------------------------------------------------------------

function dayLabel(ts: number): string {
  const d = new Date(ts);
  const now = new Date();
  const sameDay = (a: Date, b: Date): boolean =>
    a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
  const yesterday = new Date(now.getTime() - 86400000);
  if (sameDay(d, now)) return '今天';
  if (sameDay(d, yesterday)) return '昨天';
  return `${d.getMonth() + 1}月${d.getDate()}日`;
}

function renderSessions(): void {
  const list = byId('session-list');
  list.replaceChildren();
  const query =
    (document.getElementById('session-search') as HTMLInputElement | null)?.value.trim() ?? '';
  if (sessions.length === 0) {
    const empty = query
      ? `没有匹配「${query}」的会话`
      : sessionFilter !== 'all'
        ? '没有符合筛选条件的会话'
        : '还没有练习记录';
    list.append(el('div', 'side-empty', empty));
    return;
  }

  // 后端已把置顶排在最前；这里单独成组，避免按日期分组把它们拆散。
  const pinned = sessions.filter((s) => s.pinned);
  const rest = sessions.filter((s) => !s.pinned);
  if (pinned.length > 0) {
    const head = el('div', 'group-label pinned-label');
    head.append(el('span', 'caret', '▾'));
    head.append(el('span', undefined, '置顶'));
    list.append(head);
    for (const s of pinned) list.append(sessionRow(s));
  }

  let group = '';
  for (const s of rest) {
    const label = dayLabel(s.started_at);
    if (label !== group) {
      group = label;
      const head = el('div', 'group-label');
      head.append(el('span', 'caret', '▾'));
      head.append(el('span', undefined, label));
      list.append(head);
    }
    list.append(sessionRow(s));
  }

  if (sessions.length >= sessionLimit) {
    const more = el('button', 'side-more', `加载更多（已显示 ${sessions.length} 条）`);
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

/** 每行的「⋯」操作菜单：重命名 / 导出 / 删除。 */
function sessionActions(s: Session): HTMLElement {
  const wrap = el('div', 'row-actions');
  const more = el('button', 'row-more', '⋯');
  more.type = 'button';
  more.title = '会话操作';
  more.setAttribute('aria-label', `会话操作：${s.topic}`);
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

  menu.append(item(s.pinned ? '取消置顶' : '置顶', () => void togglePin(s)));
  menu.append(item('重命名', () => startRename(s)));
  menu.append(item('导出 Markdown', () => void exportSession(s, 'markdown')));
  menu.append(item('导出 JSON', () => void exportSession(s, 'json')));
  menu.append(item('删除', () => void removeSession(s), true));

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
    system(`会话列表加载失败：${errorMessage(e)}`);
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
  input.setAttribute('aria-label', '会话标题');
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
      announce(`已重命名为「${updated.topic}」`);
    } catch (e) {
      system(`重命名失败：${errorMessage(e)}`);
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
    system(`导出失败：${errorMessage(e)}`);
    return;
  }
  const type = format === 'json' ? 'application/json;charset=utf-8' : 'text/markdown;charset=utf-8';
  try {
    downloadFile(data.filename, data.content, type);
    announce(`已导出「${s.topic}」`);
  } catch {
    try {
      await navigator.clipboard.writeText(data.content);
      system('无法自动下载，会话内容已复制到剪贴板。');
    } catch (e) {
      system(`导出失败：${errorMessage(e)}`);
    }
  }
}

async function removeSession(s: Session): Promise<void> {
  if (!window.confirm(`删除会话「${s.topic}」？此操作不可恢复。`)) return;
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
    announce(`已删除会话「${s.topic}」`);
  } catch (e) {
    system(`删除失败：${errorMessage(e)}`);
  }
}

async function togglePin(s: Session): Promise<void> {
  const next = !s.pinned;
  try {
    await api.setSessionPinned(s.id, next);
    await refreshSessions();
    announce(next ? `已置顶「${s.topic}」` : `已取消置顶「${s.topic}」`);
  } catch (e) {
    system(`置顶失败：${errorMessage(e)}`);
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
  byId('topic-title').textContent = session?.topic ?? '新的练习';
  const sub = byId('topic-sub');
  sub.replaceChildren();

  const parts: string[] = [];
  if (session) {
    parts.push(`第 ${snapshot?.round ?? 1} 轮`);
    const prompt = snapshot?.prompt.trim() || session.topic.trim();
    if (prompt && prompt !== session.topic) parts.push(`当前问题：${prompt}`);
    parts.push(`达标线 ${thresholds().confirm} 分`);
    if (mode === 'free') parts.push('自由对话');
  }
  parts.forEach((text, i) => {
    if (i > 0) sub.append(el('span', 'sep', '·'));
    sub.append(el('span', undefined, text));
  });
  if (parts.length === 0) sub.append(el('span', undefined, '设定一个话题，开始开口练习'));

  const pill = byId('state-pill');
  pill.textContent = busy
    ? '处理中…'
    : (!session ? '就绪' : (STATE_LABEL[snapshot?.state ?? 'idle'] ?? snapshot?.state ?? '就绪'));
  pill.classList.toggle('busy', busy);
  pill.classList.toggle('good', !busy && snapshot?.state === 'turn_complete');

  const input = byId<HTMLTextAreaElement>('input');
  input.placeholder = session
    ? '用英文写出你的回答…'
    : mode === 'free'
      ? '输入任意英文，开始自由对话…'
      : '输入练习话题，例如 Describe your weekend';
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
  const dimsText = dims.map((d) => d.name).join(' / ') || '语法 / 用词地道性 / 句式多样性 / 连贯性';

  if (!session) {
    bar.append(el('span', undefined, '选定话题后开始练习'));
    bar.append(el('span', 'sep goal-dim-sep', '·'));
    bar.append(el('span', 'goal-dims', `评分维度 ${dimsText}`));
    return;
  }

  if (mode === 'free') {
    bar.append(el('span', undefined, '自由对话'));
    bar.append(el('span', 'sep', '·'));
    bar.append(el('span', undefined, '不打分，只做语言交换'));
    return;
  }
  const t = thresholds();
  bar.append(el('span', undefined, '本轮目标'));
  bar.append(el('b', undefined, '用英文作答'));
  bar.append(el('span', 'sep', '·'));
  bar.append(el('b', undefined, `≥ ${t.confirm} 分通过`));
  bar.append(el('span', 'sep goal-dim-sep', '·'));
  bar.append(el('span', 'goal-dims', `评分维度 ${dimsText}`));
  if (snapshot && snapshot.attempts > 0) {
    bar.append(el('span', 'sep', '·'));
    bar.append(el('span', undefined, `已尝试 ${snapshot.attempts}/${t.max}`));
  }
}

function renderModel(): void {
  const chip = byId('model-chip');
  if (!config) {
    chip.textContent = desktopReady ? '配置未加载' : '浏览器预览 · 未连接桌面运行时';
    return;
  }
  const provider = config.model.provider ?? 'custom';
  chip.textContent = `${provider} · ${config.model.model_id}`;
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
    note.textContent = '本地运行 · 数据不出本机';
    return;
  }
  const provider = config.model.provider ?? 'custom';
  const base = config.model.base_url ?? '';
  const local =
    provider === 'ollama' ||
    /(^|\/\/)(127\.0\.0\.1|localhost|\[::1\])(:|\/|$)/.test(base);
  note.textContent = local ? '本地运行 · 数据不出本机' : '云端模型 · 内容会离开本机';
  note.title = local ? '' : `请求将发送至 ${provider} 配置的端点`;
}

function renderTimeline(): void {
  const box = byId('timeline');
  box.replaceChildren();
  const rows = snapshot?.history ?? [];
  if (rows.length === 0) {
    box.append(el('div', 'tl-empty', '还没有练习记录。开始一轮对话后，这里会记录每一步的状态与得分。'));
    return;
  }
  const head = el('div', 'tl-head');
  for (const label of ['序号', '动作', '状态', '得分']) head.append(el('div', undefined, label));
  box.append(head);

  for (const r of rows) {
    const row = el('div', 'tl-row');
    row.append(el('div', 'tl-seq', `#${r.seq}`));
    row.append(el('div', 'tl-note', r.note || ACTION_LABEL[r.action] || r.action));
    row.append(el('div', 'tl-state', STATE_LABEL[r.to] ?? r.to));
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
  const t = thresholds();
  const card = el('div', 'score-card');
  const gap = report.total - t.confirm;
  card.append(
    el(
      'div',
      'score-detail-meta',
      gap >= 0
        ? `高于达标线 ${gap} 分 · ${report.dimensions.length} 个维度`
        : `距达标线还差 ${-gap} 分 · ${report.dimensions.length} 个维度`,
    ),
  );

  const grid = el('div', 'score-grid');
  for (const d of report.dimensions) {
    const cell = el('div', 'dim');
    const top = el('div', 'dim-top');
    const nameWrap = el('span');
    nameWrap.append(el('span', 'dim-name', d.name));
    nameWrap.append(el('span', 'dim-weight', `×${d.weight.toFixed(2)}`));
    top.append(nameWrap);
    const sc = el('span', 'dim-score', String(d.score));
    sc.style.color = d.score >= t.confirm ? 'var(--good)' : d.score >= t.confirm - 10 ? 'var(--warn)' : 'var(--bad)';
    top.append(sc);
    cell.append(top);

    const track = el('div', 'dim-track');
    const fill = el('div', 'dim-fill');
    if (d.score < t.confirm - 10) fill.classList.add('bad');
    else if (d.score < t.confirm) fill.classList.add('warn');
    fill.style.width = `${Math.max(0, Math.min(100, d.score))}%`;
    track.append(fill);
    cell.append(track);

    if (d.comment) cell.append(el('div', 'dim-comment', d.comment));
    grid.append(cell);
  }
  card.append(grid);

  if (report.comments.length) {
    const notes = el('div', 'score-notes');
    notes.append(el('div', 'score-notes-title', '改进建议'));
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
  const t = thresholds();
  const verdict = verdictOf(report, {
    confirm_score: t.confirm,
    auto_pass_score: t.auto,
    max_attempts: t.max,
  });
  const v = opts.released ? { text: '未达标放行', tone: 'warn' } : VERDICT_LABEL[verdict];

  const wrap = el('div', 'answer-score');
  const btn = el('button', 'score-pill');
  btn.type = 'button';
  btn.setAttribute('aria-expanded', 'false');
  btn.append(el('span', 'score-pill-total', String(report.total)));
  btn.append(el('span', 'score-pill-unit', '/100'));
  btn.append(el('span', `score-pill-verdict ${v.tone}`, v.text));
  if (opts.attempt && opts.attempt > 1) {
    btn.append(el('span', 'score-pill-attempt', `第 ${opts.attempt} 次`));
  }
  btn.append(el('span', 'score-pill-label', '点评'));
  btn.append(el('span', 'score-pill-chevron', '⌄'));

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
  if (role === 'coach') row.append(el('div', 'avatar-coach', '开'));

  const body = el('div', 'msg-body');
  const bubble = el('div', 'bubble', text);
  body.append(bubble);
  row.append(body);

  if (role === 'coach') {
    const actions = el('div', 'msg-actions');
    const copy = el('button', 'act-btn', '⧉ 复制');
    copy.addEventListener('click', () => {
      void navigator.clipboard?.writeText(text);
    });
    actions.append(copy);
    if (text.trim()) {
      const speak = el('button', 'act-btn', '🔊 朗读');
      speak.addEventListener('click', () => {
        void api.speak(text).catch((e: unknown) => system(`朗读失败：${errorMessage(e)}`));
      });
      actions.append(speak);
    }
    actions.append(el('span', 'act-time', clock()));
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
  const wrap = el('div', 'welcome');
  wrap.append(el('div', 'welcome-mark', '开'));
  wrap.append(el('h2', undefined, '今天想练什么？'));
  wrap.append(
    el('p', undefined, '设定一个话题，用英文作答。我会从语法、用词地道性、句式多样性和连贯性四个维度打分，并给出像老师一样的反馈。'),
  );
  const dims = el('div', 'welcome-dims');
  const names = config?.correction?.rubric.dimensions.map((d) => d.name) ?? [
    '语法',
    '用词地道性',
    '句式多样性',
    '连贯性',
  ];
  for (const n of names) dims.append(el('span', undefined, n));
  wrap.append(dims);

  const chips = el('div', 'chips');
  for (const topic of TEMPLATES.slice(0, 3)) {
    const chip = el('button', 'chip', topic);
    chip.addEventListener('click', () => {
      byId<HTMLTextAreaElement>('input').value = topic;
      byId<HTMLTextAreaElement>('input').focus();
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
  row.append(el('div', 'avatar-coach', '开'));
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
  card.append(el('div', 'error-title', `⚠ ${title}`));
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
  announce(`${title}：${message}`);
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
    const bubble = addMessage('user', '历史评分记录（回答不可用）');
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
    box.append(el('div', 'restore-empty', '这个会话还没有消息记录，直接开始作答吧。'));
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
        const bubble = addMessage('user', '上一轮回答（历史不可用）');
        attachScore(bubble.closest<HTMLElement>('.msg'), snapshot.last_report);
      }
    }

    renderSessions();
    renderHeader();
    renderGoal();
    renderTimeline();
    system(`已恢复会话「${s.topic}」，第 ${snapshot.round} 轮`);
  } catch (e) {
    system(`恢复会话失败：${errorMessage(e)}`);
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
  fillTyping(target, '老师正在回复…');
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
    system('已重新开始本轮，请重新作答。');
    renderHeader();
    renderGoal();
    renderTimeline();
  } catch (e) {
    showError('重新开始失败', errorMessage(e), [{ label: '打开设置', onClick: openSettings }]);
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
    system('本轮完成，已进入下一轮。');
    renderHeader();
    renderGoal();
    renderTimeline();
  } catch (e) {
    showError('进入下一轮失败', errorMessage(e), [
      { label: '重试', onClick: () => void continueTurn() },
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
    showError('对话失败', errorMessage(e), [
      {
        label: '重试',
        onClick: () => {
          clearError();
          void runFreeChat(text, { appendUser: false });
        },
      },
      { label: '打开设置', onClick: openSettings },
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
  const thinking = showThinking('正在评分…');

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
        label: '重试评分',
        onClick: () => {
          clearError();
          void runScore(text, { appendUser: false });
        },
      });
    }
    actions.push({ label: '重新开始本轮', onClick: () => void restartRound(text) });
    actions.push({ label: '打开设置', onClick: openSettings });
    showError('评分失败', errorMessage(e), actions);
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
      ? `评分完成：${total} 分，${released ? '未达标放行' : STATE_LABEL[scored.state] ?? scored.state}`
      : `评分完成：${STATE_LABEL[scored.state] ?? scored.state}`,
  );

  if (scored.state === 'turn_complete') {
    try {
      const reply = await streamCoachReply(
        scored.last_report ? coachFeedbackPrompt(topic, text, scored.last_report) : `当前问题：${topic}\n我的回答：${text}`,
      );
      const nextPrompt = followUpQuestion(reply) ?? session.topic;
      snapshot = await api.nextTurn(nextPrompt);
      system(released ? '已达最大修改次数，本轮按最佳努力放行，已进入下一轮。' : '本轮完成，已进入下一轮。');
      renderHeader();
      renderGoal();
      renderTimeline();
    } catch (e) {
      showError('评分已完成，但收尾失败', errorMessage(e), [
        { label: '继续下一轮', onClick: () => void continueTurn() },
      ]);
    }
  } else if (scored.state === 'needs_correction') {
    system(`还需要修改（${scored.attempts}/${scored.max_attempts} 次），请改进后重新发送。`);
  }

  try {
    await refreshSessions();
  } catch (e) {
    system(`会话列表加载失败：${errorMessage(e)}`);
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
      const intro = `话题已设定：「${text}」。\n请用英文回答，我会从语法、用词地道性、句式多样性和连贯性四个维度打分。`;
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
      announce(`会话已开始：${text}`);
    } catch (e) {
      input.value = text;
      updateSendState();
      showError('创建会话失败', errorMessage(e), [{ label: '打开设置', onClick: openSettings }]);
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
    const created = await api.startSession('自由对话');
    session = created;
    lastAnswerRow = null;
    localStorage.setItem(ACTIVE_KEY, created.id);
    snapshot = await api.snapshot();
    chatHistory = [];
    system('已开始自由对话；这里不打分，切回「陪练」才会进入评分流程。');
    await refreshSessions();
    renderHeader();
    renderGoal();
  } catch (e) {
    byId<HTMLTextAreaElement>('input').value = first;
    showError('创建自由对话失败', errorMessage(e), [{ label: '打开设置', onClick: openSettings }]);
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
  list.replaceChildren(el('div', 'side-empty', '加载中…'));
  const below = config?.correction?.thresholds?.confirm_score ?? 85;
  try {
    const items = await api.listMistakes(below, mistakeLimit);
    list.replaceChildren();
    if (items.length === 0) {
      list.append(el('div', 'side-empty', `暂无低于 ${below} 分的练习记录`));
      byId('mistakes-note').textContent = '';
      return;
    }
    byId('mistakes-note').textContent = `已显示 ${items.length} 条 · 低于 ${below} 分`;
    for (const item of items) list.append(mistakeRow(item));
    if (items.length >= mistakeLimit) {
      const more = el('button', 'ghost-btn mistakes-more', '加载更多');
      more.type = 'button';
      more.addEventListener('click', () => {
        mistakeLimit += 30;
        void refreshMistakes();
      });
      list.append(more);
    }
  } catch (e) {
    list.replaceChildren(el('div', 'side-empty', `加载失败：${errorMessage(e)}`));
  }
}

function mistakeRow(item: MistakeItem): HTMLElement {
  const row = el('button', 'mistake-row');
  row.type = 'button';
  const head = el('div', 'mistake-head');
  head.append(el('span', 'mistake-topic', item.topic));
  head.append(el('span', 'mistake-score', item.score ? `${item.score.total} 分` : '未打分'));
  const verdict = item.score
    ? (VERDICT_LABEL[item.score.verdict]?.text ?? item.score.verdict)
    : '未打分';
  row.append(
    head,
    el(
      'div',
      'mistake-meta',
      `第 ${item.turn.ordinal} 轮 · ${STATE_LABEL[item.turn.state] ?? item.turn.state} · ${verdict}`,
    ),
  );
  row.addEventListener('click', async () => {
    try {
      const s = await api.getSession(item.turn.session_id);
      closeMistakes();
      await openSession(s);
      system(`来自错题本：${item.topic} · 第 ${item.turn.ordinal} 轮`);
    } catch (e) {
      showError('打开会话失败', errorMessage(e));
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
      label: `${date.getMonth() + 1}月${date.getDate()}日`,
      short: `${date.getMonth() + 1}/${date.getDate()}`,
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
  body.replaceChildren(el('div', 'side-empty', '加载中…'));
  try {
    const data = await api.progressOverview(200);
    body.replaceChildren();
    if (data.scores.length === 0) {
      body.append(el('div', 'side-empty', '还没有可用于统计的打分记录'));
      byId('progress-note').textContent = '';
      return;
    }

    const confirm = config?.correction?.thresholds?.confirm_score ?? 85;
    const average = data.scores.reduce((sum, s) => sum + s.total, 0) / data.scores.length;
    const best = Math.max(...data.scores.map((s) => s.total));
    const passed = data.scores.filter((s) => s.total >= confirm).length;

    const stats = el('div', 'progress-stats');
    stats.append(
      progressStat('练习会话', String(data.sessions)),
      progressStat('打分次数', String(data.scores.length)),
      progressStat('平均分', average.toFixed(1)),
      progressStat('最高分', String(best)),
      progressStat('达标率', `${Math.round((passed / data.scores.length) * 100)}%`, `≥ ${confirm} 分`),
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
          `近 10 次较前 10 次 ${sign}${delta.toFixed(1)} 分`,
        ),
      );
    }

    const days = dailyAverages(data.scores);
    body.append(el('h3', 'progress-h', '最近 14 天'));
    const bars = el('div', 'progress-bars');
    for (const day of days) {
      const col = el('div', 'progress-bar-col');
      col.title = `${day.label}：${day.avg.toFixed(1)} 分（${day.count} 次）`;
      const bar = el('div', 'progress-bar');
      bar.style.height = `${Math.max(4, Math.round(day.avg))}%`;
      bar.classList.toggle('low', day.avg < confirm);
      col.append(bar, el('span', 'progress-bar-label', day.short));
      bars.append(col);
    }
    body.append(bars);

    const dims = dimensionAverages(data.scores);
    body.append(el('h3', 'progress-h', '维度平均'));
    const dimBox = el('div', 'progress-dims');
    for (const dim of dims) {
      const row = el('div', 'progress-dim');
      const head = el('div', 'progress-dim-head');
      head.append(el('span', undefined, dim.name), el('b', undefined, dim.avg.toFixed(1)));
      const track = el('div', 'progress-track');
      const fill = el('div', 'progress-fill');
      fill.style.width = `${Math.round(dim.avg)}%`;
      track.append(fill);
      row.append(head, track);
      dimBox.append(row);
    }
    body.append(dimBox);

    byId('progress-note').textContent = `基于最近 ${data.sessions} 个会话 · 共 ${data.turns} 轮`;
  } catch (e) {
    body.replaceChildren(el('div', 'side-empty', `加载失败：${errorMessage(e)}`));
  }
}

/** 备份全部会话为单个 JSON；会话内容仍由后端导出，避免前端重建格式。 */
async function backupAllSessions(): Promise<void> {
  const note = byId('progress-note');
  note.textContent = '正在打包会话…';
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
    note.textContent = `已导出 ${sessions.length} 个会话`;
    announce(`已备份 ${sessions.length} 个会话`);
  } catch (e) {
    note.textContent = `备份失败：${errorMessage(e)}`;
  }
}

async function saveSettings(): Promise<void> {
  const provider = byId<HTMLSelectElement>('f-provider').value as ProviderId;
  const modelId = byId<HTMLInputElement>('f-model').value.trim();
  if (!modelId) {
    setFormError('请填写打分模型 ID');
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
    setFormError('分数阈值必须在 0-100 之间');
    return;
  }
  if (confirmScore > autoPassScore) {
    setFormError('达标线不能高于自动放行线');
    return;
  }
  if (maxAttempts < 1) {
    setFormError('每轮最多提交次数至少为 1');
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
    system('设置已更新并保存');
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
  btn.textContent =
    next === 'idle'
      ? '🎙 语音输入'
      : next === 'starting'
        ? '… 准备中'
        : next === 'listening'
          ? '● 正在识别…'
          : '… 转写中';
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
      ? '语音输入（识别后填入输入框，确认后再发送）'
      : '当前环境不支持浏览器识别，请在配置中改用 http 引擎';
  } else {
    btn.title = '录音并转写（识别后填入输入框，确认后再发送）';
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
    system('当前环境不支持浏览器语音识别，请在配置中把 asr.engine 改为 http');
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
    announce('录音中，再次点击结束');
  } catch (e) {
    setMicState('idle');
    system(`无法开始录音：${errorMessage(e)}`);
  }
}

async function finishHttpMic(): Promise<void> {
  const active = recorder;
  recorder = null;
  if (!active) return;
  setMicState('transcribing');
  try {
    const blob = await active.stop();
    if (blob.size === 0) throw new Error('没有录到音频');
    const result = await api.transcribe(await blobToBase64(blob));
    appendTranscript(result.text);
    announce(`语音识别完成：${result.text}`);
  } catch (e) {
    system(`语音识别失败：${errorMessage(e)}`);
  } finally {
    setMicState('idle');
  }
}

async function toggleMic(): Promise<void> {
  const asr = config?.asr;
  if (!asr || asr.enabled === false) {
    system('语音识别未启用');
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
  byId('lan-status').textContent = running ? '已开启，可供局域网只读访问' : '未开启（仅本机）';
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
      ? '已启动；关闭设置后服务继续运行。'
      : '已停止，局域网无法再读取配置。';
  } catch (e) {
    note.textContent = `操作失败：${errorMessage(e)}`;
  }
}

async function copyLan(): Promise<void> {
  if (!lanStatus?.running || !lanStatus.url) return;
  const text = `${lanStatus.url}/snapshot?code=${lanStatus.code ?? ''}`;
  try {
    await navigator.clipboard.writeText(text);
    byId('lan-note').textContent = '已复制快照地址';
  } catch {
    byId('lan-note').textContent = `复制失败，请手动记录：${text}`;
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
  btn.textContent = next ? '▥' : '▤';
  btn.title = next ? '展开侧栏' : '收起侧栏';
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
    btn.textContent = resolved === 'dark' ? '☾' : '☀';
    btn.title = `主题：${THEME_LABEL[theme]}${theme === 'system' ? `（当前${resolved === 'dark' ? '深色' : '浅色'}）` : ''}`;
    btn.setAttribute('aria-label', `${btn.title}，点击切换`);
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

async function boot(): Promise<void> {
  theme = loadTheme();
  applyTheme();
  mountShell();
  applyTheme();
  sortMode = loadSortMode();
  byId<HTMLSelectElement>('session-sort').value = sortMode;
  const storedSide = localStorage.getItem('opensay.sidebarCollapsed');
  setCollapsed(storedSide === '1' || (storedSide === null && window.innerWidth < 1080));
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
  byId('btn-settings-foot').addEventListener('click', openSettings);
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
    key.placeholder = spec?.needsKey === false ? '该供应商无需 Key' : 'sk-…';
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
    system(`配置加载失败：${errorMessage(e)}`);
  }

  const warnings = await api.startupWarnings().catch(() => [] as string[]);
  const banner = byId('startup-banner');
  banner.replaceChildren(...warnings.map((warning) => el('div', 'startup-warning', warning)));
  banner.classList.toggle('hidden', warnings.length === 0);

  try {
    await refreshSessions();
  } catch (e) {
    system(`会话列表加载失败：${errorMessage(e)}`);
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
