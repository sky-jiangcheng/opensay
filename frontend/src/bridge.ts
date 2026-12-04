/**
 * Tauri 命令与事件的薄封装。
 * 只做类型约束和错误归一化，不含业务规则——规则全部在 Rust core。
 */
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { Config, ProviderId } from './types/config';
import type { ChatMessage, ErrorPayload, MachineSnapshot, Session } from './types/desktop';
import type { TtsRequest } from './types/tts';

type CommandArgs = Record<string, unknown>;

function errText(e: unknown): string {
  if (e && typeof e === 'object' && 'message' in e) {
    return String((e as ErrorPayload).message);
  }
  return String(e);
}

async function call<T>(name: string, args: CommandArgs = {}): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (e) {
    throw new Error(errText(e));
  }
}

export const desktopReady = isTauri();

export const api = {
  config: () => call<Config>('get_config'),
  snapshot: () => call<MachineSnapshot>('get_snapshot'),

  startSession: (topic: string) => call<Session>('start_session', { topic }),
  listSessions: (limit: number) => call<Session[]>('list_sessions', { limit }),
  restoreSession: (sessionId: string) =>
    call<MachineSnapshot>('restore_session', { sessionId }),

  submit: () => call<MachineSnapshot>('submit_answer'),
  score: (topic: string, answer: string) =>
    call<MachineSnapshot>('score_answer', { topic, answer }),
  chat: (history: ChatMessage[]) => call<string>('chat_stream', { history }),
  nextTurn: () => call<MachineSnapshot>('next_turn'),

  configure: (args: {
    provider: ProviderId;
    modelId: string;
    apiKey?: string | null;
    baseUrl?: string | null;
    temperature?: number | null;
    chatModelId?: string | null;
    chatTemperature?: number | null;
  }) => call<Config>('configure_provider', args),

  speak: (text: string) => call<void>('tts_speak', { text }),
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
