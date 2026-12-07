/**
 * 浏览器 TTS（P0）：Web Speech API，零配置。
 *
 * Rust 侧的 `tts_speak` 命令在 `browser` 引擎下会发出 `opensay://tts` 事件，
 * 合成必须在 WebView 内完成，因此这里负责监听并调用 SpeechSynthesis。
 *
 * 用法：
 * ```ts
 * const tts = createBrowserTts();
 * tts.listen();
 * // 之后任意时刻调用 invoke('tts_speak', { text }) 即可朗读
 * ```
 */

import { localeOf } from '../lib/locale';
import type { TtsRequest } from '../types/tts';
import { TTS_EVENT } from '../types/tts';

/** Web Speech API 的最小类型，避免依赖 DOM 全局类型。 */
interface SpeechSynthesisUtteranceLike {
  text: string;
  lang: string;
  rate: number;
  pitch: number;
  voice: SpeechSynthesisVoiceLike | null;
  onend: (() => void) | null;
  onerror: ((event: unknown) => void) | null;
}

interface SpeechSynthesisVoiceLike {
  name: string;
  lang: string;
}

interface SpeechSynthesisLike {
  cancel(): void;
  speak(utterance: SpeechSynthesisUtteranceLike): void;
  getVoices(): SpeechSynthesisVoiceLike[];
}

interface SpeechSynthesisUtteranceCtor {
  new (text: string): SpeechSynthesisUtteranceLike;
}

// 语种 → BCP-47 的唯一映射在 lib/locale.ts，TTS 与 ASR 共用一份。

export interface BrowserTts {
  /** 开始监听 `opensay://tts` 事件。返回取消监听函数。 */
  listen(): () => void;
  /** 当前浏览器是否支持 SpeechSynthesis。 */
  supported(): boolean;
  /** 手动朗读（用于调试或直接调用）。 */
  speak(request: TtsRequest): void;
}

function resolveSynthesis(): SpeechSynthesisLike | null {
  const global = globalThis as unknown as {
    speechSynthesis?: SpeechSynthesisLike;
  };
  return global.speechSynthesis ?? null;
}

function resolveUtteranceCtor(): SpeechSynthesisUtteranceCtor | null {
  const global = globalThis as unknown as {
    SpeechSynthesisUtterance?: SpeechSynthesisUtteranceCtor;
  };
  return global.SpeechSynthesisUtterance ?? null;
}

/**
 * 创建浏览器 TTS。
 *
 * @param language 配置里的 `app.language`，用于选择语音语种。
 */
export function createBrowserTts(language = 'en'): BrowserTts {
  const lang = localeOf(language) ?? 'en-US';

  const pickVoice = (voices: SpeechSynthesisVoiceLike[], wanted?: string) => {
    if (wanted) {
      const hit = voices.find((v) => v.name === wanted);
      if (hit) return hit;
    }
    return voices.find((v) => v.lang === lang) ?? null;
  };

  const speak = (request: TtsRequest) => {
    const synth = resolveSynthesis();
    const Ctor = resolveUtteranceCtor();
    if (!synth || !Ctor) {
      console.warn('[opensay] 当前环境不支持浏览器 TTS');
      return;
    }

    // 新朗读前先取消上一句，避免叠加
    synth.cancel();

    const utterance = new Ctor(request.text);
    // 后端随请求带来了语种就用它：同一个音色读日语和读英语，发音完全不同。
    utterance.lang = request.lang || lang;
    utterance.rate = request.rate;
    utterance.pitch = request.pitch;
    utterance.voice = pickVoice(synth.getVoices(), request.voice ?? undefined);

    utterance.onerror = (event) => {
      console.warn('[opensay] TTS 朗读失败', event);
    };

    synth.speak(utterance);
  };

  return {
    supported: () => resolveSynthesis() !== null && resolveUtteranceCtor() !== null,
    speak,
    listen: () => {
      const handler = (event: { payload?: unknown }) => {
        if (event?.payload && typeof event.payload === 'object') {
          speak(event.payload as TtsRequest);
        }
      };
      // Tauri v2 的监听入口
      const unlisten = (
        globalThis as unknown as {
          __TAURI__?: { event: { listen: (e: string, cb: (e: { payload?: unknown }) => void) => Promise<() => void> } };
        }
      ).__TAURI__?.event.listen(TTS_EVENT, handler);

      // 监听是异步的，立即返回一个幂等的空取消函数，实际取消由返回的 Promise 决定。
      return typeof unlisten === 'function' ? unlisten : () => {};
    },
  };
}
