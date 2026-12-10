/**
 * OpenSay 桌面聊天界面的装配层。
 *
 * 这里只做三件事：持有共享状态、绑定事件、把各视图接到后端命令上。
 * 业务规则不在这里：打分/判定/落库全在 Rust core，UI 只负责呈现与调用命令。
 */
import { api, desktopReady, onChatReset, onToken, onTts } from './bridge';
import { createBrowserTts } from './tts/browser';
import { applyI18n, getLang, loadLang, setLang, t, type Lang } from './i18n';
import { el, byId } from './lib/dom';
import { langOfUiLanguage, UI_LANGUAGE_BY_LANG } from './lib/locale';
import type { Mode, View } from './lib/types';
import { store } from './state/store';
import {
  applyMode,
  applyPracticeTab,
  applyTheme,
  applyViewDom,
  bindAutoCollapse,
  bindSideResize,
  loadSideWidth,
  loadTheme,
  MODES,
  mountShell,
  refreshRoleSwitch,
  renderGoal,
  renderHeader,
  renderModel,
  setCollapsed,
  setSideWidth,
  setTheme,
  setToolsOpen,
  updateSendState,
} from './ui/shell';
import { errorMessage, showWelcome, system, TEMPLATES } from './ui/messages';
import { renderTimeline } from './ui/timeline';
import {
  ACTIVE_KEY,
  loadSortMode,
  openSession,
  refreshSessions,
  renderSessions,
  SORT_KEY,
} from './ui/sessions';
import { newSession, send } from './ui/coach';
import {
  mountInsights,
  openInsights,
  refreshInsights,
  scrollInsightsTo,
} from './ui/insights';
import {
  closeSettings,
  leaveSettings,
  mountSettingsPanel,
  openSettings,
  refreshRoleCard,
} from './ui/settings';
import { providerBaseUrl, setProviderInfos } from './lib/labels';
import { renderMic, setMicState, toggleMic } from './ui/voice';
import { copyLan, renderLan, toggleLan } from './ui/lan';
import { refreshCoachLabels, refreshRolePickers, setRoleInfos } from './ui/roles';
import { refreshAwards, refreshProfileBlocks, renderAwards } from './ui/family';
import {
  bindSelectionLookup,
  dictionaryOpen,
  mountDictionary,
  refreshDictionary,
  toggleDictionary,
} from './ui/dictionary';
import { closeReview, refreshReview } from './ui/review';
import { refreshAssessment } from './ui/assessment';

// --- 视图切换 ---------------------------------------------------------------

/**
 * 一级视图互斥切换：练习 / 洞察 / 设置。
 *
 * 三个视图共用顶栏的导航与状态；切走时各自隐藏自己的容器与输入区，
 * 导航 tab 的 active 态在 shell 的 applyViewDom 里统一维护，避免散落各处。
 */
function switchView(next: View): void {
  applyViewDom(next);
  if (next === 'insights') void openInsights();
}

/**
 * 切换模式：陪练与自由对话是**两段独立的对话**。
 *
 * 切过去时恢复那一段最近的历史；没有就开一段新的空对话。
 * 关键是**不把上一段的上下文带过来**——否则两种模式又混回一段对话里了。
 */
