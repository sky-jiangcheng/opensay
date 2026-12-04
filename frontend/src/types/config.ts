/** 与 core/src/config.rs 一一对应的配置类型。字段命名遵循 schema 的 snake_case。 */

export type Persona = 'encouraging' | 'strict';
export type Language = 'en' | 'en-US' | 'en-GB';
export type ModelSource = 'local' | 'remote' | 'third-party';
export type TtsEngine = 'browser' | 'edge' | 'openai' | 'azure';
export type ProviderId =
  | 'ollama'
  | 'deepseek'
  | 'openai'
  | 'azure'
  | 'moonshot'
  | 'zhipu'
  | 'dashscope'
  | 'custom';

export interface AppConfig {
  name: string;
  persona: Persona;
  language: Language;
}

/** 对话模型覆盖：只写需要改的字段，其余继承顶层 model。 */
export interface ChatOverride {
  provider?: ProviderId;
  source?: ModelSource;
  base_url?: string;
  model_id?: string;
  /** 敏感字段：导出给客户端时会被剥离。 */
  api_key?: string;
  temperature?: number;
  max_tokens?: number;
  timeout_secs?: number;
}

export interface ModelConfig {
  source: ModelSource;
  /** 供应商预设：提供默认端点 / 鉴权要求 / 流式能力。 */
  provider?: ProviderId;
  base_url: string;
  model_id: string;
  /** 敏感字段：落盘只存密文，导出给客户端时会被剥离。 */
  api_key?: string;
  temperature: number;
  max_tokens: number;
  timeout_secs: number;
  /** 可选的对话模型覆盖。 */
  chat?: ChatOverride;
}

export interface TtsConfig {
  engine: TtsEngine;
  enabled: boolean;
  voice: string | null;
  rate: number;
  pitch: number;
}

export interface RubricDimension {
  name: string;
  weight: number;
}

export interface Rubric {
  dimensions: RubricDimension[];
}

export interface Thresholds {
  confirm_score: number;
  auto_pass_score: number;
  max_attempts: number;
}

export interface CorrectionConfig {
  persona?: Persona;
  rubric: Rubric;
  thresholds: Thresholds;
}

export interface PersistenceConfig {
  db_path: string;
  history_limit: number;
}

export interface Config {
  version: string;
  app: AppConfig;
  model: ModelConfig;
  tts: TtsConfig;
  correction: CorrectionConfig;
  persistence: PersistenceConfig;
}
