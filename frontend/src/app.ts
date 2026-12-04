/**
 * OpenSay 桌面聊天界面。
 *
 * 布局参考 Agnes Code：左侧分组导航 + 中间对话流 + 底部输入区，
 * 顶部可切「对话 / 轨迹」两个视图。
 * 业务规则不在这里：打分/判定/落库全在 Rust core，UI 只负责呈现与调用命令。
 */
import { api, desktopReady, onToken, onTts } from './bridge';
import { verdictOf } from './state/scoring';
import { createBrowserTts } from './tts/browser';
import type { Config, ProviderId } from './types/config';
import type { ChatMessage, MachineSnapshot, ScoreReport, Session } from './types/desktop';

type Role = 'user' | 'coach' | 'system';
type View = 'chat' | 'timeline';
type Mode = 'coach' | 'free';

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

let config: Config | null = null;
let sessions: Session[] = [];
let session: Session | null = null;
let snapshot: MachineSnapshot | null = null;
let busy = false;
let streamTarget: HTMLElement | null = null;
let mode: Mode = 'coach';
let autoSpeak = false;
/** 对话上下文：陪练与自由模式共用，保证多轮连贯。 */
let chatHistory: ChatMessage[] = [];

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
          <span class="brand-ver">v0.1</span>
          <div class="side-icons">
            <button class="side-btn" id="btn-collapse" title="收起侧栏">▤</button>
          </div>
        </div>

        <button class="new-chat" id="btn-new"><span>✦ 新对话</span><span class="kbd">⌘T</span></button>

        <nav class="side-nav">
          <button class="nav-item active" id="nav-chat"><span class="nav-icon">◈</span>对话记录</button>
          <button class="nav-item" id="nav-timeline"><span class="nav-icon">⎔</span>练习轨迹</button>
          <button class="nav-item" id="nav-settings"><span class="nav-icon">⚙</span>模型与语音</button>
        </nav>

        <div class="side-scroll" id="session-list"></div>

        <div class="side-foot">
          <div class="avatar-me">练</div>
          <div>
            <div class="me-name">练习者</div>
            <div class="me-sub">本地运行 · 数据不出本机</div>
          </div>
          <button class="side-btn" id="btn-settings-foot" title="设置">⚙</button>
        </div>
      </aside>

      <main class="main">
        <header class="topbar">
          <div class="top-title">
            <h1 id="topic-title">新的练习</h1>
            <div class="top-sub" id="topic-sub">设定一个话题，开始开口练习</div>
          </div>
          <div class="viewtabs">
            <button class="viewtab active" id="tab-chat">对话</button>
            <button class="viewtab" id="tab-timeline">轨迹</button>
          </div>
          <span class="pill" id="state-pill">就绪</span>
        </header>

        <div class="messages" id="messages"></div>
        <div class="timeline hidden" id="timeline"></div>

        <div class="composer-wrap">
          <div class="goal-bar" id="goal-bar"></div>
          <div class="composer">
            <textarea id="input" rows="1" placeholder="输入练习话题…"></textarea>
            <div class="composer-tools">
              <button class="tool-btn" id="btn-templates">＋ 话题模板</button>
              <div class="mode-switch">
                <button id="mode-coach" class="active">陪练</button>
                <button id="mode-free">自由对话</button>
              </div>
              <span class="model-chip" id="model-chip">模型加载中…</span>
              <button class="tool-btn" id="btn-speak" title="自动朗读老师反馈">🔊 自动朗读</button>
              <button class="send" id="btn-send" title="发送 (Enter)">↑</button>
            </div>
          </div>
        </div>
      </main>
    </div>

    <div class="modal-mask hidden" id="settings-mask">
      <div class="modal">
        <div class="modal-head">
          <h2>模型与语音</h2>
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
          <div class="form-note">API Key 加密保存到本地配置，不明文落盘；配置与 CLI 共用同一份文件。</div>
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
  if (sessions.length === 0) {
    list.append(el('div', 'side-empty', '还没有练习记录'));
    return;
  }
  let group = '';
  for (const s of sessions) {
    const label = dayLabel(s.started_at);
    if (label !== group) {
      group = label;
      const head = el('div', 'group-label');
      head.append(el('span', 'caret', '▾'));
      head.append(el('span', undefined, label));
      list.append(head);
    }
    const row = el('button', 'session-row');
    if (session?.id === s.id) row.classList.add('active');
    row.append(el('span', 'session-topic', s.topic));
    row.append(el('span', 'session-meta', clockOf(s.started_at)));
    row.addEventListener('click', () => void openSession(s));
    list.append(row);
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
  if (snapshot) {
    parts.push(`第 ${Math.max(1, snapshot.attempts)} 轮`);
    parts.push(`达标线 ${thresholds().confirm} 分`);
  }
  if (config) parts.push(`${config.model.provider ?? 'custom'} · ${config.model.model_id}`);
  if (session) parts.push(session.id);
  parts.forEach((text, i) => {
    if (i > 0) sub.append(el('span', 'sep', '·'));
    sub.append(el('span', undefined, text));
  });
  if (parts.length === 0) sub.append(el('span', undefined, '设定一个话题，开始开口练习'));

  const pill = byId('state-pill');
  pill.textContent = busy
    ? '处理中…'
    : (snapshot ? (STATE_LABEL[snapshot.state] ?? snapshot.state) : '就绪');
  pill.classList.toggle('busy', busy);
  pill.classList.toggle('good', !busy && snapshot?.state === 'turn_complete');

  const input = byId<HTMLTextAreaElement>('input');
  input.placeholder = session ? '用英文写出你的回答…' : '输入练习话题，例如 Describe your weekend';
  input.disabled = busy;
  byId<HTMLButtonElement>('btn-send').disabled = busy;
}