async function switchMode(next: Mode): Promise<void> {
  if (next === store.mode || store.busy) return;
  applyMode(next);
  try {
    const sessions = await api.listSessions(1, 'recent', next);
    const target = sessions[0];
    if (target) {
      await openSession(target);
      // 真的换过去了才收工；否则回落成一段新的空对话。
      if (store.session?.id === target.id) return;
    }
  } catch {
    // 取不到历史就当没有：下面开一段新的。
  }
  await newSession();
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
export function switchLang(lang: Lang): void {
  if (lang === getLang()) return;
  setLang(lang);
  applyI18n();
  applyTheme();
  // 只是把当前状态重画一遍（图标/提示语），不代表用户改了偏好，别写回存储。
  setCollapsed(store.collapsed, false);
  renderHeader();
  renderGoal();
  renderSessions();
  renderTimeline();
  renderModel();
  renderMic();
  setMicState(store.micState);
  renderLan();
  renderAwards();
  updateSendState();

  // 动态拼出来的节点不受 applyI18n 管，得手动重来一遍，
  // 否则英文界面里会留着中文的角色名与个人信息。
  refreshProfileBlocks();
  refreshRolePickers();
  refreshRoleSwitch();
  refreshCoachLabels();
  refreshRoleCard();
  refreshDictionary();
  refreshInsights();

  // 欢迎页没有历史消息，可以随语言重绘；已追加的消息保持原样。
  if (document.querySelector('.welcome')) showWelcome();
}

/**
 * 启动时的模型连通性预检。
 *
 * 只探 TCP：不打模型接口、不花额度，也不会把「自定义端点不支持 /models」误判成故障。
 * 连不上就挂一条横幅，并给一个直达设置的口子——本地优先的产品里，
 * 模型不可达等于整个练习不可用，这件事必须发生在用户开口之前。
 */
async function warnIfModelUnreachable(): Promise<void> {
  if (!desktopReady) return;
  const banner = byId('startup-banner');
  banner.querySelector('[data-model-warning]')?.remove();

  const cfg = store.config;
  if (!cfg) return;
  const baseUrl = cfg.model.base_url || providerBaseUrl(cfg.model.provider ?? 'custom');
  if (!baseUrl) return;
  let reachable = true;
  try {
    reachable = await api.probeEndpoint(baseUrl);
  } catch {
    return; // 探测本身失败不代表模型不可用，安静放过。
  }
  if (reachable) {
    banner.classList.toggle('hidden', banner.childElementCount === 0);
    return;
  }
  const row = el('div', 'startup-warning');
  row.dataset.modelWarning = '1';
  row.append(
    el('span', undefined, t('model.unreachable', { url: baseUrl })),
  );
  const btn = el('button', 'startup-warning-action', t('action.openSettings'));
  btn.type = 'button';
  btn.addEventListener('click', () => openSettings());
  row.append(btn);
  banner.append(row);
  banner.classList.remove('hidden');
}

// --- 事件绑定 ---------------------------------------------------------------

function bindShellEvents(): void {
  // 保存设置后端点可能变化：重新探测并替换旧横幅，避免拿旧 URL 误导用户。
  window.addEventListener('opensay:settings-saved', () => void warnIfModelUnreachable());
  byId('btn-collapse').addEventListener('click', () => setCollapsed(!store.collapsed));
  byId('btn-dict').addEventListener('click', () => toggleDictionary());
  // 顶栏模型芯片是运行状态的一部分：点一下直达设置的「模型连接」，不用自己找路。
  byId('model-chip').addEventListener('click', () => openSettings('model'));
  byId('btn-tools').addEventListener('click', () => {
    setToolsOpen(!byId('composer-extra').classList.contains('open'));
  });
  byId('btn-templates').addEventListener('click', showTemplates);
  byId('btn-mic').addEventListener('click', () => void toggleMic());
  byId('btn-lan-start').addEventListener('click', () => void toggleLan(true));
  byId('btn-lan-stop').addEventListener('click', () => void toggleLan(false));
  byId('btn-lan-copy').addEventListener('click', () => void copyLan());
  byId('btn-speak').addEventListener('click', () => {
    store.autoSpeak = !store.autoSpeak;
    byId('btn-speak').classList.toggle('on', store.autoSpeak);
    byId('btn-speak').setAttribute('aria-pressed', String(store.autoSpeak));
    localStorage.setItem('opensay.autoSpeak', store.autoSpeak ? '1' : '0');
  });
}

function bindSessionEvents(): void {
  byId('btn-send').addEventListener('click', () => void send());
  byId('btn-new').addEventListener('click', () => void newSession());

  byId<HTMLInputElement>('session-search').addEventListener('input', () => {
    window.clearTimeout(store.searchTimer);
    store.sessionLimit = 50;
    store.searchTimer = window.setTimeout(() => void refreshSessions(), 180);
  });
  const sortSelect = byId<HTMLSelectElement>('session-sort');
  sortSelect.addEventListener('change', () => {
    store.sortMode =
      sortSelect.value === 'oldest' || sortSelect.value === 'topic'
        ? sortSelect.value
        : 'recent';
    localStorage.setItem(SORT_KEY, store.sortMode);
    store.sessionLimit = 50;
    void refreshSessions();
  });

  // 筛选与排序并排放在一个下拉组里：4 个 chip 收成 1 个 select，
  // 侧栏不再被 7 个可交互控件占满。
  const filterSelect = byId<HTMLSelectElement>('session-filter');
  filterSelect.value = store.sessionFilter;
  filterSelect.addEventListener('change', () => {
    const value = filterSelect.value;
    store.sessionFilter =
      value === 'pinned' || value === 'low_score' || value === 'recent' || value === 'translate'
        ? value
        : 'all';
    store.sessionLimit = 50;
    void refreshSessions();
  });
  document.addEventListener('click', () => {
    document.querySelectorAll('.row-menu:not(.hidden)').forEach((n) => n.classList.add('hidden'));
    document
      .querySelectorAll('.row-more[aria-expanded="true"]')
      .forEach((n) => n.setAttribute('aria-expanded', 'false'));
  });
}

function bindModalEvents(): void {
  // 设置已提升为一级视图，入口在顶栏导航，不再有独立按钮；
  // 备份等设置内的按钮由 settings.ts 自己绑定，这里不重复绑，避免双触发。

  byId('btn-close-review').addEventListener('click', closeReview);
  byId('btn-refresh-review').addEventListener('click', () => void refreshReview());
  byId('review-mask').addEventListener('click', (e) => {
    if (e.target === byId('review-mask')) closeReview();
  });
}

function bindViewEvents(): void {
  // 一级导航：练习 / 洞察 / 设置。
  // 从设置切走时先过脏状态守卫：改了没保存就走不了，避免静默丢改动。
  byId('tab-practice').addEventListener('click', () => {
    if (store.view === 'settings' && !leaveSettings()) return;
    switchView('practice');
  });
  byId('tab-insights').addEventListener('click', () => {
    if (store.view === 'settings' && !leaveSettings()) return;
    switchView('insights');
  });
  byId('tab-settings').addEventListener('click', () => openSettings());
  // 练习视图内的子分段：对话 / 轨迹。
  byId('tab-chat').addEventListener('click', () => applyPracticeTab('chat'));
  byId('tab-timeline').addEventListener('click', () => applyPracticeTab('timeline'));
  for (const mode of MODES) {
    byId(`mode-${mode}`).addEventListener('click', () => void switchMode(mode));
  }
}

function bindKeyboardEvents(): void {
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
    // 设置已提升为一级视图，开合看视图容器，不再看模态遮罩。
    const settingsOpen = !byId('view-settings').classList.contains('hidden');
    const reviewOpen = !byId('review-mask').classList.contains('hidden');
    if (reviewOpen && e.key === 'Escape') {
      closeReview();
      return;
    }
    if (settingsOpen && e.key === 'Escape') {
      closeSettings();
      return;
    }
    // 查词面板是抽屉：开着的时候 Esc 是唯一不用挪鼠标的关法。
    if (e.key === 'Escape' && dictionaryOpen()) {
      toggleDictionary(false);
      return;
    }
    if (settingsOpen && e.key === 'Tab') {
      const nodes = Array.from(
        byId('settings-root').querySelectorAll<HTMLElement>('select, input, button'),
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
}

function bindEvents(): void {
  bindShellEvents();
  bindSessionEvents();
  bindModalEvents();
  bindViewEvents();
  bindKeyboardEvents();
}

// --- 启动 -------------------------------------------------------------------

async function boot(): Promise<void> {
  setTheme(loadTheme());
  setLang(loadLang());
  applyTheme();
  mountShell();
  mountSettingsPanel();
  mountDictionary();
  mountInsights();
  bindSelectionLookup();
  applyI18n();
  applyTheme();
  // 侧栏宽度：先落回上次的位置，再绑拖拽，起点才对得上。
  setSideWidth(loadSideWidth(), false);
  bindSideResize();
  store.sortMode = loadSortMode();
  byId<HTMLSelectElement>('session-sort').value = store.sortMode;
  byId<HTMLSelectElement>('session-filter').value = store.sessionFilter;
  const storedSide = localStorage.getItem('opensay.sidebarCollapsed');
  // 首次启动且窗口窄：先自动折叠，但**不写回偏好**——
  // 否则「在窄窗口开一次」会把侧栏永久藏起来，之后换宽窗口也回不来。
  setCollapsed(
    storedSide === '1' ? true : storedSide === '0' ? false : window.innerWidth < 900,
    false,
  );
  bindAutoCollapse();
  store.autoSpeak = localStorage.getItem('opensay.autoSpeak') === '1';
  byId('btn-speak').classList.toggle('on', store.autoSpeak);
  byId('btn-speak').setAttribute('aria-pressed', String(store.autoSpeak));
  applyMode('coach');

  bindEvents();
  // 设置页切换界面语言时由设置模块派发事件，这里统一处理重绘。
  document.addEventListener('opensay:ui-lang', (e) => {
    const lang = (e as CustomEvent<string>).detail as Lang;
    switchLang(lang);
    // 界面语言也是「小译 / 点评 / 复盘」的说话语言：同步落盘，CLI 与提示词立刻跟上。
    if (desktopReady) {
      void api.saveUiLanguage(UI_LANGUAGE_BY_LANG[lang]).catch(() => {
        /* 落盘失败不影响界面切换 */
      });
    }
  });
  // 换陪练对象：重绘欢迎页与顶栏，让新角色立刻可见。
  document.addEventListener('opensay:role-change', () => {
    renderHeader();
    refreshRoleSwitch();
    if (document.querySelector('.welcome')) showWelcome();
  });
  // 轨迹页的「看全局」：切到洞察视图并滚到长期进步分节。
  // 轨迹讲的是这一段会话，洞察讲的是全部——两者各说各的，但要能一键互通。
  document.addEventListener('opensay:insights-progress', () => {
    switchView('insights');
    scrollInsightsTo('progress');
  });
  window
    .matchMedia('(prefers-color-scheme: dark)')
    .addEventListener('change', () => {
      if (store.theme === 'system') applyTheme();
    });

  if (desktopReady) {
    const tts = createBrowserTts();
    void onToken((delta) => {
      const target = store.streamTarget;
      if (!target) return;
      if (target.classList.contains('typing')) {
        target.classList.remove('typing');
        target.replaceChildren();
      }
      target.textContent = (target.textContent ?? '') + delta;
      const box = byId('messages');
      box.scrollTop = box.scrollHeight;
    });
    void onChatReset(() => {
      // 后端判定这段说成了中文，要重来一次：先把已经显示的半句清掉。
      const target = store.streamTarget;
      if (!target) return;
      target.textContent = '';
      const box = byId('messages');
      box.scrollTop = box.scrollHeight;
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

  // 供应商注册表由后端下发；取不到就用界面里的兜底表，不阻断启动。
  try {
    setProviderInfos(await api.listProviders());
  } catch {
    /* 保留兜底表 */
  }

  // 角色注册表同理：谁在跟你说话、什么关系、可以聊什么。
  try {
    setRoleInfos(await api.listRoles());
    // 欢迎页先于注册表渲染，这里补一次——否则开场话题会停在兜底模板上。
    if (document.querySelector('.welcome')) showWelcome();
  } catch {
    /* 保留兜底表 */
  }

  // 等级与奖牌：启动就算一次，侧栏一开始就有东西看。
  void refreshAwards();

  try {
    store.config = await api.config();
    // 界面语言以共享配置为准：换台机器打开也保持一致（本机偏好只影响主题）。
    const fromConfig = langOfUiLanguage(store.config?.app?.ui_language);
    if (fromConfig) switchLang(fromConfig);
    renderModel();
    renderGoal();
    renderMic();
    // 配置到位后重画欢迎页：角色选择器高亮、关系说明与开场话题都依赖
    // config.app.role。早先那次重画发生在 store.config 还是 null 的时候，
    // 于是永远退回默认的老师——标题栏说「跟小卡练」，卡片却亮着格瑞。
    if (document.querySelector('.welcome')) showWelcome();
  } catch (e) {
    renderModel();
    renderMic();
    system(t('app.configLoadFailed', { msg: errorMessage(e) }));
  }

  const warnings = await api.startupWarnings().catch(() => [] as string[]);
  const banner = byId('startup-banner');
  banner.replaceChildren(...warnings.map((warning) => el('div', 'startup-warning', warning)));
  banner.classList.toggle('hidden', warnings.length === 0);
  // 模型端点连不上 = 一句话都练不了。启动时先探一次 TCP，别等用户打完再报错。
  void warnIfModelUnreachable();

  try {
    await refreshSessions();
  } catch (e) {
    system(t('sessions.loadFailed', { msg: errorMessage(e) }));
  }

  const activeId = localStorage.getItem(ACTIVE_KEY);
  const active = store.sessions.find((s) => s.id === activeId);
  if (active) {
    await openSession(active);
  } else {
    try {
      store.snapshot = await api.snapshot();
      renderHeader();
      renderTimeline();
    } catch {
      store.snapshot = null;
    }
  }
  renderHeader();
  renderGoal();
  updateSendState();
  byId<HTMLTextAreaElement>('input').focus();

  // 侧栏的智能评估：启动就评估一次。还没练过时后端会直接拒绝，
  // 那是正常状态，安静收起来，别在侧栏摆一条报错。
  void refreshAssessment(false, true);
}

void boot();
