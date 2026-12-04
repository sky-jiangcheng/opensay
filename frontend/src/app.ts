/**
 * OpenSay 桌面聊天界面。
 *
 * 结构：左侧会话列表 + 中间消息流 + 底部输入框，沿用经典 ChatGPT 布局。
 * 业务规则不在这里：打分/判定/落库全在 Rust core，UI 只负责呈现与调用命令。
 */
import { api, desktopReady, onToken, onTts } from './bridge';
import { createBrowserTts } from './tts/browser';
import type { Config, ProviderId } from './types/config';
import type { MachineSnapshot, ScoreReport, Session } from './types/desktop';

type Role = 'user' | 'coach' | 'system';

const PROVIDERS: Array<{ id: ProviderId; label: string }> = [
  { id: 'ollama', label: 'Ollama（本地）' },
  { id: 'deepseek', label: 'DeepSeek' },
  { id: 'openai', label: 'OpenAI' },
  { id: 'azure', label: 'Azure OpenAI' },
  { id: 'moonshot', label: 'Moonshot' },
  { id: 'zhipu', label: '智谱' },
  { id: 'dashscope', label: 'DashScope' },
  { id: 'custom', label: '自定义端点' },
];

const STATE_LABEL: Record<string, string> = {
  idle: '准备中',
  awaiting_score: '评分中',
  needs_correction: '待修改',
  turn_complete: '本轮完成',
};

const ACTIVE_KEY = 'opensay.activeSession';

let config: Config | null = null;
let sessions: Session[] = [];
let session: Session | null = null;
let snapshot: MachineSnapshot | null = null;
let busy = false;
let streamTarget: HTMLElement | null = null;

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

// --- shell -----------------------------------------------------------------

function mountShell(): void {
  byId('app').innerHTML = `
    <div class="shell">
      <aside class="sidebar">
        <div class="side-top">
          <div class="brand"><span class="brand-mark">开</span><span>OpenSay</span></div>
          <button class="new-chat" id="btn-new">＋ 新对话</button>
        </div>
        <div class="side-label">历史会话</div>
        <div class="session-list" id="session-list"></div>
        <div class="side-bottom">
          <button class="side-action" id="btn-settings">⚙ 模型设置</button>
          <div class="model-line" id="model-line">加载中…</div>
        </div>
      </aside>

      <main class="main">
        <header class="topbar">
          <div class="top-title">
            <h1 id="topic-title">新的练习</h1>
            <div class="top-sub" id="topic-sub">设定一个话题，开始开口练习</div>
          </div>
          <div class="top-right">
            <span class="pill" id="state-pill">就绪</span>
          </div>
        </header>

        <div class="messages" id="messages"></div>

        <div class="composer-wrap">
          <div class="composer">
            <textarea id="input" rows="1" placeholder="输入练习话题…"></textarea>
            <button class="send" id="btn-send" title="发送 (Enter)">↑</button>
          </div>
          <div class="composer-hint">Enter 发送 · Shift+Enter 换行</div>
        </div>
      </main>
    </div>

    <div class="modal-mask hidden" id="settings-mask">
      <div class="modal">
        <div class="modal-head">
          <h2>模型设置</h2>
          <button class="icon-btn" id="btn-close-settings">✕</button>
        </div>
        <div class="modal-body">
          <label>供应商<select id="f-provider"></select></label>
          <label>打分模型 ID<input id="f-model" placeholder="deepseek-chat" /></label>
          <label>API Key（留空表示不修改）<input id="f-key" type="password" placeholder="sk-…" /></label>
          <label>base_url（custom / azure 必填）<input id="f-url" placeholder="http://127.0.0.1:11434/v1" /></label>
          <label>打分温度<input id="f-temp" type="number" step="0.1" min="0" max="2" placeholder="0.3" /></label>
          <div class="modal-divider">对话模型（可选，留空则沿用打分模型）</div>
          <label>对话模型 ID<input id="f-chat-model" placeholder="gpt-4o-mini" /></label>
          <label>对话温度<input id="f-chat-temp" type="number" step="0.1" min="0" max="2" placeholder="0.7" /></label>
          <div class="form-note">API Key 会加密保存到本地配置，不会明文落盘。</div>
        </div>
        <div class="modal-foot">
          <button class="ghost-btn" id="btn-cancel-settings">取消</button>
          <button class="primary-btn" id="btn-save-settings">保存</button>
        </div>
      </div>
    </div>
  `;

  const select = byId<HTMLSelectElement>('f-provider');
  for (const p of PROVIDERS) {
    const opt = el('option', undefined, p.label);
    opt.value = p.id;
    select.append(opt);
  }
}

// --- rendering -------------------------------------------------------------

function renderSessions(): void {
  const list = byId('session-list');
  list.replaceChildren();
  if (sessions.length === 0) {
    list.append(el('div', 'empty-side', '还没有练习记录'));
    return;
  }
  for (const s of sessions) {
    const row = el('button', 'session-row');
    if (session?.id === s.id) row.classList.add('active');
    row.append(el('span', 'session-topic', s.topic));
    const time = new Date(s.started_at);
    row.append(el('span', 'session-time', Number.isNaN(time.getTime()) ? '' : time.toLocaleDateString()));
    row.addEventListener('click', () => void openSession(s));
    list.append(row);
  }
}