function renderGoal(): void {
  const bar = byId('goal-bar');
  bar.replaceChildren();
  if (mode === 'free') {
    bar.append(el('span', undefined, '自由对话'));
    bar.append(el('span', 'sep', '·'));
    bar.append(el('span', undefined, '不打分，只做语言交换'));
    return;
  }
  const t = thresholds();
  const dims = config?.correction?.rubric.dimensions ?? [];
  bar.append(el('span', undefined, '本轮目标'));
  bar.append(el('b', undefined, '用英文作答'));
  bar.append(el('span', 'sep', '·'));
  bar.append(el('b', undefined, `≥ ${t.confirm} 分通过`));
  bar.append(el('span', 'sep', '·'));
  bar.append(
    el('span', undefined, `评分维度 ${dims.map((d) => d.name).join(' / ') || '语法·地道性·句式·连贯性'}`),
  );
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

function scoreCard(report: ScoreReport): HTMLElement {
  const t = thresholds();
  const verdict = verdictOf(report, {
    confirm_score: t.confirm,
    auto_pass_score: t.auto,
    max_attempts: t.max,
  });
  const v = VERDICT_LABEL[verdict];

  const card = el('div', 'score-card');

  const head = el('div', 'score-head');
  const total = el('div', 'score-total');
  total.append(el('span', undefined, String(report.total)));
  total.append(el('small', undefined, '/ 100'));
  head.append(total);

  const info = el('div', 'score-head-info');
  const tag = el('div', `verdict ${v.tone}`, v.text);
  info.append(tag);
  const gap = report.total - t.confirm;
  info.append(
    el(
      'div',
      'score-meta',
      gap >= 0 ? `高于达标线 ${gap} 分` : `距达标线还差 ${-gap} 分 · ${report.dimensions.length} 个维度`,
    ),
  );
  head.append(info);
  card.append(head);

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

function addMessage(role: Role, text: string, report?: ScoreReport): HTMLElement {
  const box = byId('messages');
  box.querySelector('.welcome')?.remove();

  const row = el('div', `msg msg-${role}`);
  if (role === 'coach') row.append(el('div', 'avatar-coach', '开'));

  const body = el('div', 'msg-body');
  if (report) body.append(scoreCard(report));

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
        void api.speak(text).catch((e: unknown) => system(String(e)));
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
  box.querySelector('.welcome')?.remove();
  const row = el('div', 'msg msg-system');
  row.append(el('div', 'sys', text));
  box.append(row);
  scrollBottom();
}

// --- flow ------------------------------------------------------------------

async function openSession(s: Session): Promise<void> {
  if (busy) return;
  try {
    session = s;
    chatHistory = [];
    localStorage.setItem(ACTIVE_KEY, s.id);
    snapshot = await api.restoreSession(s.id);
    showWelcome();
    renderSessions();
    renderHeader();
    renderGoal();
    system(`已恢复会话「${s.topic}」`);
    if (snapshot.last_report) {
      addMessage('coach', '上一轮的打分结果：', snapshot.last_report);
    }
    system(`当前状态：${STATE_LABEL[snapshot.state] ?? snapshot.state}`);
    renderTimeline();
  } catch (e) {
    system(`恢复会话失败：${String(e)}`);
  }
}

async function newSession(): Promise<void> {
  if (busy) return;
  session = null;
  snapshot = null;
  chatHistory = [];
  localStorage.removeItem(ACTIVE_KEY);
  showWelcome();
  renderSessions();
  renderHeader();
  renderGoal();
  renderTimeline();
  byId<HTMLTextAreaElement>('input').focus();
}

async function streamCoachReply(prompt: string): Promise<string> {
  chatHistory.push({ role: 'user', content: prompt });
  const target = addMessage('coach', '');
  streamTarget = target;
  let full = '';
  try {
    full = await api.chat(chatHistory);
  } finally {
    streamTarget = null;
  }
  const text = target.textContent ?? full;
  if (!text && full) target.textContent = full;
  chatHistory.push({ role: 'assistant', content: text });
  if (autoSpeak && text.trim()) {
    void api.speak(text).catch(() => undefined);
  }
  return text;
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
      renderGoal();
      addMessage('user', text);
      addMessage(
        'coach',
        `话题已设定：「${text}」。\n请用英文回答，我会从语法、用词地道性、句式多样性和连贯性四个维度打分。`,
      );
      chatHistory = [
        { role: 'user', content: `话题：${text}` },
        {
          role: 'assistant',
          content: `话题已设定：「${text}」。请用英文回答，我会从语法、用词地道性、句式多样性和连贯性四个维度打分。`,
        },
      ];
    } catch (e) {
      system(`创建会话失败：${String(e)}`);
    }
    return;
  }

  const topic = session.topic;

  // 自由对话：只聊天，不推进状态机、不打分。
  if (mode === 'free') {
    busy = true;
    renderHeader();
    addMessage('user', text);
    try {
      await streamCoachReply(text);
    } catch (e) {
      system(`对话失败：${String(e)}`);
    } finally {
      busy = false;
      renderHeader();
    }
    return;
  }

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
    renderGoal();

    if (scored.state === 'turn_complete') {
      await streamCoachReply(`话题：${topic}\n我的回答：${text}`);
      await api.nextTurn();
      snapshot = await api.snapshot();
      system('本轮完成，已进入下一轮。');
    } else if (scored.state === 'needs_correction') {
      system(`还需要修改（${scored.attempts}/${scored.max_attempts} 次），请改进后重新发送。`);
    }

    sessions = await api.listSessions(50);
    renderSessions();
    renderTimeline();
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
    renderGoal();
    system('模型配置已更新并保存');
  } catch (e) {
    system(`保存配置失败：${String(e)}`);
  }
}

