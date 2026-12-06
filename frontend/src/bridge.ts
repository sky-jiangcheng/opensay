/**
 * Tauri 命令与事件的薄封装。
 * 只做类型约束和错误归一化，不含业务规则——规则全部在 Rust core。
 */
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getVersion } from '@tauri-apps/api/app';
import type {
  AsrEngine,
  Config,
  Persona,
  ProviderId,
  TtsEngine,
} from './types/config';
import type {
  AsrResult,
  ChatMessage,
  ErrorPayload,
  LanStatus,
  MachineSnapshot,
  MistakeItem,
  ProgressOverview,
  Session,
  SessionExport,
  SessionFilter,
  SessionHistory,
  SessionSort,
} from './types/desktop';
import type { TtsRequest } from './types/tts';

type CommandArgs = Record<string, unknown>;

/** 保留后端错误码与可重试标记，UI 可据此决定是否显示“重试”。 */
export class ApiError extends Error {
  readonly code: string;
  readonly retryable: boolean;

  constructor(message: string, code = 'internal', retryable = false) {
    super(message);
    this.name = 'ApiError';
    this.code = code;
    this.retryable = retryable;
  }
}

function toError(e: unknown): ApiError {
  if (e && typeof e === 'object') {
    const payload = e as Partial<ErrorPayload>;
    if (typeof payload.message === 'string') {
      return new ApiError(payload.message, payload.code ?? 'internal', !!payload.retryable);
    }
  }
  return new ApiError(String(e), 'internal', false);
}

async function call<T>(name: string, args: CommandArgs = {}): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (e) {
    throw toError(e);
  }
}

export const desktopReady = isTauri();

/**
 * 版本兜底常量。只在拿不到运行时版本时用（浏览器预览、单测）。
 * 真机上界面显示的版本来自 Tauri 运行时，与 src-tauri/tauri.conf.json 同源，
 * 不会再出现「安装包 0.4.0、界面写着 0.3.0」这种错位。
 */
export const APP_VERSION = '0.5.0';

/** 取应用版本：真机读运行时，非桌面环境返回兜底常量。 */
export async function appVersion(): Promise<string> {
  if (!desktopReady) return APP_VERSION;
  try {
    const v = await getVersion();
    return typeof v === 'string' && v ? v : APP_VERSION;
  } catch {
    return APP_VERSION;
  }
}

export const api = {
  config: () => call<Config>('get_config'),
  startupWarnings: () => call<string[]>('startup_warnings'),
  snapshot: () => call<MachineSnapshot>('get_snapshot'),

  startSession: (topic: string) => call<Session>('start_session', { topic }),
  listSessions: (limit: number, sort: SessionSort, filter: SessionFilter) =>
    call<Session[]>('list_sessions', { limit, sort, filter }),
  searchSessions: (query: string, limit: number, sort: SessionSort, filter: SessionFilter) =>
    call<Session[]>('search_sessions', { query, limit, sort, filter }),
  setSessionPinned: (sessionId: string, pinned: boolean) =>
    call<Session>('set_session_pinned', { sessionId, pinned }),
  renameSession: (sessionId: string, topic: string) =>
    call<Session>('rename_session', { sessionId, topic }),
  deleteSession: (sessionId: string) => call<void>('delete_session', { sessionId }),
  exportSession: (sessionId: string, format: 'markdown' | 'json') =>
    call<SessionExport>('export_session', { sessionId, format }),
  restoreSession: (sessionId: string) =>
    call<MachineSnapshot>('restore_session', { sessionId }),
  getSession: (sessionId: string) => call<Session>('get_session', { sessionId }),
  listMistakes: (below: number, limit: number) =>
    call<MistakeItem[]>('list_mistakes', { below, limit }),

  submit: () => call<MachineSnapshot>('submit_answer'),
  cancelSubmit: () => call<MachineSnapshot>('cancel_submit'),
  recordMessage: (role: 'user' | 'assistant', content: string) =>
    call<void>('record_message', { role, content }),
  sessionHistory: (sessionId: string) =>
    call<SessionHistory>('get_session_history', { sessionId }),
  score: (topic: string, answer: string) =>
    call<MachineSnapshot>('score_answer', { topic, answer }),
  chat: (history: ChatMessage[]) => call<string>('chat_stream', { history }),
  nextTurn: (prompt?: string) => call<MachineSnapshot>('next_turn', { prompt: prompt ?? null }),
  reset: () => call<MachineSnapshot>('reset_practice'),

  configure: (args: {
    provider: ProviderId;
    modelId: string;
    apiKey?: string | null;
    baseUrl?: string | null;
    temperature?: number | null;
    chatModelId?: string | null;
    chatTemperature?: number | null;
  }) => call<Config>('configure_provider', args),

  savePreferences: (args: {
    persona: Persona;
    confirmScore: number;
    autoPassScore: number;
    maxAttempts: number;
    ttsEnabled: boolean;
    ttsEngine: TtsEngine;
    asrEnabled: boolean;
    asrEngine: AsrEngine;
    asrLanguage?: string | null;
  }) => call<Config>('save_preferences', args),

  progressOverview: (limit = 200) =>
    call<ProgressOverview>('progress_overview', { limit }),

  speak: (text: string) => call<void>('tts_speak', { text }),

  /** 识别 base64 音频（http / custom 引擎）。浏览器引擎走 WebView 内识别。 */
  transcribe: (audio: string) => call<AsrResult>('asr_transcribe', { audio }),

  lanStatus: () => call<LanStatus>('lan_status'),
  lanStart: () => call<LanStatus>('lan_start'),
  lanStop: () => call<LanStatus>('lan_stop'),
};

/** 订阅流式 token。返回取消订阅函数。 */
export async function onToken(cb: (delta: string) => void): Promise<() => void> {
  return listen<string>('opensay://token', (e) => cb(e.payload));
}

/** 订阅浏览器 TTS 请求（Rust 侧 engine=browser 时推送）。 */
export async function onTts(cb: (req: TtsRequest) => void): Promise<() => void> {
  return listen<TtsRequest>('opensay://tts', (e) => cb(e.payload));
}

/** 订阅 HTTP TTS 音频（base64）。 */
export async function onTtsAudio(cb: (b64: string) => void): Promise<() => void> {
  return listen<string>('opensay://tts-audio', (e) => cb(e.payload));
}
