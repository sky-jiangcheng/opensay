/**
 * 语音输入（ASR）：浏览器识别或 http / custom 引擎录音转写。
 * 识别结果只回填输入框，不自动提交。
 */
import { api, desktopReady } from '../bridge';
import { blobToBase64, startRecording } from '../asr/recorder';
import { createBrowserAsr } from '../asr/browser';
import { localeOf } from '../lib/locale';
import { t } from '../i18n';
import { byId } from '../lib/dom';
import type { MicState } from '../lib/types';
import { store } from '../state/store';
import { announce, errorMessage, hideListening, showListening, system } from './messages';
import { updateSendState } from './shell';

/** 识别语种：优先 asr.language，其次 app.voice_locale，最后按目标语言推导 BCP-47。 */
export function asrLanguage(): string {
  const explicit = store.config?.asr?.language;
  if (explicit) return explicit;
  const locale = store.config?.app?.voice_locale;
  if (locale) return locale;
  const target = store.config?.app?.language ?? 'en';
  return localeOf(target) ?? target;
}

export function setMicState(next: MicState): void {
  store.micState = next;
  const btn = byId<HTMLButtonElement>('btn-mic');
  btn.classList.toggle('recording', next !== 'idle');
  btn.disabled = next === 'starting' || next === 'transcribing';
  // 只更新文字节点，保留挂载时插入的麦克风图标（textContent 会清掉 SVG）。
  const label = btn.querySelector('span');
  const text =
    next === 'idle'
      ? t('mic.idle')
      : next === 'starting'
        ? t('mic.preparing')
        : next === 'listening'
          ? t('mic.listening')
          : t('mic.transcribing');
  if (label) label.textContent = text;
  else btn.textContent = text;
  btn.setAttribute('aria-pressed', String(next !== 'idle'));
  // 噗噜只在真正开始听的时候探头，避免和麦克风按钮的状态文案打架。
  if (next === 'listening') showListening();
  else hideListening();
}

/** 根据配置决定是否显示麦克风；浏览器引擎不可用时给出明确提示。 */
export function renderMic(): void {
  const btn = byId<HTMLButtonElement>('btn-mic');
  const asr = store.config?.asr;
  const show = desktopReady && asr?.enabled !== false;
  btn.classList.toggle('hidden', !show);
  if (!show) return;
  if (asr?.engine === 'browser') {
    store.browserAsr ??= createBrowserAsr();
    const supported = store.browserAsr.supported();
    btn.title = supported
      ? t('mic.titleBrowser')
      : t('mic.titleUnsupported');
  } else {
    btn.title = t('mic.titleHttp');
  }
  btn.setAttribute('aria-label', btn.title);
}

/** 把识别文本追加到输入框，保留已有草稿。 */
function appendTranscript(text: string): void {
  const clean = text.trim();
  if (!clean) return;
  const input = byId<HTMLTextAreaElement>('input');
  const gap = input.value.length > 0 && !input.value.endsWith(' ') ? ' ' : '';
  input.value = `${input.value}${gap}${clean}`;
  input.style.height = 'auto';
  input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
  input.focus();
  updateSendState();
}

function startBrowserMic(): void {
  store.browserAsr ??= createBrowserAsr();
  if (!store.browserAsr.supported()) {
    system(t('mic.browserUnsupported'));
    return;
  }
  setMicState('listening');
  store.browserAsr.start({
    lang: asrLanguage(),
    onResult: (text, isFinal) => {
      if (isFinal) appendTranscript(text);
    },
    onError: (message) => {
      setMicState('idle');
      system(message);
    },
    onEnd: () => setMicState('idle'),
  });
}

async function startHttpMic(): Promise<void> {
  setMicState('starting');
  try {
    store.recorder = await startRecording();
    setMicState('listening');
    announce(t('mic.recording'));
  } catch (e) {
    setMicState('idle');
    system(t('mic.recordFailed', { msg: errorMessage(e) }));
  }
}

async function finishHttpMic(): Promise<void> {
  const active = store.recorder;
  store.recorder = null;
  if (!active) return;
  setMicState('transcribing');
  try {
    const blob = await active.stop();
    if (blob.size === 0) throw new Error(t('mic.noAudio'));
    const result = await api.transcribe(await blobToBase64(blob));
    appendTranscript(result.text);
    announce(t('mic.transcribed', { text: result.text }));
  } catch (e) {
    system(t('mic.transcribeFailed', { msg: errorMessage(e) }));
  } finally {
    setMicState('idle');
  }
}

export async function toggleMic(): Promise<void> {
  const asr = store.config?.asr;
  if (!asr || asr.enabled === false) {
    system(t('mic.disabled'));
    return;
  }
  if (store.micState === 'starting' || store.micState === 'transcribing') return;
  if (store.micState === 'listening') {
    if (asr.engine === 'browser') store.browserAsr?.stop();
    else await finishHttpMic();
    return;
  }
  if (asr.engine === 'browser') startBrowserMic();
  else await startHttpMic();
}
