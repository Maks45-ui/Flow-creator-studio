import { icon } from './icons';
export interface IntegrationSettings {
  preferences: { autoCheckUpdates: boolean; discordEnabled: boolean };
  discordStatus: string; applicationId: string;
}
export interface UpdateSnapshot {
  status: string; currentVersion: string; version?: string | null; notes?: string | null; error?: string | null;
  downloaded: number; total?: number | null; checkedAt?: number | null;
}
export const initialIntegration: IntegrationSettings = { preferences: { autoCheckUpdates: true, discordEnabled: true }, discordStatus: 'Проверяем подключение…', applicationId: '1583419666335006762' };
export const initialUpdate: UpdateSnapshot = { status: 'idle', currentVersion: '0.7.0', downloaded: 0 };
export const updateBusy = (state: UpdateSnapshot) => ['checking', 'downloading', 'verifying', 'installing'].includes(state.status);
export const updateApplying = (state: UpdateSnapshot) => ['downloading', 'verifying', 'installing'].includes(state.status);
const escape = (value: unknown) => String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]!));
export function updatePanel(state: UpdateSnapshot, desktop: boolean, workActive: boolean): string {
  const title: Record<string, string> = { idle: 'Проверяйте новые версии прямо здесь', checking: 'Проверяем GitHub…', up_to_date: 'У вас последняя версия', available: `Доступна версия ${state.version || ''}`, downloading: 'Скачиваем обновление…', verifying: 'Проверяем подпись…', installing: 'Устанавливаем обновление…', error: 'Не удалось обновить приложение' };
  const percent = state.total ? Math.min(100, state.downloaded / state.total * 100) : null;
  const busy = updateBusy(state);
  return `<div class="update-state" role="status"><span class="integration-symbol">${icon(state.status === 'up_to_date' ? 'check' : 'download')}</span><div><strong>${escape(title[state.status] || title.idle)}</strong><small>${state.checkedAt ? `Последняя проверка: ${new Date(state.checkedAt).toLocaleString('ru-RU')}` : 'Скачиваются только подписанные версии Flow'}</small></div></div>
    ${state.status === 'downloading' || state.status === 'verifying' ? `<div class="engine-progress"><div class="engine-progress-label"><span>${(state.downloaded / 1e6).toFixed(1)} МБ${state.total ? ` / ${(state.total / 1e6).toFixed(1)} МБ` : ''}</span><span>${state.status === 'verifying' ? 'Проверка подлинности' : percent === null ? '' : `${Math.floor(percent)}%`}</span></div><div class="progress-track ${percent === null || state.status === 'verifying' ? 'indeterminate' : ''}"><div style="width:${percent === null || state.status === 'verifying' ? 35 : percent}%"></div></div></div>` : ''}
    ${state.error ? `<p class="integration-error" role="alert">${escape(state.error)}</p>` : ''}
    ${state.notes && state.version ? `<details class="update-notes"><summary>Что нового в ${escape(state.version)}</summary><p>${escape(state.notes)}</p></details>` : ''}
    <div class="integration-actions"><button class="button secondary" data-action="check-updates" ${!desktop || busy ? 'disabled' : ''}>${icon('download')} Проверить обновления</button>${state.version && ['available', 'error'].includes(state.status) ? `<button class="button primary" data-action="install-update" ${!desktop || busy || workActive ? 'disabled' : ''}>${icon('download')} Обновить и перезапустить</button>` : ''}</div>
    ${state.version && workActive ? '<p class="engine-hint">Завершите обучение, установку Kohya и загрузку модели перед обновлением.</p>' : ''}`;
}
export function integrationCards(settings: IntegrationSettings, update: UpdateSnapshot, desktop: boolean, loaded: boolean, workActive: boolean): string {
  return `<section class="card integrations-card"><div class="card-heading"><h3>${icon('download')} Обновления Flow</h3><span class="chip small">Версия ${escape(update.currentVersion)}</span></div>
    <label class="integration-toggle"><span><strong>Автоматически проверять обновления</strong><small>При запуске и каждые 6 часов. Установка — по кнопке с перезапуском.</small></span><input type="checkbox" role="switch" data-integration="autoCheckUpdates" ${settings.preferences.autoCheckUpdates ? 'checked' : ''} ${!desktop || !loaded ? 'disabled' : ''}></label>
    <p class="engine-hint">Обновления доступны всем. Аккаунт GitHub и токен не нужны.</p><div id="update-panel">${updatePanel(update, desktop, workActive)}</div>
    ${!desktop ? '<p class="engine-hint">Обновления доступны в настольной Windows-версии.</p>' : ''}</section>
    <section class="card integrations-card discord-card"><div class="card-heading"><h3>${icon('spark')} Активность в Discord</h3><span class="chip small">Rich Presence</span></div>
    <label class="integration-toggle"><span><strong>Показывать, чем я занимаюсь в Flow</strong><small>Подготовка датасета, загрузка модели и прогресс обучения.</small></span><input type="checkbox" role="switch" data-integration="discordEnabled" ${settings.preferences.discordEnabled ? 'checked' : ''} ${!desktop || !loaded ? 'disabled' : ''}></label>
    <div class="discord-preview"><span class="discord-preview-mark">✦</span><div><small>ИГРАЕТ В ИГРУ</small><strong>Flow creator studio</strong><span>Создаёт LoRA</span></div><span class="chip small">Пример</span></div><p id="discord-state" class="integration-connection" role="status">${escape(desktop ? settings.discordStatus : 'Доступно в настольной Windows-версии')}</p><p class="engine-hint">Нужен запущенный настольный Discord с разрешённой активностью. Имена проектов, изображения и пути не публикуются. Flow подключится повторно, если Discord перезапущен.</p></section>`;
}
