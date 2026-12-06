/** 标签映射：把后端的稳定取值翻译成当前语言的文案。未知取值原样返回。 */
import { t } from '../i18n';
import type { ProviderId } from '../types/config';

export interface ProviderSpec {
  id: ProviderId;
  baseUrl?: string;
  needsKey: boolean;
}

/** 设置面板里可选的供应商；baseUrl 为切换供应商时的默认端点。 */
export const PROVIDERS: ProviderSpec[] = [
  { id: 'ollama', baseUrl: 'http://127.0.0.1:11434/v1', needsKey: false },
  { id: 'deepseek', baseUrl: 'https://api.deepseek.com/v1', needsKey: true },
  { id: 'openai', baseUrl: 'https://api.openai.com/v1', needsKey: true },
  { id: 'azure', needsKey: true },
  { id: 'moonshot', baseUrl: 'https://api.moonshot.cn/v1', needsKey: true },
  { id: 'zhipu', baseUrl: 'https://open.bigmodel.cn/api/paas/v4', needsKey: true },
  {
    id: 'dashscope',
    baseUrl: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    needsKey: true,
  },
  { id: 'custom', needsKey: false },
];

const PROVIDER_LABEL_KEYS: Partial<Record<ProviderId, string>> = {
  ollama: 'provider.ollama',
  moonshot: 'provider.moonshot',
  zhipu: 'provider.zhipu',
  dashscope: 'provider.dashscope',
  custom: 'provider.custom',
};

export function providerLabel(id: string): string {
  const key = PROVIDER_LABEL_KEYS[id as ProviderId];
  return key ? t(key) : id;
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
};

/** 后端维度名仍是中文；已知名称按当前语言展示，自定义维度保持原样。 */
export function dimensionLabel(name: string): string {
  const key = DIM_KEYS[name.trim()];
  return key ? t(key) : name;
}