function renderHeader(): void {
  byId('topic-title').textContent = session?.topic ?? '新的练习';
  byId('topic-sub').textContent = session
    ? `会话 ${session.id}`
    : '设定一个话题，开始开口练习';
  const pill = byId('state-pill');
  pill.textContent = busy
    ? '处理中…'
    : (snapshot ? (STATE_LABEL[snapshot.state] ?? snapshot.state) : '就绪');
  pill.classList.toggle('busy', busy);

  const input = byId<HTMLTextAreaElement>('input');
  input.placeholder = session ? '输入你的英文回答…' : '输入练习话题…';
  input.disabled = busy;
  byId<HTMLButtonElement>('btn-send').disabled = busy;
}

function renderModel(): void {
  const line = byId('model-line');
  if (!config) {
    line.textContent = '配置未加载';
    return;
  }
  const provider = config.model.provider ?? 'custom';
  line.textContent = `${provider} · ${config.model.model_id}`;
  line.title = line.textContent;
}

function scrollBottom(): void {
  const box = byId('messages');
  box.scrollTop = box.scrollHeight;
}

function scoreCard(report: ScoreReport): HTMLElement {
  const card = el('div', 'score-card');
  const head = el('div', 'score-head');
  const total = el('div', 'score-total', String(report.total));
  const tag = el('div', 'score-tag');
  tag.append(el('div', 'score-tag-title', '总分 / 100'));
  tag.append(el('div', 'score-tag-sub', `${report.dimensions.length} 个维度`));
  head.append(total, tag);
  card.append(head);

  const dims = el('div', 'score-dims');
  for (const d of report.dimensions) {
    const row = el('div', 'dim-row');
    const top = el('div', 'dim-top');
    top.append(el('span', 'dim-name', d.name));
    top.append(el('span', 'dim-score', String(d.score)));
    row.append(top);
    const track = el('div', 'dim-track');
    const fill = el('div', 'dim-fill');
    fill.style.width = `${Math.max(0, Math.min(100, d.score))}%`;
    track.append(fill);
    row.append(track);
    if (d.comment) row.append(el('div', 'dim-comment', d.comment));
    dims.append(row);
  }
  card.append(dims);

  if (report.comments.length) {
    const notes = el('div', 'score-notes');
    for (const c of report.comments) notes.append(el('div', 'score-note', c));
    card.append(notes);
  }
  return card;
}

function addMessage(role: Role, text: string, report?: ScoreReport): HTMLElement {
  const box = byId('messages');
  box.querySelector('.welcome')?.remove();

  const row = el('div', `msg msg-${role}`);
  if (role === 'coach') {
    const avatar = el('div', 'avatar', '开');
    row.append(avatar);
  }
  const body = el('div', 'msg-body');
  if (report) body.append(scoreCard(report));
  const bubble = el('div', 'msg-text', text);
  body.append(bubble);
  if (role === 'coach' && text.trim()) {
    const speak = el('button', 'speak-btn', '🔊');
    speak.title = '朗读';
    speak.addEventListener('click', () => {
      void api.speak(text).catch((e: unknown) => system(String(e)));
    });
    body.append(speak);
  }
  row.append(body);
  box.append(row);
  scrollBottom();
  return bubble;
}

