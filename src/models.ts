import catalog from '../src-tauri/src/model-catalog.json';
import type { Config } from './model';
import { icon } from './icons';

export interface BaseModel {
  id: string; name: string; architecture: string; description: string; fileName: string; size: number;
  source: string; publisher: string; license: string; licenseUrl: string;
  ready: boolean; path: string; partialBytes: number;
}
export interface ModelSnapshot {
  models: BaseModel[];
  transfer: { id: string; status: string; downloaded: number; total: number; error?: string | null };
}
export const initialModels: ModelSnapshot = {
  models: catalog.map(model => ({ ...model, ready: false, path: '', partialBytes: 0 })),
  transfer: { id: '', status: '', downloaded: 0, total: 0 },
};
export const transferring = (state: ModelSnapshot) => ['downloading', 'verifying', 'pausing'].includes(state.transfer.status);
export function chooseModel(config: Config, state: ModelSnapshot, id: string): boolean {
  const model = state.models.find(model => model.id === id);
  if (!model || !['sd15', 'sdxl'].includes(model.architecture)) return false;
  config.modelId = id; config.architecture = model.architecture as Config['architecture'];
  config.model = model.ready ? model.path : '';
  return true;
}
export function syncModel(config: Config, state: ModelSnapshot): boolean {
  if (!config.modelId) return false;
  const before = `${config.architecture}\n${config.model}`;
  if (!chooseModel(config, state, config.modelId)) config.model = '';
  return before !== `${config.architecture}\n${config.model}`;
}
const escape = (value: unknown) => String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]!));
const size = (bytes: number) => `${(bytes / 1e9).toFixed(2)} ГБ`;
export function modelLibrary(state: ModelSnapshot, selected: string, desktop: boolean, running: boolean, loaded: boolean): string {
  const active = transferring(state);
  return `<section class="card model-library"><div class="card-heading"><h3>${icon('spark')} Выберите основу</h3><span class="chip small">Библиотека моделей</span></div><p class="engine-description">Скачайте модель здесь — Flow подключит файл и выберет архитектуру за вас.</p>
    <div class="base-model-grid">${state.models.map(model => {
      const current = state.transfer.id === model.id;
      const downloading = current && active;
      const chosen = selected === model.id;
      const percent = Math.min(100, state.transfer.downloaded / model.size * 100);
      const verifying = state.transfer.status === 'verifying';
      const button = model.ready ? chosen ? 'Выбрана для обучения' : 'Использовать модель' : model.partialBytes > 0 ? 'Продолжить загрузку' : 'Скачать и выбрать';
      return `<article class="base-model ${chosen ? 'selected' : ''}"><div class="base-model-art ${model.architecture}"><span>${model.architecture === 'sdxl' ? 'XL' : '1.5'}</span><small>STABLE DIFFUSION</small>${chosen ? `<i>${icon('check')}</i>` : ''}</div><div class="base-model-copy"><h4>${escape(model.name)}</h4><p>${escape(model.description)}</p><div class="base-model-meta"><span>${size(model.size)} · safetensors</span><span>${model.ready ? '✓ Файл проверен' : model.partialBytes ? `Сохранено ${size(model.partialBytes)}` : 'Скачивание с Hugging Face'}</span></div>
      ${downloading ? `<div class="model-download-status" role="status"><strong>${state.transfer.status === 'pausing' ? 'Приостанавливаем…' : verifying ? 'Проверяем SHA-256…' : 'Скачиваем модель…'}</strong><span>${size(state.transfer.downloaded)} / ${size(model.size)}</span></div><div class="progress-track ${verifying ? 'indeterminate' : ''}"><div style="width:${verifying ? 35 : percent}%"></div></div><button class="button secondary" data-action="pause-model" ${state.transfer.status === 'pausing' ? 'disabled' : ''}>${icon('stop')} Приостановить</button>` : `<button class="button ${chosen && model.ready ? 'secondary' : 'primary'}" data-action="${model.ready ? 'choose' : 'download'}-model:${escape(model.id)}" ${!desktop || !loaded || running || active || chosen && model.ready ? 'disabled' : ''}>${icon(model.ready ? 'check' : 'download')}${button}</button>`}
      ${current && state.transfer.error && !active ? `<p class="model-download-error" role="alert">${escape(state.transfer.error)}</p>` : ''}
      <div class="base-model-source"><a href="${escape(model.source)}" target="_blank" rel="noreferrer">${escape(model.publisher)}</a><a href="${escape(model.licenseUrl)}" target="_blank" rel="noreferrer">${escape(model.license)}</a></div></div></article>`;
    }).join('')}</div><p class="engine-hint">Модели сохраняются в папке Flow. Перед скачиванием освободите место размером с выбранный файл. Скачивая модель, вы соглашаетесь с её лицензией. Загрузку можно продолжить после закрытия приложения.</p>${!desktop ? '<p class="notice">Скачивание доступно в настольном приложении для Windows.</p>' : !loaded ? '<p class="notice">Не удалось получить библиотеку моделей. <button class="text-button" data-action="refresh-models">Повторить проверку</button></p>' : ''}</section>`;
}
