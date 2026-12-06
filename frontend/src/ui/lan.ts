/**
 * 局域网同步：只读地把配置暴露给同网段的设备。
 */
import { api, desktopReady } from '../bridge';
import { t } from '../i18n';
import { byId } from '../lib/dom';
import { store } from '../state/store';
import { errorMessage } from './messages';

export async function refreshLan(): Promise<void> {
  if (!desktopReady) {
    byId('lan-box').classList.add('hidden');
    return;
  }
  try {
    store.lanStatus = await api.lanStatus();
  } catch {
    store.lanStatus = null;
  }
  renderLan();
}

export function renderLan(): void {
  const running = !!store.lanStatus?.running;
  byId('lan-status').textContent = running ? t('lan.running') : t('lan.offLocal');
  const state = byId('lan-state');
  state.textContent = running ? 'ON' : 'OFF';
  state.classList.toggle('on', running);
  byId('lan-detail').classList.toggle('hidden', !running);
  byId('lan-url').textContent = store.lanStatus?.url ?? '';
  byId('lan-code').textContent = store.lanStatus?.code ?? '';
  byId<HTMLButtonElement>('btn-lan-start').disabled = running;
  byId<HTMLButtonElement>('btn-lan-stop').disabled = !running;
  byId<HTMLButtonElement>('btn-lan-copy').disabled = !running;
}

export async function toggleLan(start: boolean): Promise<void> {
  const note = byId('lan-note');
  try {
    store.lanStatus = start ? await api.lanStart() : await api.lanStop();
    renderLan();
    note.textContent = start ? t('lan.started') : t('lan.stopped');
  } catch (e) {
    note.textContent = t('lan.failed', { msg: errorMessage(e) });
  }
}

export async function copyLan(): Promise<void> {
  if (!store.lanStatus?.running || !store.lanStatus.url) return;
  const text = `${store.lanStatus.url}/snapshot?code=${store.lanStatus.code ?? ''}`;
  try {
    await navigator.clipboard.writeText(text);
    byId('lan-note').textContent = t('lan.copied');
  } catch {
    byId('lan-note').textContent = t('lan.copyFailed', { url: text });
  }
}
