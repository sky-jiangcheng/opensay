/**
 * 设置面板：模型、阈值、语音与局域网开关。
 */
import { api } from '../bridge';
import { getLang, t } from '../i18n';
import { byId } from '../lib/dom';
import { PROVIDERS } from '../lib/labels';
import { store, thresholds } from '../state/store';
import type { AsrEngine, Persona, ProviderId, TtsEngine } from '../types/config';
import { errorMessage, system } from './messages';
import { refreshLan } from './lan';
import { renderGoal, renderHeader, renderModel } from './shell';
import { renderMic } from './voice';

function setFormError(text: string): void {
  const node = byId('f-error');
  node.textContent = text;
  node.classList.toggle('hidden', !text);
}

export function openSettings(): void {
  const config = store.config;
  byId<HTMLSelectElement>('f-provider').value = config?.model.provider ?? 'custom';
  byId<HTMLInputElement>('f-model').value = config?.model.model_id ?? '';
  byId<HTMLInputElement>('f-key').value = '';
  byId<HTMLInputElement>('f-url').value = config?.model.base_url ?? '';
  byId<HTMLInputElement>('f-temp').value = String(config?.model.temperature ?? 0.3);
  byId<HTMLInputElement>('f-chat-model').value = config?.model.chat?.model_id ?? '';
  byId<HTMLInputElement>('f-chat-temp').value = '';

  const limits = thresholds(store.config);
  byId<HTMLSelectElement>('f-persona').value =
    config?.correction?.persona ?? config?.app.persona ?? 'encouraging';
  byId<HTMLInputElement>('f-confirm').value = String(limits.confirm);
  byId<HTMLInputElement>('f-auto').value = String(limits.auto);
  byId<HTMLInputElement>('f-max').value = String(limits.max);
  byId<HTMLInputElement>('f-tts-enabled').checked = config?.tts?.enabled !== false;
  setSelect('f-tts-engine', config?.tts?.engine ?? 'browser', 'browser');
  byId<HTMLInputElement>('f-asr-enabled').checked = config?.asr?.enabled !== false;
  setSelect('f-asr-engine', config?.asr?.engine ?? 'browser', 'browser');
  setSelect('f-asr-lang', config?.asr?.language ?? '', '');

  byId<HTMLSelectElement>('f-theme').value = store.theme;
  byId<HTMLSelectElement>('f-ui-lang').value = getLang();
  setFormError('');
  byId('settings-mask').classList.remove('hidden');
  void refreshLan();
  byId<HTMLInputElement>('f-model').focus();
}

/** 下拉兜底：配置里出现当前 UI 未提供的引擎时，回退到可用项。 */
function setSelect(id: string, value: string, fallback: string): void {
  const select = byId<HTMLSelectElement>(id);
  const exists = Array.from(select.options).some((opt) => opt.value === value);
  select.value = exists ? value : fallback;
}

export function closeSettings(): void {
  byId('settings-mask').classList.add('hidden');
  setFormError('');
}

export async function saveSettings(): Promise<void> {
  const provider = byId<HTMLSelectElement>('f-provider').value as ProviderId;
  const modelId = byId<HTMLInputElement>('f-model').value.trim();
  if (!modelId) {
    setFormError(t('settings.needModel'));
    return;
  }
  const num = (id: string): number | null => {
    const raw = byId<HTMLInputElement>(id).value.trim();
    if (!raw) return null;
    const v = Number(raw);
    return Number.isFinite(v) ? v : null;
  };
  const str = (id: string): string | null => byId<HTMLInputElement>(id).value.trim() || null;
  const int = (id: string, fallback: number): number => {
    const raw = byId<HTMLInputElement>(id).value.trim();
    const value = Number(raw);
    return raw && Number.isFinite(value) ? Math.trunc(value) : fallback;
  };

  const confirmScore = int('f-confirm', 85);
  const autoPassScore = int('f-auto', 90);
  const maxAttempts = int('f-max', 3);
  if (confirmScore < 0 || confirmScore > 100 || autoPassScore < 0 || autoPassScore > 100) {
    setFormError(t('settings.thresholdRange'));
    return;
  }
  if (confirmScore > autoPassScore) {
    setFormError(t('settings.confirmAboveAuto'));
    return;
  }
  if (maxAttempts < 1) {
    setFormError(t('settings.maxAttemptsMin'));
    return;
  }

  try {
    store.config = await api.configure({
      provider,
      modelId,
      apiKey: str('f-key'),
      baseUrl: str('f-url'),
      temperature: num('f-temp'),
      chatModelId: str('f-chat-model'),
      chatTemperature: num('f-chat-temp'),
    });
    store.config = await api.savePreferences({
      persona: byId<HTMLSelectElement>('f-persona').value as Persona,
      confirmScore,
      autoPassScore,
      maxAttempts,
      ttsEnabled: byId<HTMLInputElement>('f-tts-enabled').checked,
      ttsEngine: byId<HTMLSelectElement>('f-tts-engine').value as TtsEngine,
      asrEnabled: byId<HTMLInputElement>('f-asr-enabled').checked,
      asrEngine: byId<HTMLSelectElement>('f-asr-engine').value as AsrEngine,
      asrLanguage: str('f-asr-lang'),
    });
    if (!store.config.tts.enabled) {
      store.autoSpeak = false;
      localStorage.setItem('opensay.autoSpeak', '0');
    }
    closeSettings();
    renderModel();
    renderGoal();
    renderHeader();
    renderMic();
    system(t('settings.saved'));
  } catch (e) {
    setFormError(errorMessage(e));
  }
}

/** 切换供应商时清空端点与密钥输入，避免旧值被误当成新供应商的配置。 */
export function onProviderChange(providerId: ProviderId): void {
  const spec = PROVIDERS.find((p) => p.id === providerId);
  const url = byId<HTMLInputElement>('f-url');
  const key = byId<HTMLInputElement>('f-key');
  url.value = spec?.baseUrl ?? '';
  url.placeholder = spec?.baseUrl ?? 'https://…/v1';
  key.value = '';
  key.placeholder = spec?.needsKey === false ? t('settings.noKey') : 'sk-…';
  setFormError('');
}
