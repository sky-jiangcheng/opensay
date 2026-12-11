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
  Language,
  Persona,
  ProviderId,
  ProviderInfo,
  RoleId,
  RoleInfo,
  TtsEngine,
  UiLanguage,
} from './types/config';
import type {
  AsrResult,
  BoostReply,
  ChatMessage,
  CoachTurn,
  ErrorPayload,
  LanStatus,
  LevelAssessment,
  MachineSnapshot,
  MistakeItem,
  ProgressOverview,
  ScoreReport,
  Session,
  SessionExport,
  SessionFilter,
  SessionHistory,
  SessionMode,
  SessionReview,
  SessionSort,
  TranslateReply,
  WordEntry,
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
export const APP_VERSION = '1.2.8';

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

  startSession: (topic: string, role?: RoleId | null, mode?: SessionMode | null) =>
    call<Session>('start_session', { topic, role: role ?? null, mode: mode ?? null }),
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
  recordMessage: (
    role: 'user' | 'assistant' | 'hint' | 'translation' | 'upgrade' | 'polished',
    content: string,
  ) => call<void>('record_message', { role, content }),
  sessionHistory: (sessionId: string) =>
    call<SessionHistory>('get_session_history', { sessionId }),
  score: (topic: string, answer: string, mode?: SessionMode | null) =>
    call<MachineSnapshot>('score_answer', { topic, answer, mode: mode ?? null }),

  /**
   * 直接应用结构化打分（不调模型）。
   *
   * 陪练走 `coachTurn` 一次拿到报告后，用它把报告投进状态机与历史，
   * 避免再为落库多跑一次模型。
   */
  applyScore: (
    report: ScoreReport,
    topic?: string | null,
    answer?: string | null,
    mode?: SessionMode | null,
  ) =>
    call<MachineSnapshot>('apply_score', {
      report,
      topic: topic ?? null,
      answer: answer ?? null,
      mode: mode ?? null,
    }),

  /**
   * 陪练一次交互：同一次调用拿到打分与对方角色接话。
   *
   * 原本打分与接话是两次往返（`score` + `chat`），用户要等两次推理；
   * 现在分数、评语、升级表达与老师回复一次返回。
   */
  coachTurn: (topic: string, answer: string, recent?: string | null) =>
    call<CoachTurn>('coach_turn', { topic, answer, recent: recent ?? null }),

  /** 给老师的反馈消息（英语）：带上这一轮的评分，措辞由后端统一生成。 */
  coachFeedbackMessage: (topic: string, answer: string) =>
    call<string>('coach_feedback_message', { topic, answer }),

  /** 中文提示：陪练里那个说中文的角色（小译）给这一轮的提示。 */
  coachHint: (topic: string, answer: string) =>
    call<string>('coach_hint', { topic, answer }),

  /** 角色开口的第一句话（英文），带上话题。 */
  chatOpening: (topic: string) => call<string>('chat_opening', { topic }),

  /** 复盘一段历史对话：整段拆开看，给出亮点、问题与下一步。 */
  analyzeSession: (sessionId: string) =>
    call<SessionReview>('analyze_session', { sessionId }),

  /** 评估当前水平，并给出该跟谁练、练什么的建议。 */
  assessLevel: () => call<LevelAssessment>('assess_level'),

  /** 查词：问一次模型，返回一条词典条目。 */
  defineWord: (word: string) => call<WordEntry>('define_word', { word }),
  chat: (history: ChatMessage[], mode?: SessionMode | null) =>
    call<string>('chat_stream', { history, mode: mode ?? null }),

  /**
   * 翻译模式：把用户这句母语翻成目标语言，贴在气泡下方。
   *
   * 保留为单点翻译能力；翻译模式的对话主链路走 [`translateChat`]，
   * 译文与回复合并成一次调用，避免两者先后不齐。
   */
  translate: (text: string, mode?: SessionMode | null) =>
    call<string>('translate_text', { text, mode: mode ?? null }),

  /**
   * 整句 / 整段翻译：词典面板的「翻译」页用。
   *
   * `intoNative` 由调用方按原文语言判定（含中日韩字符就翻成目标语言，
   * 否则翻成界面语言），后端不猜方向，界面标签与模型指令才一致。
   */
  translatePassage: (text: string, intoNative: boolean) =>
    call<string>('translate_passage', { text, intoNative }),

  /**
   * 翻译模式的一次调用：同时返回译文与角色续聊的回复。
   *
   * 译文与对话合并成一次推理，二者同时回来，不再出现「对话内容先出、
   * 译文反而更晚」的卡顿；也不会把译文混进对话上下文。
   */
  translateChat: (history: ChatMessage[], text: string, mode?: SessionMode | null) =>
    call<TranslateReply>('translate_chat', { history, text, mode: mode ?? null }),

  /**
   * 助力模式的一次调用：同时返回气泡下的更优表达与角色续聊的回复。
   *
   * 用户每发一句，模型一次给出「更高级更地道的表达」并直接续聊，
   * 两件事同源，不会出现表达与对话互相等待。
   */
  boostChat: (history: ChatMessage[], text: string, mode?: SessionMode | null) =>
    call<BoostReply>('boost_chat', { history, text, mode: mode ?? null }),
  polishParagraph: (topic: string, draft: string, previous: string[]) =>
    call<string>('polish_paragraph', { topic, draft, previous }),
  nextTurn: (prompt?: string) => call<MachineSnapshot>('next_turn', { prompt: prompt ?? null }),
  reset: () => call<MachineSnapshot>('reset_practice'),

  /** 供应商注册表：展示名、默认端点、注意事项的唯一来源。 */
  listProviders: () => call<ProviderInfo[]>('list_providers'),

  /** 对话角色注册表：谁在跟你说话、什么关系、可以聊什么。 */
  listRoles: () => call<RoleInfo[]>('list_roles'),

  /** 换陪练对象：写入配置并同步当前会话的角色记录。 */
  setRole: (role: RoleId) => call<Config>('set_role', { role }),

  /** 只探端点通不通（TCP），用于启动时提醒「模型根本没连上」。不花额度。 */
  probeEndpoint: (baseUrl: string) => call<boolean>('probe_endpoint', { baseUrl }),

  /** 拉取供应商可用模型列表；不支持该接口的供应商会返回错误，界面回退到手动输入。 */
  listModels: (baseUrl: string, apiKey?: string | null) =>
    call<string[]>('list_models', { baseUrl, apiKey: apiKey ?? null }),

  /** 一次落盘地保存模型、练习策略与语音设置。 */
  saveSettings: (args: {
    provider: ProviderId;
    modelId: string;
    apiKey?: string | null;
    baseUrl?: string | null;
    temperature?: number | null;
    chatModelId?: string | null;
    chatTemperature?: number | null;
    persona: Persona;
    language?: Language;
    confirmScore: number;
    autoPassScore: number;
    maxAttempts: number;
    ttsEnabled: boolean;
    ttsEngine: TtsEngine;
    asrEnabled: boolean;
    asrEngine: AsrEngine;
    asrLanguage?: string | null;
    role?: RoleId | null;
  }) => call<Config>('save_settings', args),

  configure: (args: {
    provider: ProviderId;
    modelId: string;
    apiKey?: string | null;
    baseUrl?: string | null;
    temperature?: number | null;
    chatModelId?: string | null;
    chatTemperature?: number | null;
  }) => call<Config>('configure_provider', args),

  /** 界面与提示语言：即时落盘（不等整份设置保存）。 */
  saveUiLanguage: (uiLanguage: UiLanguage) =>
    call<Config>('save_ui_language', { uiLanguage }),

  /** 目标语言：连预设评分维度与音色 locale 一起切。 */
  saveTargetLanguage: (targetLanguage: Language) =>
    call<Config>('save_target_language', { targetLanguage }),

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

/**
 * 订阅「流式内容作废」事件。
 *
 * 模型偶尔把话说成中文，后端会作废那一段并重来一次；
 * 界面收到这个事件就该清掉当前气泡，别把半句中文留着。
 */
export async function onChatReset(cb: () => void): Promise<() => void> {
  return listen<void>('opensay://chat-reset', () => cb());
}

/** 订阅浏览器 TTS 请求（Rust 侧 engine=browser 时推送）。 */
export async function onTts(cb: (req: TtsRequest) => void): Promise<() => void> {
  return listen<TtsRequest>('opensay://tts', (e) => cb(e.payload));
}

/** 订阅 HTTP TTS 音频（base64）。 */
export async function onTtsAudio(cb: (b64: string) => void): Promise<() => void> {
  return listen<string>('opensay://tts-audio', (e) => cb(e.payload));
}
