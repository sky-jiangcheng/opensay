/**
 * MediaRecorder 录音（Phase 2.5）：仅在 http / custom 识别引擎下使用。
 *
 * 浏览器引擎直接用 Web Speech API，不需要先录成文件；这里负责采集一段音频，
 * 交给 Rust 侧的 `asr_transcribe` 调 `/audio/transcriptions`。
 */
import { t } from '../i18n';

export interface Recorder {
  /** 停止录音并返回音频 Blob。 */
  stop(): Promise<Blob>;
  /** 放弃录音并释放麦克风。 */
  cancel(): void;
}

function pickMimeType(): string | undefined {
  if (typeof MediaRecorder === 'undefined') return undefined;
  const candidates = ['audio/webm;codecs=opus', 'audio/webm', 'audio/mp4'];
  return candidates.find((type) => MediaRecorder.isTypeSupported(type));
}

export async function startRecording(): Promise<Recorder> {
  if (typeof MediaRecorder === 'undefined') {
    throw new Error(t('recorder.unsupported'));
  }
  if (!navigator.mediaDevices?.getUserMedia) {
    throw new Error(t('recorder.noMic'));
  }

  const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  const mimeType = pickMimeType();
  const recorder = new MediaRecorder(stream, mimeType ? { mimeType } : undefined);
  const chunks: Blob[] = [];
  let done = false;

  recorder.ondataavailable = (event) => {
    if (event.data.size > 0) chunks.push(event.data);
  };
  recorder.start();

  const cleanup = () => {
    for (const track of stream.getTracks()) track.stop();
  };

  return {
    stop: () =>
      new Promise<Blob>((resolve, reject) => {
        if (done) {
          reject(new Error(t('recorder.ended')));
          return;
        }
        recorder.onstop = () => {
          done = true;
          cleanup();
          resolve(new Blob(chunks, { type: recorder.mimeType || mimeType || 'audio/webm' }));
        };
        if (recorder.state === 'inactive') {
          done = true;
          cleanup();
          resolve(new Blob(chunks, { type: recorder.mimeType || mimeType || 'audio/webm' }));
          return;
        }
        try {
          recorder.stop();
        } catch (e) {
          done = true;
          cleanup();
          reject(e);
        }
      }),
    cancel: () => {
      done = true;
      recorder.onstop = null;
      if (recorder.state !== 'inactive') recorder.stop();
      cleanup();
    },
  };
}

/** Blob → base64（去掉 data URL 前缀），供 Tauri 命令传输。 */
export async function blobToBase64(blob: Blob): Promise<string> {
  const buffer = await blob.arrayBuffer();
  const bytes = new Uint8Array(buffer);
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}
