/** 标签映射：把后端的稳定取值翻译成当前语言的文案。未知取值原样返回。 */
import { t } from '../i18n';
import type { ProviderId, ProviderInfo } from '../types/config';

export interface ProviderSpec {
  id: ProviderId;
  baseUrl?: string;
  needsKey: boolean;
}

/**
 * 供应商的本地文案表。
 *
 * 结构（默认端点、是否要 Key）来自后端注册表 `list_providers`；
 * 这里只负责「怎么称呼、怎么提醒」这类界面文案，好让中英文各自通顺。
 */
const PROVIDER_COPY: Record<
  ProviderId,
  { label: string; note: string; labelEn: string; noteEn: string }
> = {
  ollama: {
    label: 'Ollama（本地）',
    labelEn: 'Ollama (Local)',
    note: '本地推理，无需鉴权；模型名需与 ollama list 一致',
    noteEn: 'Local inference, no key needed; model name must match ollama list',
  },
  deepseek: {
    label: 'DeepSeek',
    labelEn: 'DeepSeek',
    note: '需要 API Key；打分建议固定低温度',
    noteEn: 'API key required; keep temperature low for scoring',
  },
  openai: {
    label: 'OpenAI',
    labelEn: 'OpenAI',
    note: '需要 API Key；接口与标准 OpenAI 完全一致',
    noteEn: 'API key required; fully OpenAI-compatible',
  },
  azure: {
    label: 'Azure OpenAI',
    labelEn: 'Azure OpenAI',
    note: '无统一默认端点，需填 deployment 路径',
    noteEn: 'No default endpoint; fill in the deployment path',
  },
  moonshot: {
    label: 'Moonshot（Kimi）',
    labelEn: 'Moonshot (Kimi)',
    note: '需要 API Key',
    noteEn: 'API key required',
  },
  zhipu: {
    label: '智谱 GLM',
    labelEn: 'Zhipu GLM',
    note: '需要 API Key',
    noteEn: 'API key required',
  },
  dashscope: {
    label: '百炼（Qwen）',
    labelEn: 'DashScope (Qwen)',
    note: '需要 API Key；兼容模式走 OpenAI 协议',
    noteEn: 'API key required; OpenAI-compatible mode',
  },
  custom: {
    label: '自定义（OpenAI 兼容）',
    labelEn: 'Custom (OpenAI-compatible)',
    note: '任意 OpenAI 兼容服务，需自行填 base_url 与 model_id',
    noteEn: 'Any OpenAI-compatible service; fill in base_url and model_id yourself',
  },
};

/**
 * 后端注册表下发的供应商信息。
 *
 * 浏览器预览（没有桌面后端）时用兜底表，保证界面照常渲染。
 */
let backendProviders: ProviderInfo[] = [];

const FALLBACK: ProviderInfo[] = (
  ['ollama', 'deepseek', 'openai', 'azure', 'moonshot', 'zhipu', 'dashscope', 'custom'] as const
).map((id) => ({
  id,
  display_name: PROVIDER_COPY[id].label,
  base_url:
    id === 'ollama'
      ? 'http://127.0.0.1:11434/v1'
      : id === 'deepseek'
        ? 'https://api.deepseek.com/v1'
        : id === 'openai'
          ? 'https://api.openai.com/v1'
          : id === 'moonshot'
            ? 'https://api.moonshot.cn/v1'
            : id === 'zhipu'
              ? 'https://open.bigmodel.cn/api/paas/v4'
              : id === 'dashscope'
                ? 'https://dashscope.aliyuncs.com/compatible-mode/v1'
                : null,
  api_key_required: id !== 'ollama' && id !== 'custom',
  supports_streaming: true,
  note: PROVIDER_COPY[id].note,
}));

/** 用后端注册表覆盖本地兜底表。 */
export function setProviderInfos(infos: ProviderInfo[]): void {
  if (infos.length > 0) backendProviders = infos;
}

export function providerInfos(): ProviderInfo[] {
  return backendProviders.length > 0 ? backendProviders : FALLBACK;
}

export function providerInfo(id: string): ProviderInfo | undefined {
  return providerInfos().find((p) => p.id === id);
}

/** 供应商展示名：i18n 文案优先，其次本地兜底，最后用后端展示名。 */
export function providerLabel(id: string): string {
  const key = `provider.${id}`;
  const text = t(key);
  if (text !== key) return text;
  const copy = PROVIDER_COPY[id as ProviderId];
  return copy?.label ?? providerInfo(id)?.display_name ?? id;
}

/** 供应商提示语：i18n 文案优先，其次本地兜底，最后用后端 note。 */
export function providerNote(id: string): string {
  const key = `provider.note.${id}`;
  const text = t(key);
  if (text !== key) return text;
  const copy = PROVIDER_COPY[id as ProviderId];
  return copy?.note ?? providerInfo(id)?.note ?? '';
}

/** 供应商默认端点；没有默认值的（Azure / custom）返回空串。 */
export function providerBaseUrl(id: string): string {
  return providerInfo(id)?.base_url ?? '';
}

const STATE_KEYS: Record<string, string> = {
  idle: 'state.idle',
  awaiting_score: 'state.awaiting_score',
  needs_correction: 'state.needs_correction',
  turn_complete: 'state.turn_complete',
};

export function stateLabel(state: string): string {
  const key = STATE_KEYS[state];
  return key ? t(key) : state;
}

const VERDICT_KEYS: Record<string, string> = {
  auto_passed: 'verdict.auto_passed',
  confirmed: 'verdict.confirmed',
  needs_correction: 'verdict.needs_correction',
};

const VERDICT_TONE: Record<string, string> = {
  auto_passed: 'good',
  confirmed: 'warn',
  needs_correction: 'bad',
};

/** 判定文案 + 配色档位；未知取值回退原值。 */
export function verdictLabel(verdict: string): { text: string; tone: string } {
  const key = VERDICT_KEYS[verdict];
  return { text: key ? t(key) : verdict, tone: VERDICT_TONE[verdict] ?? 'warn' };
}

const ACTION_KEYS: Record<string, string> = {
  submit: 'action.submit',
  score: 'action.score',
  next_turn: 'action.next_turn',
  reset: 'action.reset',
  restore: 'action.restore',
  start: 'action.start',
};

export function actionLabel(action: string): string {
  const key = ACTION_KEYS[action];
  return key ? t(key) : action;
}

const DIM_KEYS: Record<string, string> = {
  语法: 'dim.grammar',
  用词地道性: 'dim.natural',
  句式多样性: 'dim.variety',
  连贯性: 'dim.coherence',
  // 日语 / 德语 / 西语预置的维度名：界面是英文或德文时不该露出中文。
  语法与助词: 'dim.jaGrammar',
  敬语与文体: 'dim.jaRegister',
  用词与搭配: 'dim.jaWording',
  连贯与自然度: 'dim.jaFlow',
  '语法：格与性': 'dim.deCase',
  语序与从句: 'dim.deWordOrder',
  用词与语域: 'dim.register',
  动词变位与式: 'dim.esConjugation',
  'ser/estar 与介词': 'dim.esSerEstar',
};

/** 后端维度名仍是中文；已知名称按当前语言展示，自定义维度保持原样。 */
export function dimensionLabel(name: string): string {
  const key = DIM_KEYS[name.trim()];
  return key ? t(key) : name;
}
