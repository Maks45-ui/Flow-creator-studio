import type { Config } from './model';
import { icon } from './icons';

export interface EngineSnapshot {
  status: 'checking' | 'not_installed' | 'installing' | 'installed' | 'failed' | 'cancelled';
  stage: string;
  step: number;
  steps: number;
  downloadedBytes: number;
  downloadTotal?: number | null;
  logs: string[];
  error?: string | null;
  root: string;
  installDirectory: string;
  defaultInstallDirectory: string;
  python: string;
  scriptsDir: string;
  outputDir: string;
  version: string;
  health?: { torch: string; cudaAvailable: boolean; device?: string | null; problem?: string | null } | null;
  supported: boolean;
}
export const initialEngine: EngineSnapshot = {
  status: 'checking', stage: 'Проверяем среду', step: 0, steps: 7, downloadedBytes: 0, logs: [],
  root: '', installDirectory: '', defaultInstallDirectory: '', python: '', scriptsDir: '', outputDir: '', version: '28.1.0', supported: false,
};
export function applyManagedEngine(config: Config, state: EngineSnapshot): boolean {
  if (config.engineMode !== 'managed' || state.status !== 'installed') return false;
  if (!state.python || !state.scriptsDir) return false;
  const changed = config.python !== state.python || config.scriptsDir !== state.scriptsDir || !config.outputDir;
  config.python = state.python; config.scriptsDir = state.scriptsDir;
  if (!config.outputDir) config.outputDir = state.outputDir;
  return changed;
}
const escape = (value: unknown) => String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]!));
const size = (bytes: number) => bytes >= 1024 ** 3 ? `${(bytes / 1024 ** 3).toFixed(1)} ГБ` : `${(bytes / 1024 ** 2).toFixed(1)} МБ`;
export function engineCard(state: EngineSnapshot, desktop: boolean, training: boolean): string {
  const installing = state.status === 'installing';
  const installed = state.status === 'installed';
  const ready = installed && !!state.health?.cudaAvailable;
  const transfer = installing && state.downloadedBytes > 0;
  const label = ready ? 'Готово к обучению' : installed ? 'Среда установлена · CUDA недоступна' : state.stage;
  const percent = transfer && state.downloadTotal ? Math.min(100, state.downloadedBytes / state.downloadTotal * 100) : null;
  return `<section class="card engine-card"><div class="card-heading"><h3>${icon('cpu')} Kohya — установка из приложения</h3><span class="chip small">SD 1.5 / SDXL</span></div>
    <p class="engine-description">Python, PyTorch CUDA и зависимости установятся в отдельную папку Flow. Git и ручной выбор путей не нужны.</p>
    <div class="engine-location"><label class="field"><span>Папка установки Kohya</span><input readonly aria-label="Папка установки Kohya" value="${escape(state.installDirectory)}" placeholder="Папка локальных данных Flow"></label><div class="engine-location-actions"><button class="button secondary" data-action="choose-engine-directory" ${!desktop || training || installing || state.status === 'checking' ? 'disabled' : ''}>${icon('folder')} Выбрать папку</button>${state.error || state.installDirectory && state.installDirectory !== state.defaultInstallDirectory ? `<button class="text-button" data-action="reset-engine-directory" ${!desktop || training || installing ? 'disabled' : ''}>По умолчанию</button>` : ''}</div>${state.root ? `<p class="engine-hint">Среда установится в <code>${escape(state.root)}</code></p>` : ''}<p class="engine-hint">В выбранной папке Flow создаст отдельную папку среды. При смене места установите Kohya заново; прежняя установка останется на старом месте.</p></div>
    <div class="engine-status ${ready ? 'ready' : installed || state.error ? 'attention' : ''}">${icon(ready ? 'check' : installing ? 'download' : 'info')}<div><strong>${escape(label)}</strong><small>${installed ? `PyTorch ${escape(state.health?.torch || '')}${state.health?.device ? ` · ${escape(state.health.device)}` : ''}` : `Kohya ${escape(state.version)} · Windows x64 · NVIDIA`}</small></div></div>
    ${installing ? `<div class="engine-progress"><div class="engine-progress-label"><span>Этап ${state.step} из ${state.steps}</span><span>${transfer ? `${size(state.downloadedBytes)}${state.downloadTotal ? ' / ' + size(state.downloadTotal) : ''}` : 'Подробности в журнале'}</span></div><div class="progress-track ${percent === null ? 'indeterminate' : ''}"><div style="width:${percent === null ? '35' : percent}%"></div></div></div>` : ''}
    ${state.error ? `<div class="notice engine-error">${icon('info')}<span>${escape(state.error)} Повторная попытка использует уже загруженные архивы.</span></div>` : ''}
    ${installed && !ready ? `<div class="notice">${icon('info')}<span>Зависимости установлены. Для обучения нужна NVIDIA Turing или новее (RTX 20 / GTX 16 и новее) и драйвер R570+. Обновите драйвер и нажмите «Проверить и восстановить». ${escape(state.health?.problem || '')}</span></div>` : ''}
    ${!installed && !installing ? `<div class="engine-requirements"><span>${icon('download')} Загрузка нескольких ГБ</span><span>${icon('folder')} Рекомендуется 20 ГБ свободно</span></div><p class="engine-hint">Поддерживается NVIDIA Turing и новее с актуальным драйвером (R570+). Драйвер и базовая модель не входят в установку.</p>` : ''}
    <div class="engine-actions">${installing ? `<button class="button secondary" data-action="cancel-engine">${icon('stop')} Отменить установку</button>` : `<button class="button primary" data-action="install-engine" ${!desktop || !state.supported || training || state.status === 'checking' ? 'disabled' : ''}>${icon(installed ? 'check' : 'download')}${installed ? 'Проверить и восстановить' : state.status === 'failed' || state.status === 'cancelled' ? 'Повторить установку' : 'Установить Kohya'}</button>`}
    ${!installing ? '<a class="text-button" href="https://github.com/bmaltais/kohya_ss" target="_blank" rel="noreferrer">Исходники Kohya</a>' : ''}</div>
    ${!desktop ? '<p class="engine-hint">Установка доступна в настольной Windows-версии.</p>' : !state.supported ? '<p class="engine-hint">Автоустановка доступна только для Windows x64. Используйте подключение своей среды на другой платформе.</p>' : ''}
    ${installed ? `<div class="engine-paths"><span>Установлено в</span><code>${escape(state.root)}</code><span>Пути к Python и sd-scripts подключаются автоматически.</span></div>` : ''}
    ${state.logs.length ? `<details class="logs engine-logs" ${installing || state.error ? 'open' : ''}><summary>${icon('code')} Журнал установки<span>${state.logs.length}</span></summary><pre>${escape(state.logs.join('\n'))}</pre></details>` : ''}
  </section>`;
}