// --- boot ------------------------------------------------------------------

function switchView(next: View): void {
  byId('messages').classList.toggle('hidden', next !== 'chat');
  byId('timeline').classList.toggle('hidden', next !== 'timeline');
  byId('tab-chat').classList.toggle('active', next === 'chat');
  byId('tab-timeline').classList.toggle('active', next === 'timeline');
  byId('nav-chat').classList.toggle('active', next === 'chat');
  byId('nav-timeline').classList.toggle('active', next === 'timeline');
  if (next === 'timeline') renderTimeline();
}

function setMode(next: Mode): void {
  mode = next;
  byId('mode-coach').classList.toggle('active', next === 'coach');
  byId('mode-free').classList.toggle('active', next === 'free');
  renderGoal();
}

function showTemplates(): void {
  const bar = byId('goal-bar');
  const existing = bar.querySelector('.template-row');
  if (existing) {
    existing.remove();
    return;
  }
  const row = el('div', 'template-row goal-bar');
  for (const topic of TEMPLATES) {
    const chip = el('button', 'chip', topic);
    chip.addEventListener('click', () => {
      byId<HTMLTextAreaElement>('input').value = topic;
      byId<HTMLTextAreaElement>('input').focus();
    });
    row.append(chip);
  }
  bar.parentElement?.insertBefore(row, bar.nextSibling);
}

async function boot(): Promise<void> {
  mountShell();

  byId('btn-send').addEventListener('click', () => void send());
  byId('btn-new').addEventListener('click', () => void newSession());
  byId('btn-settings-foot').addEventListener('click', openSettings);
  byId('nav-settings').addEventListener('click', openSettings);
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
  byId('btn-speak').addEventListener('click', () => {
    autoSpeak = !autoSpeak;
    byId('btn-speak').classList.toggle('on', autoSpeak);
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

  document.addEventListener('keydown', (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 't') {
      e.preventDefault();
      void newSession();
    }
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
  renderHeader();
  renderGoal();

  if (!desktopReady) {
    renderModel();
    return;
  }

  try {
    config = await api.config();
    renderModel();
    renderGoal();
  } catch (e) {
    renderModel();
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
      renderTimeline();
    } catch {
      snapshot = null;
    }
  }
  renderHeader();
  renderGoal();
  input.focus();
}

void boot();
