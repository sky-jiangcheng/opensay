/** 配置校验的 TS 镜像。规则须与 core/src/config.rs::validate 保持一致。 */

import type { Config } from '../types/config';

/** 权威 schema 的位置（相对本文件所在目录）。 */
export const CONFIG_SCHEMA_PATH = '../../../config.schema.json';
export const CONFIG_VERSION = '1.0.0';
const WEIGHT_TOLERANCE = 0.01;

function majorVersion(version: string): number | null {
  const head = version.trim().split('.')[0];
  const n = Number.parseInt(head, 10);
  return Number.isFinite(n) ? n : null;
}

/** 供应商预设。规则须与 core/src/providers.rs 保持一致。 */
export const PROVIDERS: Record<
  string,
  { apiKeyRequired: boolean; defaultBaseUrl?: string }
> = {
  ollama: {
    apiKeyRequired: false,
    defaultBaseUrl: 'http://127.0.0.1:11434/v1',
  },
  deepseek: {
    apiKeyRequired: true,
    defaultBaseUrl: 'https://api.deepseek.com/v1',
  },
  openai: {
    apiKeyRequired: true,
    defaultBaseUrl: 'https://api.openai.com/v1',
  },
  azure: { apiKeyRequired: true },
  moonshot: {
    apiKeyRequired: true,
    defaultBaseUrl: 'https://api.moonshot.cn/v1',
  },
  zhipu: {
    apiKeyRequired: true,
    defaultBaseUrl: 'https://open.bigmodel.cn/api/paas/v4',
  },
  dashscope: {
    apiKeyRequired: true,
    defaultBaseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
  },
  custom: { apiKeyRequired: false },
};

function validateEndpoint(
  provider: string | undefined,
  baseUrl: string | undefined,
  modelId: string,
  apiKey: string | undefined,
  temperature: number,
  maxTokens: number,
  timeoutSecs: number,
  field: string,
  errors: string[],
): void {
  const spec = provider ? PROVIDERS[provider] : undefined;
  if (provider && !spec) {
    errors.push(`${field}.provider: 未知供应商 ${provider}`);
  }

  const url = baseUrl ?? spec?.defaultBaseUrl;
  if (!url || !url.trim()) {
    errors.push(`${field}.base_url: 不能为空（或指定 provider 以使用预设端点）`);
  } else if (!url.startsWith('http://') && !url.startsWith('https://')) {
    errors.push(`${field}.base_url: 必须以 http:// 或 https:// 开头`);
  }

  if (!modelId.trim()) {
    errors.push(`${field}.model_id: 不能为空`);
  }
  if (temperature < 0 || temperature > 2) {
    errors.push(`${field}.temperature: 必须在 [0, 2] 区间内`);
  }
  if (maxTokens <= 0) {
    errors.push(`${field}.max_tokens: 必须大于 0`);
  }
  if (timeoutSecs <= 0) {
    errors.push(`${field}.timeout_secs: 必须大于 0`);
  }
  if (spec?.apiKeyRequired && !apiKey) {
    errors.push(`${field}.api_key: 供应商 ${provider} 需要 API Key`);
  }
}

/** 返回错误列表；空数组表示通过。 */
export function validateConfig(config: Config): string[] {
  const errors: string[] = [];

  const actualMajor = majorVersion(config.version);
  if (actualMajor === null) {
    errors.push('version: 必须是 x.y.z 形式的 SemVer');
  } else if (actualMajor > (majorVersion(CONFIG_VERSION) ?? 0)) {
    errors.push(
      `version: ${config.version} 与当前支持的 ${CONFIG_VERSION} 不兼容`,
    );
  }

  if (!config.app.name.trim()) {
    errors.push('app.name: 不能为空');
  }

  const chat = config.model.chat;

  if (!config.model.model_id.trim()) {
    errors.push('model.model_id: 不能为空');
  }

  if (config.model.temperature < 0 || config.model.temperature > 2) {
    errors.push('model.temperature: 必须在 [0, 2] 区间内');
  }

  if (config.model.max_tokens <= 0) {
    errors.push('model.max_tokens: 必须大于 0');
  }

  if (config.model.timeout_secs <= 0) {
    errors.push('model.timeout_secs: 必须大于 0');
  }

  validateEndpoint(
    config.model.provider,
    config.model.base_url,
    config.model.model_id,
    config.model.api_key,
    config.model.temperature,
    config.model.max_tokens,
    config.model.timeout_secs,
    'model',
    errors,
  );

  if (chat) {
    validateEndpoint(
      chat.provider ?? config.model.provider,
      chat.base_url,
      chat.model_id ?? config.model.model_id,
      chat.api_key ?? config.model.api_key,
      chat.temperature ?? config.model.temperature,
      chat.max_tokens ?? config.model.max_tokens,
      chat.timeout_secs ?? config.model.timeout_secs,
      'model.chat',
      errors,
    );
  }

  const dims = config.correction.rubric.dimensions;
  if (dims.length === 0) {
    errors.push('correction.rubric.dimensions: 至少需要一个评分维度');
  }

  let weightSum = 0;
  dims.forEach((dim, i) => {
    if (!dim.name.trim()) {
      errors.push(`correction.rubric.dimensions[${i}].name: 不能为空`);
    }
    if (dim.weight < 0 || dim.weight > 1) {
      errors.push(`correction.rubric.dimensions[${i}].weight: 必须在 [0, 1] 区间内`);
    }
    weightSum += dim.weight;
  });

  if (dims.length > 0 && Math.abs(weightSum - 1) > WEIGHT_TOLERANCE) {
    errors.push(
      `correction.rubric.dimensions: 权重之和应为 1.0（容差 ${WEIGHT_TOLERANCE}），当前为 ${weightSum.toFixed(4)}`,
    );
  }

  const th = config.correction.thresholds;
  if (th.confirm_score > 100 || th.auto_pass_score > 100) {
    errors.push('correction.thresholds: 分数阈值必须在 [0, 100] 区间内');
  }
  if (th.confirm_score > th.auto_pass_score) {
    errors.push('correction.thresholds: confirm_score 必须小于或等于 auto_pass_score');
  }
  if (th.max_attempts < 1) {
    errors.push('correction.thresholds.max_attempts: 必须至少为 1');
  }

  if (!config.persistence.db_path.trim()) {
    errors.push('persistence.db_path: 不能为空');
  }

  return errors;
}