function showWelcome(): void {
  const box = byId('messages');
  box.replaceChildren();
  const wrap = el('div', 'welcome');
  const mark = el('div', 'welcome-mark', '开');
  wrap.append(mark);
  wrap.append(el('h2', undefined, '今天想练什么？'));
  wrap.append(el('p', undefined, '输入一个话题，例如 “Describe your weekend”。我会给你的表达逐项打分，并像老师一样给出反馈。'));
  const chips = el('div', 'chips');
  for (const topic of [
    'Describe your weekend',
    'Introduce yourself',
    'Talk about your favorite food',
  ]) {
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
  addMessage('system', text);
}

// --- flow ------------------------------------------------------------------

async function openSession(s: Session): Promise<void> {
  if (busy) return;
  try {
    session = s;
    localStorage.setItem(ACTIVE_KEY, s.id);
    snapshot = await api.restoreSession(s.id);
    showWelcome();
    renderSessions();
    renderHeader();
    system(`已恢复会话「${s.topic}」`);
    if (snapshot.last_report) {
      addMessage('coach', '上一轮的打分结果：', snapshot.last_report);
    }
    system(`当前状态：${STATE_LABEL[snapshot.state] ?? snapshot.state}`);
  } catch (e) {
    system(`恢复会话失败：${String(e)}`);
  }
}

async function newSession(): Promise<void> {
  if (busy) return;
  session = null;
  snapshot = null;
  localStorage.removeItem(ACTIVE_KEY);
  showWelcome();
  renderSessions();
  renderHeader();
  byId<HTMLTextAreaElement>('input').focus();
}

async function send(): Promise<void> {
  const input = byId<HTMLTextAreaElement>('input');
  const text = input.value.trim();
  if (!text || busy) return;
  input.value = '';
  input.style.height = 'auto';

  if (!session) {
    try {
      const created = await api.startSession(text);
      session = created;
      sessions.unshift(created);
      localStorage.setItem(ACTIVE_KEY, created.id);
      renderSessions();
      renderHeader();
      addMessage('user', text);
      addMessage(
        'coach',
        `话题已设定：「${text}」。\n请用英文回答，我会从语法、用词地道性、句式多样性和连贯性四个维度打分。`,
      );
    } catch (e) {
      system(`创建会话失败：${String(e)}`);
    }
    return;
  }

  const topic = session.topic;
  busy = true;
  renderHeader();
  addMessage('user', text);

  try {
    await api.submit();
    const scored = await api.score(topic, text);
    snapshot = scored;
    if (scored.last_report) {
      addMessage('coach', '', scored.last_report);
    }
    renderHeader();

    if (scored.state === 'turn_complete') {
      addMessage('coach', '老师反馈：');
      const target = addMessage('coach', '');
      streamTarget = target;
      const full = await api.chat([
        { role: 'user', content: `话题：${topic}\n我的回答：${text}` },
      ]);
      if (!target.textContent && full) target.textContent = full;
      streamTarget = null;
      await api.nextTurn();
      snapshot = await api.snapshot();
      system('本轮完成，进入下一轮。');
    } else if (scored.state === 'needs_correction') {
      system(`还需要修改（${scored.attempts}/${scored.max_attempts} 次），请改进后重新发送。`);
    }

    sessions = await api.listSessions(50);
    renderSessions();
  } catch (e) {
    system(`处理失败：${String(e)}`);
    streamTarget = null;
  } finally {
    busy = false;
    renderHeader();
  }
}

// --- settings --------------------------------------------------------------

function openSettings(): void {
  byId<HTMLSelectElement>('f-provider').value = config?.model.provider ?? 'custom';
  byId<HTMLInputElement>('f-model').value = config?.model.model_id ?? '';
  byId<HTMLInputElement>('f-key').value = '';
  byId<HTMLInputElement>('f-url').value = config?.model.base_url ?? '';
  byId<HTMLInputElement>('f-temp').value = String(config?.model.temperature ?? 0.3);
  byId<HTMLInputElement>('f-chat-model').value = config?.model.chat?.model_id ?? '';
  byId<HTMLInputElement>('f-chat-temp').value = '';
  byId('settings-mask').classList.remove('hidden');
}

function closeSettings(): void {
  byId('settings-mask').classList.add('hidden');
}

async function saveSettings(): Promise<void> {
  const provider = byId<HTMLSelectElement>('f-provider').value as ProviderId;
  const modelId = byId<HTMLInputElement>('f-model').value.trim();
  if (!modelId) {
    system('请填写打分模型 ID');
    return;
  }
  const num = (id: string): number | null => {
    const raw = byId<HTMLInputElement>(id).value.trim();
    if (!raw) return null;
    const v = Number(raw);
    return Number.isFinite(v) ? v : null;
  };
  const str = (id: string): string | null => byId<HTMLInputElement>(id).value.trim() || null;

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
    closeSettings();
    renderModel();
    system('模型配置已更新');
  } catch (e) {
    system(`保存配置失败：${String(e)}`);
  }
}

// --- boot ------------------------------------------------------------------

async function boot(): Promise<void> {
  mountShell();

  byId('btn-send').addEventListener('click', () => void send());
  byId('btn-new').addEventListener('click', () => void newSession());
  byId('btn-settings').addEventListener('click', openSettings);
  byId('btn-close-settings').addEventListener('click', closeSettings);
  byId('btn-cancel-settings').addEventListener('click', closeSettings);
  byId('btn-save-settings').addEventListener('click', () => void saveSettings());
  byId('settings-mask').addEventListener('click', (e) => {
    if (e.target === byId('settings-mask')) closeSettings();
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
  });

  if (desktopReady) {
    const tts = createBrowserTts();
    void onToken((delta) => {
      if (streamTarget) {
        streamTarget.textContent = (streamTarget.textContent ?? '') + delta;
        scrollBottom();
      }
    });
    void onTts((req) => tts.speak(req));
  }

  showWelcome();

  if (!desktopReady) {
    byId('model-line').textContent = '浏览器预览 · 未连接桌面运行时';
    renderHeader();
    return;
  }

  try {
    config = await api.config();
    renderModel();
  } catch (e) {
    byId('model-line').textContent = '配置加载失败';
    system(`配置加载失败：${String(e)}`);
  }

  try {
    sessions = await api.listSessions(50);
    renderSessions();
  } catch (e) {
    system(`会话列表加载失败：${String(e)}`);
  }

  const activeId = localStorage.getItem(ACTIVE_KEY);
  const active = sessions.find((s) => s.id === activeId);
  if (active) {
    await openSession(active);
  } else {
    try {
      snapshot = await api.snapshot();
      renderHeader();
    } catch {
      snapshot = null;
    }
  }
  renderHeader();
  input.focus();
}

void boot();
