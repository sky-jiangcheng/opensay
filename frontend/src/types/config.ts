/** 与 core/src/config.rs 一一对应的配置类型。字段命名遵循 schema 的 snake_case。 */

export type Persona = 'encouraging' | 'strict';
export type Language = 'en' | 'en-US' | 'en-GB' | 'ja' | 'de' | 'es';
export type UiLanguage = 'zh-CN' | 'en-US' | 'ja-JP' | 'de-DE' | 'es-ES';
export type ModelSource = 'local' | 'remote' | 'third-party';
export type TtsEngine = 'browser' | 'edge' | 'openai' | 'azure';
export type AsrEngine = 'browser' | 'http' | 'edge' | 'custom';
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
  /** UI and coach-note language; defaults to zh-CN when absent. */
  ui_language?: UiLanguage;
  /** BCP-47 override; falls back to the target language. */
  voice_locale?: string | null;
  /** 当前选择的对话对象；缺省时后端用默认角色（老师）。 */
  role?: RoleId | null;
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
  /** 覆盖流式能力；不填则跟随供应商预设。 */
  streaming?: boolean;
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
  /** 按目标语言指定音色，键为语种代码（en / ja / de / es），缺省回落 voice。 */
  voices?: Record<string, string>;
  rate: number;
  pitch: number;
}

/** 语音识别配置；默认 browser，零配置。 */
export interface AsrConfig {
  engine: AsrEngine;
  enabled: boolean;
  language?: string | null;
  /** http / custom 引擎的识别端点；不填则沿用对话端点。 */
  base_url?: string | null;
  model_id?: string | null;
  /** 敏感字段：导出给客户端时会被剥离。 */
  api_key?: string;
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

/** 可选的对话对象；与后端 core/src/roles.rs 的 RoleId 一一对应。 */
export type RoleId = 'teacher' | 'classmate' | 'mum' | 'dad' | 'friend';

/** 角色注册表下发的只读视图。 */
export interface RoleInfo {
  id: RoleId;
  display_name: string;
  /** 与主角的关系，一句话。 */
  relation: string;
  /** 该角色的场景话题。 */
  topics: string[];
}

export interface ProviderInfo {
  id: ProviderId;
  /** 展示名（后端注册表下发，如「DeepSeek」「百炼（Qwen）」）。 */
  display_name: string;
  /** 默认端点；Azure 与 custom 没有默认值，必须手填。 */
  base_url: string | null;
  api_key_required: boolean;
  supports_streaming: boolean;
  /** 该供应商的注意事项，用于在界面上给出针对性提示。 */
  note: string;
}

export interface Config {
  version: string;
  app: AppConfig;
  model: ModelConfig;
  tts: TtsConfig;
  asr: AsrConfig;
  correction: CorrectionConfig;
  persistence: PersistenceConfig;
}
