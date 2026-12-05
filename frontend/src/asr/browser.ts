/**
 * 浏览器语音识别（Phase 2.5）：Web Speech API，零配置。
 *
 * 与 `tts/browser.ts` 对称：识别在 WebView 内完成，Rust 不参与。
 * 识别结果只作为文本回填输入框，仍由用户确认后走原有提交链路。
 */

interface RecognitionAlternative {
  transcript: string;
}

interface RecognitionResult {
  isFinal: boolean;
  [index: number]: RecognitionAlternative;
}

interface RecognitionResultList {
  length: number;
  [index: number]: RecognitionResult;
}

interface RecognitionEvent {
  resultIndex?: number;
  results: RecognitionResultList;
}

interface RecognitionErrorEvent {
  error?: string;
  message?: string;
}

interface Recognition {
  lang: string;
  continuous: boolean;
  interimResults: boolean;
  onresult: ((event: RecognitionEvent) => void) | null;
  onerror: ((event: RecognitionErrorEvent) => void) | null;
  onend: (() => void) | null;
  start(): void;
  stop(): void;
  abort(): void;
}

interface RecognitionCtor {
  new (): Recognition;
}

export interface BrowserAsrOptions {
  lang: string;
  /** 识别到文本时回调；`isFinal=false` 表示中间结果。 */
  onResult: (text: string, isFinal: boolean) => void;
  onError: (message: string) => void;
  onEnd: () => void;
}

export interface BrowserAsr {
  supported(): boolean;
  start(options: BrowserAsrOptions): void;
  stop(): void;
  abort(): void;
}

function resolveCtor(): RecognitionCtor | null {
  const global = globalThis as unknown as {
    SpeechRecognition?: RecognitionCtor;
    webkitSpeechRecognition?: RecognitionCtor;
  };
  return global.SpeechRecognition ?? global.webkitSpeechRecognition ?? null;
}

function errorText(code: string | undefined): string {
  switch (code) {
    case 'not-allowed':
    case 'service-not-allowed':
      return '麦克风权限被拒绝，请在系统设置中允许访问';
    case 'no-speech':
      return '没有检测到语音，请重试';
    case 'audio-capture':
      return '未找到可用的麦克风';
    case 'network':
      return '语音识别服务网络异常';
    case 'aborted':
      return '';
    default:
      return code ? `语音识别失败：${code}` : '语音识别失败';
  }
}

export function createBrowserAsr(): BrowserAsr {
  let current: Recognition | null = null;

  return {
    supported: () => resolveCtor() !== null,

    start(options) {
      const Ctor = resolveCtor();
      if (!Ctor) {
        options.onError('当前环境不支持浏览器语音识别，请在配置中改用 http 引擎');
        return;
      }
      if (current) return;

      const recognition = new Ctor();
      recognition.lang = options.lang;
      recognition.continuous = false;
      recognition.interimResults = true;

      recognition.onresult = (event) => {
        const start = event.resultIndex ?? 0;
        for (let i = start; i < event.results.length; i += 1) {
          const result = event.results[i];
          const transcript = result?.[0]?.transcript ?? '';
          if (transcript) options.onResult(transcript, result.isFinal);
        }
      };
      recognition.onerror = (event) => {
        const message = errorText(event.error);
        current = null;
        if (message) options.onError(message);
      };
      recognition.onend = () => {
        current = null;
        options.onEnd();
      };

      current = recognition;
      try {
        recognition.start();
      } catch {
        current = null;
        options.onError('无法启动语音识别，请稍后重试');
      }
    },

    stop: () => current?.stop(),
    abort: () => current?.abort(),
  };
}
