/** 朗读请求，与 core/src/tts.rs 的 TtsRequest 一一对应。 */

export interface TtsRequest {
  text: string;
  /** 音色标识；不传则使用浏览器默认音色。 */
  voice?: string | null;
  /** 语速，[0.5, 2.0]，1.0 为原速。 */
  rate: number;
  /** 音高，[0.5, 2.0]。 */
  pitch: number;
}

/** Rust 侧推送的 TTS 事件。 */
export const TTS_EVENT = 'opensay://tts';

/** Rust 侧推送的 TTS 音频事件（base64）。 */
export const TTS_AUDIO_EVENT = 'opensay://tts-audio';
