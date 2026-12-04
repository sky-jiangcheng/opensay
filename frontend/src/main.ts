/**
 * Phase 1 前端入口。UI 尚未落地，这里只挂载镜像模块供构建/调试：
 * 把核心能力暴露到 window，后续 UI 可直接调用而不重复实现规则。
 */
import { validateConfig } from './config/schema';
import { PracticeMachine, StateError } from './state/machine';
import { parseReport, verdictOf, weightedTotal } from './state/scoring';
import { createBrowserTts } from './tts/browser';
import type { Config } from './types/config';
import './app';
import './styles.css';

export interface OpenSayBridge {
  validateConfig: typeof validateConfig;
  createMachine: (config: Config) => PracticeMachine;
  parseReport: typeof parseReport;
  verdictOf: typeof verdictOf;
  weightedTotal: typeof weightedTotal;
  createBrowserTts: typeof createBrowserTts;
  StateError: typeof StateError;
}

declare global {
  interface Window {
    opensay?: OpenSayBridge;
  }
}

window.opensay = {
  validateConfig,
  createMachine: (config) => new PracticeMachine(config.correction.thresholds),
  parseReport,
  verdictOf,
  weightedTotal,
  createBrowserTts,
  StateError,
};
