/**
 * OpenSay 桌面聊天界面的装配层。
 *
 * 这里只做三件事：持有共享状态、绑定事件、把各视图接到后端命令上。
 * 业务规则不在这里：打分/判定/落库全在 Rust core，UI 只负责呈现与调用命令。
 */
import { api, desktopReady, onToken, onTts } from './bridge';
import { createBrowserTts } from './tts/browser';
import { applyI18n, getLang, loadLang, setLang, t, type Lang } from './i18n';
import { el, byId } from './lib/dom';
import type { Mode, View } from './lib/types';
import { store } from './state/store';
import type { ProviderId } from './types/config';
import {
  applyTheme,
  cycleTheme,
  loadTheme,
  mountShell,
  renderGoal,
  renderHeader,
  renderModel,
  renderProviderOptions,
  setCollapsed,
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
import { closeMistakes, openMistakes, refreshMistakes } from './ui/mistakes';
import {
  backupAllSessions,
  closeProgress,
  openProgress,
  refreshProgress,
} from './ui/progress';
import { closeSettings, onProviderChange, openSettings, saveSettings } from './ui/settings';
import { renderMic, setMicState, toggleMic } from './ui/voice';
import { copyLan, renderLan, toggleLan } from './ui/lan';

// --- 视图切换 ---------------------------------------------------------------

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
  store.mode = next;
  byId('mode-coach').classList.toggle('active', next === 'coach');
  byId('mode-free').classList.toggle('active', next === 'free');
  byId('mode-coach').setAttribute('aria-pressed', String(next === 'coach'));
  byId('mode-free').setAttribute('aria-pressed', String(next === 'free'));
  renderGoal();
  renderHeader();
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
  setCollapsed(store.collapsed);
  renderProviderOptions();
  renderHeader();
  renderGoal();
  renderSessions();
  renderTimeline();
  renderModel();
  renderMic();
  setMicState(store.micState);
  renderLan();
  updateSendState();

  // 欢迎页没有历史消息，可以随语言重绘；已追加的消息保持原样。
  if (document.querySelector('.welcome')) showWelcome();
  if (!byId('progress-mask').classList.contains('hidden')) void refreshProgress();
  if (!byId('mistakes-mask').classList.contains('hidden')) void refreshMistakes();
}

// --- 事件绑定 ---------------------------------------------------------------

function bindShellEvents(): void {
  byId('btn-collapse').addEventListener('click', () => setCollapsed(!store.collapsed));
  byId('btn-theme').addEventListener('click', cycleTheme);
  byId<HTMLSelectElement>('f-theme').addEventListener('change', (e) => {
    setTheme((e.target as HTMLSelectElement).value as 'system' | 'light' | 'dark');
  });
  byId<HTMLSelectElement>('f-ui-lang').addEventListener('change', (e) => {
    switchLang((e.target as HTMLSelectElement).value as Lang);
  });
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

  const filterChips = Array.from(
    document.querySelectorAll<HTMLButtonElement>('.filter-chip'),
  );
  for (const chip of filterChips) {
    chip.addEventListener('click', () => {
      const next = chip.dataset.filter;
      store.sessionFilter =
        next === 'pinned' || next === 'low_score' || next === 'recent' ? next : 'all';
      for (const c of filterChips) {
        const active = c === chip;
        c.classList.toggle('active', active);
        c.setAttribute('aria-pressed', String(active));
      }
      store.sessionLimit = 50;
      void refreshSessions();
    });
  }
  document.addEventListener('click', () => {
    document.querySelectorAll('.row-menu:not(.hidden)').forEach((n) => n.classList.add('hidden'));
    document
      .querySelectorAll('.row-more[aria-expanded="true"]')
      .forEach((n) => n.setAttribute('aria-expanded', 'false'));
  });
}

function bindModalEvents(): void {
  byId('nav-settings').addEventListener('click', openSettings);
  byId('btn-close-settings').addEventListener('click', closeSettings);
  byId('btn-cancel-settings').addEventListener('click', closeSettings);
  byId('btn-save-settings').addEventListener('click', () => void saveSettings());
  byId('settings-mask').addEventListener('click', (e) => {
    if (e.target === byId('settings-mask')) closeSettings();
  });
  // 切换供应商时清空端点与密钥输入，避免旧值被误当成新供应商的配置。
  byId<HTMLSelectElement>('f-provider').addEventListener('change', (e) => {
    onProviderChange((e.target as HTMLSelectElement).value as ProviderId);
  });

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
}

function bindViewEvents(): void {
  byId('tab-chat').addEventListener('click', () => switchView('chat'));
  byId('tab-timeline').addEventListener('click', () => switchView('timeline'));
  byId('nav-chat').addEventListener('click', () => switchView('chat'));
  byId('nav-timeline').addEventListener('click', () => switchView('timeline'));
  byId('mode-coach').addEventListener('click', () => setMode('coach'));
  byId('mode-free').addEventListener('click', () => setMode('free'));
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
  applyI18n();
  applyTheme();
  store.sortMode = loadSortMode();
  byId<HTMLSelectElement>('session-sort').value = store.sortMode;
  const storedSide = localStorage.getItem('opensay.sidebarCollapsed');
  setCollapsed(storedSide === '1' || (storedSide === null && window.innerWidth < 900));
  store.autoSpeak = localStorage.getItem('opensay.autoSpeak') === '1';
  byId('btn-speak').classList.toggle('on', store.autoSpeak);
  byId('btn-speak').setAttribute('aria-pressed', String(store.autoSpeak));
  byId('mode-coach').setAttribute('aria-pressed', 'true');
  byId('mode-free').setAttribute('aria-pressed', 'false');

  bindEvents();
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
    store.config = await api.config();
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
}

void boot();
