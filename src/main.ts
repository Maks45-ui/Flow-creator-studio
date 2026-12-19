import './style.css';
import './flow-palettes.css';
import './appearance.css';
import { ThemeController, themes } from './theme';
import { applyManagedEngine, engineCard, initialEngine, type EngineSnapshot } from './engine';
import { chooseModel, syncModel, modelLibrary, modelStorageCard, initialModels, transferring, type ModelSnapshot } from './models';
import { initialIntegration, initialUpdate, integrationCards, updatePanel, updateApplying, updateBusy, type IntegrationSettings, type UpdateSnapshot } from './integrations';
import { icon } from './icons';
import { defaults, persist, presets, restore, validate, type Config, type DatasetImage, type Page, type Preset, type Runtime } from './model';

const themeController = new ThemeController();
const logo = '<img class="app-logo" src="/assets/flow-logo.png" alt="">';
const desktop = '__TAURI_INTERNALS__' in window;
const app = document.querySelector<HTMLDivElement>('#app')!;
let config = restore();
let page: Page = 'overview';
let images: DatasetImage[] = [];
let runtime: Runtime = { status: 'idle', logs: [], step: 0, total: 0 };
let engine: EngineSnapshot = { ...initialEngine, status: desktop ? 'checking' : 'not_installed' };
let engineTimer: ReturnType<typeof setInterval> | undefined;
let enginePolling = false;
let models: ModelSnapshot = structuredClone(initialModels);
let modelsLoaded = !desktop;
let modelsPolling = false;
let modelsTimer: ReturnType<typeof setInterval> | undefined;
let integration: IntegrationSettings = structuredClone(initialIntegration);
let update: UpdateSnapshot = { ...initialUpdate };
let integrationLoaded = false;
let integrationPolling = false;
let integrationSaving = false;
let saving = false;
let busy = false;
let modalImage: DatasetImage | undefined;
let polling = false;
let pollTimer: ReturnType<typeof setInterval> | undefined;
const e = (value: unknown) => String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]!));
const basename = (path: string) => path.split(/[\\/]/).pop() || path;
const isRunning = () => runtime.status === 'running';
const totalSteps = () => images.length * config.repeats * config.epochs;
const labels: Record<Page, string> = { overview: 'Обзор проекта', dataset: 'Датасет', training: 'Обучение', settings: 'Настройки' };
const navIcons: Record<Page, string> = { overview: 'grid', dataset: 'image', training: 'sliders', settings: 'cpu' };

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const api = await import('@tauri-apps/api/core');
  return api.invoke<T>(command, args);
}
function toast(message: string, error = false) {
  const region = document.querySelector('#toast')!;
  region.innerHTML = `${icon(error ? 'info' : 'check')}<span>${e(message)}</span>`;
  region.className = `toast visible ${error ? 'error' : ''}`;
  clearTimeout(Number(region.getAttribute('data-timer')));
  const timer = window.setTimeout(() => region.classList.remove('visible'), 5000);
  region.setAttribute('data-timer', String(timer));
}
function save() {
  saving = persist(config);
  const status = document.querySelector('#save-status');
  if (status) status.textContent = saving ? 'Черновик сохранён' : 'Не удалось сохранить';
}
function navigate(next: Page) { page = next; render(); window.scrollTo({ top: 0, behavior: 'smooth' }); }
function pathField(key: keyof Config, label: string, placeholder: string, kind = 'folder') {
  return `<label class="field"><span>${label}</span><div class="path-input"><input data-config="${key}" value="${e(config[key])}" placeholder="${placeholder}" ${isRunning() ? 'disabled' : ''}><button type="button" data-browse="${key}" data-kind="${kind}" class="icon-button" title="Выбрать ${label.toLowerCase()}" ${isRunning() ? 'disabled' : ''}>${icon('folder')}</button></div></label>`;
}
function cover() {
  return `<div class="sculpture" aria-hidden="true"><div class="sculpture-glow"></div><div class="orbit orbit-one"></div><div class="orbit orbit-two"></div><div class="orbit orbit-three"></div><div class="sculpture-core"></div><div class="float-dot dot-one"></div><div class="float-dot dot-two"></div><div class="art-caption">MAKE SOMETHING<br><b>ONLY YOU CAN.</b></div></div>`;
}
function readyChecklist() {
  const steps = [
    { title: 'Базовая модель', desc: config.model ? basename(config.model) : 'Выберите SDXL или SD 1.5', ready: !!config.model, page: 'training' },
    { title: 'Ваши изображения', desc: images.length ? `${images.length} изображений · ${images.filter(i => i.caption.trim()).length} с подписью` : 'Добавьте свой первый датасет', ready: images.length > 0, page: 'dataset' },
    { title: 'Движок обучения', desc: config.engineMode === 'managed' ? engine.status === 'installed' ? engine.health?.cudaAvailable ? 'Kohya и CUDA готовы' : 'Установлено · проверьте CUDA' : engine.status === 'installing' ? 'Kohya устанавливается' : 'Установите Kohya одним нажатием' : config.python && config.scriptsDir ? 'Своя среда подключена' : 'Подключите свою среду', ready: config.engineMode === 'managed' ? engine.status === 'installed' && !!engine.health?.cudaAvailable : !!config.python && !!config.scriptsDir, page: 'settings' },
  ];
  return steps.map((s, i) => `<button class="checklist-item" data-page="${s.page}"><span class="step-number ${s.ready ? 'ready' : ''}">${s.ready ? icon('check') : `0${i + 1}`}</span><span><strong>${s.title}</strong><small>${e(s.desc)}</small></span>${icon('chevron')}</button>`).join('');
}
function imageCards(limit?: number) {
  return images.slice(0, limit).map(img => `<button class="image-card" data-image="${e(img.name)}"><img src="${e(img.preview)}" alt="${e(img.name)}" loading="lazy"><span class="image-card-status ${img.caption.trim() ? 'captioned' : ''}" title="${img.caption.trim() ? 'Есть подпись' : 'Нет подписи'}">${icon(img.caption.trim() ? 'check' : 'plus')}</span><span class="image-card-label">${e(img.name)}</span></button>`).join('');
}
function overview() {
  return `<section class="hero animate-in"><div class="hero-copy"><div class="eyebrow"><span class="little-star">✦</span> ВАША ИДЕЯ. ВАША МОДЕЛЬ.</div><h1>Научите модель<br>своему <em>видению.</em></h1><p>Превратите свои изображения в уникальную LoRA.<br class="desktop-break"> От первой идеи до собственного стиля.</p><button class="button primary" data-page="${images.length ? 'training' : 'dataset'}">${images.length ? 'Настроить обучение' : 'Добавить изображения'} ${icon('arrow')}</button><div class="hero-footnote">${icon('cpu')} Локально. Под вашим контролем.</div></div>${cover()}</section>
    <div class="section-heading"><div><div class="eyebrow subtle">РАБОЧЕЕ ПРОСТРАНСТВО</div><h2>Всё начинается с проекта</h2></div><span class="chip">${icon('spark')} LoRA</span></div>
    <div class="overview-columns"><section class="card project-card animate-in delay-1"><div class="card-heading"><h3>Подготовка к обучению</h3><span class="muted">3 шага</span></div>${readyChecklist()}<div class="card-footer">${icon('info')} Настройки сохраняются автоматически</div></section>
    <section class="card recipe-card animate-in delay-2"><div class="card-heading"><h3>Профиль обучения</h3><button class="text-button" data-page="training">Изменить ${icon('arrow')}</button></div><div class="recipe-name"><span class="recipe-symbol">${icon('spark')}</span><div><strong>${presets[config.preset].title}</strong><small>${presets[config.preset].hint}</small></div></div><div class="recipe-stats"><div><small>Архитектура</small><strong>${config.architecture === 'sdxl' ? 'SDXL' : 'SD 1.5'}</strong></div><div><small>Ранг LoRA</small><strong>${config.rank}</strong></div><div><small>Эпохи</small><strong>${config.epochs}</strong></div></div><p class="micro">Пресет задаёт начальные параметры. Итог зависит от ваших изображений и базовой модели.</p></section></div>
    <div class="section-heading compact"><div><h2>Ваш датасет <span class="count">${images.length}</span></h2></div><button class="text-button" data-page="dataset">Открыть датасет ${icon('arrow')}</button></div>
    ${images.length ? `<div class="preview-grid">${imageCards(5)}<button class="add-card" data-action="import">${icon('plus')}<span>Добавить ещё</span></button></div>` : `<button class="empty-dataset" data-action="import"><span class="empty-icon">${icon('image')}</span><span><strong>Место для вашей коллекции</strong><small>Портреты, иллюстрации, предметы — начните с изображений</small></span><span class="button secondary">${icon('plus')} Добавить</span></button>`}`;
}
function dataset() {
  return `<div class="page-intro animate-in"><div class="eyebrow subtle">01 / ВАШ МАТЕРИАЛ</div><h1>Хорошая LoRA начинается<br>с <em>хороших изображений.</em></h1><p>Добавьте разные ракурсы и опишите то, чему должна научиться модель.</p></div>
    <div class="dataset-toolbar"><div class="segmented"><span class="selected">Все изображения <b>${images.length}</b></span><span>С подписью <b>${images.filter(i => i.caption.trim()).length}</b></span></div><button class="button secondary" data-action="captions" ${!images.length || isRunning() ? 'disabled' : ''}>${icon('spark')} Добавить триггер</button></div>
    <button class="dropzone ${busy ? 'loading' : ''}" id="dropzone" data-action="import" ${isRunning() || busy ? 'disabled' : ''}><span class="upload-symbol">${icon('upload')}</span><strong>${busy ? 'Загружаем изображения…' : desktop ? 'Выберите папку с изображениями' : 'Перетащите сюда изображения'}</strong><span>${desktop ? 'Изображения и подписи .txt читаются из одной папки' : 'или нажмите, чтобы выбрать файлы · JPG, PNG, WebP'}</span><span class="dropzone-tag">${desktop ? 'Локальный датасет' : 'Предпросмотр в браузере'}</span></button>
    ${!desktop ? `<div class="notice">${icon('info')}<span>В браузере изображения доступны до перезагрузки страницы. Для обучения и сохранения подписей в папку откройте настольную версию.</span></div>` : ''}
    ${images.length ? `<div class="dataset-grid">${imageCards()}</div>` : `<div class="dataset-empty"><span>✧</span><h3>Здесь появится ваша коллекция</h3><p>Используйте чёткие изображения без водяных знаков.<br>Разнообразие фона и композиции помогает обучению.</p></div>`}
    <div class="tip-card"><span class="tip-icon">${icon('book')}</span><div><h3>Подписи помогают модели понять ваш замысел</h3><p>Нажмите на изображение, чтобы изменить подпись. Например: <code>${e(config.trigger)}, portrait, soft light, outdoors</code>.</p></div></div>`;
}
function trainingForm() {
  return `<section class="card form-card"><div class="card-heading"><h3>${icon('sliders')} Параметры LoRA</h3><span class="chip small">Автосохранение</span></div><fieldset ${isRunning() ? 'disabled' : ''}>
    <div class="form-row"><label class="field"><span>Название LoRA</span><input data-config="name" value="${e(config.name)}" maxlength="80" placeholder="Например, dreamy_portraits"></label><label class="field"><span>Триггер</span><input data-config="trigger" value="${e(config.trigger)}" placeholder="my_style"><small>Слово для вызова стиля в промпте</small></label></div>
    <label class="field"><span>Базовая архитектура</span><select data-config="architecture"><option value="sdxl" ${config.architecture === 'sdxl' ? 'selected' : ''}>Stable Diffusion XL · 1024 px</option><option value="sd15" ${config.architecture === 'sd15' ? 'selected' : ''}>Stable Diffusion 1.5 · 512 px</option></select><small>Для моделей из библиотеки выбирается автоматически. Смена архитектуры отключит выбранную модель.</small></label>
    <details class="advanced" ${!config.modelId && config.model ? 'open' : ''}><summary>Использовать свой файл ${icon('folder')}</summary><p class="engine-hint">Для своей модели выберите правильную архитектуру выше.</p>${pathField('model', 'Базовая модель', 'Путь к файлу .safetensors', 'model')}</details>
    <div class="form-divider"></div><label class="field-label">Профиль обучения</label><div class="presets">${(Object.entries(presets) as [Preset, typeof presets[Preset]][]).map(([key, p]) => `<button type="button" class="preset ${config.preset === key ? 'active' : ''}" data-preset="${key}" aria-pressed="${config.preset === key}">${icon(p.icon)}<strong>${p.title}</strong><small>${p.hint}</small>${config.preset === key ? `<span class="preset-check">${icon('check')}</span>` : ''}</button>`).join('')}</div>
    <div class="form-row"><label class="field"><span>Эпохи <span class="field-hint">1–100</span></span><input data-config="epochs" type="number" min="1" max="100" step="1" value="${config.epochs}"></label><label class="field"><span>Ранг LoRA</span><select data-config="rank">${[16, 32, 64, 128].map(n => `<option ${config.rank === n ? 'selected' : ''}>${n}</option>`).join('')}</select></label></div>
    <details class="advanced"><summary>Дополнительные параметры ${icon('sliders')}</summary><div class="form-row"><label class="field"><span>Learning rate</span><input data-config="learningRate" type="number" min="0.000001" max="0.01" step="0.00001" value="${config.learningRate}"></label><label class="field"><span>Повторы изображения</span><input data-config="repeats" type="number" min="1" max="100" step="1" value="${config.repeats}"></label></div><label class="field"><span>Точность</span><select data-config="precision"><option ${config.precision === 'fp16' ? 'selected' : ''}>fp16</option><option ${config.precision === 'bf16' ? 'selected' : ''}>bf16</option></select><small>bf16 требует поддержки со стороны видеокарты.</small></label></details>
    ${pathField('outputDir', 'Папка для результата', 'Куда сохранить готовую LoRA')}
    </fieldset></section>`;
}
function training() {
  return `<div class="page-intro animate-in"><div class="eyebrow subtle">02 / ОТ ИДЕИ К МОДЕЛИ</div><h1>Маленькая модель.<br><em>Большие возможности.</em></h1><p>Выберите основу, задайте параметры и дайте идее обрести форму.</p></div><div class="training-layout"><div><div id="model-library">${modelLibrary(models, config.modelId, desktop, isRunning(), modelsLoaded)}</div>${trainingForm()}</div><div class="training-aside"><div id="runtime-panel">${runtimePanel()}</div><section class="card output-note"><span class="note-symbol">${icon('folder')}</span><h3>Ваша LoRA — ваш результат</h3><p>Модель сохранится в формате <code>.safetensors</code>. Её можно использовать с совместимой базовой моделью в ComfyUI или другом интерфейсе.</p><button class="text-button" data-action="export">Экспорт настроек ${icon('download')}</button></section></div></div>`;
}
function runtimePanel() {
  const progress = runtime.total ? Math.min(100, Math.floor(runtime.step / runtime.total * 100)) : 0;
  const status = { idle: 'Готовим к запуску', running: 'Идёт обучение', completed: 'Обучение завершено', failed: 'Обучение прервано ошибкой', stopped: 'Обучение остановлено' }[runtime.status];
  const errors = validate(config, images.length, desktop, engine);
  const elapsed = runtime.startedAt ? Math.floor((Date.now() - runtime.startedAt) / 1000) : 0;
  return `<section class="run-panel"><div class="run-topline"><span class="run-label">TRAINING SESSION</span><span class="live-dot ${isRunning() ? 'running' : ''}"></span></div><h3>${status}</h3><p>${isRunning() ? 'Можно следить за выводом движка ниже.' : runtime.status === 'completed' ? 'Проверьте файлы в папке результата.' : 'Каждый новый стиль начинается с первого шага.'}</p><div class="run-stats"><div><small>Изображений</small><strong>${images.length.toString().padStart(2, '0')}</strong></div><div><small>Шагов по плану</small><strong>${totalSteps().toLocaleString('ru')}</strong></div></div>
    <div class="progress-info"><span>${isRunning() ? `${runtime.step} / ${runtime.total || '…'} шагов` : 'Прогресс обучения'}</span><span>${progress}%</span></div><div class="progress-track"><div style="width:${progress}%"></div></div>
    ${elapsed && runtime.status !== 'idle' ? `<div class="elapsed">${icon('clock')} ${Math.floor(elapsed / 60)} мин ${elapsed % 60} сек с начала запуска</div>` : ''}
    <button class="button ${isRunning() ? 'stop-button' : 'run-button'}" data-action="${isRunning() ? 'stop' : 'start'}" ${busy ? 'disabled' : ''}>${icon(isRunning() ? 'stop' : 'play')}${busy ? 'Подождите…' : isRunning() ? 'Остановить обучение' : 'Начать обучение'}${isRunning() ? '' : icon('arrow')}</button>
    ${!isRunning() && errors.length ? `<div class="run-requirements">${icon('info')}<span>${e(errors[0])}</span></div>` : `<div class="run-requirements">${icon('check')}<span>${isRunning() ? 'Движок запущен на вашем компьютере' : 'Параметры готовы к проверке движком'}</span></div>`}</section>
    <details class="logs" ${runtime.logs.length ? 'open' : ''}><summary>${icon('code')} Журнал обучения <span>${runtime.logs.length}</span></summary><pre>${e(runtime.logs.slice(-100).join('\n') || 'Здесь появится реальный вывод Kohya после запуска.')}</pre></details>`;
}
function appearance() {
  const groups = [{ id: 'standard', title: 'Основные' }, { id: 'extra', title: 'Темы Flow' }, { id: 'custom', title: 'Особенная тема' }];
  return `<section class="card appearance-card"><div class="card-heading"><h3>${icon('palette')} Оформление</h3><span class="chip small" id="theme-state"></span></div><p class="appearance-intro">Знакомые темы из Flow. Выберите настроение для своей студии — тема применяется сразу и сохраняется автоматически.</p>${groups.map(group => `<div class="theme-group"><h4>${group.title}</h4><div class="theme-grid">${themes.filter(theme => theme.group === group.id).map(theme => `<button type="button" class="theme-option" data-theme-option="${theme.id}" aria-pressed="${themeController.selected === theme.id}" aria-label="${theme.label}: ${theme.description}"><span class="theme-preview" aria-hidden="true"><span class="theme-preview-sidebar"><i></i><i></i><i></i></span><span class="theme-preview-main"><span class="theme-preview-line"></span><span class="theme-preview-panel"></span><span class="theme-preview-accent"></span></span></span><span class="theme-option-copy"><strong class="theme-option-name">${theme.label}${icon('check')}</strong><small class="theme-option-description">${theme.description}</small></span></button>`).join('')}</div></div>`).join('')}</section>`;
}
function settings() {
  return `<div class="page-intro animate-in"><div class="eyebrow subtle">ВАША СТУДИЯ</div><h1>Настройки.<br><em>Готовы к творчеству.</em></h1><p>Установите среду обучения, а затем выберите тему Flow по своему вкусу.</p></div>
    <section class="card engine-mode-card"><label class="field"><span>Среда обучения</span><select data-config="engineMode" ${engine.status === 'installing' || isRunning() ? 'disabled' : ''}><option value="managed" ${config.engineMode === 'managed' ? 'selected' : ''}>Установить автоматически · рекомендуется</option><option value="external" ${config.engineMode === 'external' ? 'selected' : ''}>Подключить свою среду · дополнительные настройки</option></select></label></section>
    ${config.engineMode === 'managed' ? `<div id="engine-panel">${engineCard(engine, desktop, isRunning())}</div>` : `<section class="card form-card external-engine"><div class="card-heading"><h3>${icon('cpu')} Своя среда Kohya</h3><span class="chip small">Ручное подключение</span></div><p class="form-description">Используйте уже установленный sd-scripts, если хотите управлять окружением самостоятельно.</p>
    ${pathField('python', 'Интерпретатор среды Kohya', 'Например, C:\\kohya_ss\\.venv\\Scripts\\python.exe', 'executable')}
    ${pathField('scriptsDir', 'Папка sd-scripts', 'Например, C:\\kohya_ss\\sd-scripts')}
    <div class="notice">${icon('info')}<span>В папке должны находиться <code>train_network.py</code> и <code>sdxl_train_network.py</code>. Зависимости обучения должны быть установлены в выбранной среде.</span></div>
    <button class="button secondary" data-action="check-engine" ${busy || isRunning() ? 'disabled' : ''}>${icon('check')} Проверить подключение</button></section>`}
    <div id="model-storage-settings">${modelStorageCard(models, desktop, isRunning(), modelsLoaded)}</div>
    ${appearance()}
    <div id="integration-settings">${integrationCards(integration, update, desktop, integrationLoaded, isRunning() || engine.status === 'installing' || transferring(models))}</div>
    <section class="card data-settings"><div><h3>Flow creator studio · 0.9.0</h3><p>TypeScript · Rust · CSS</p></div><span class="chip">${desktop ? 'Настольное приложение' : 'Браузерный предпросмотр'}</span></section>
    <section class="card data-settings"><div><h3>Настройки проекта</h3><p>Сохраните конфигурацию в файл или перенесите её на другой компьютер.</p></div><div class="button-group"><button class="button secondary" data-action="import-config">${icon('upload')} Импорт</button><button class="button secondary" data-action="export">${icon('download')} Экспорт</button></div></section>
    <section class="tip-card"><span class="tip-icon">${icon('leaf')}</span><div><h3>Анимации подстраиваются под вас</h3><p>Если в системе включено уменьшение движения, декоративные анимации автоматически отключаются.</p></div></section>`;
}
function render() {
  app.innerHTML = `<div class="app-shell"><aside class="sidebar"><a class="brand" href="#" aria-label="Flow creator studio — главная"><span class="app-mark">${logo}</span><span class="brand-copy"><strong>Flow</strong><small>creator studio</small></span></a><div class="workspace-label">РАБОЧЕЕ ПРОСТРАНСТВО</div><nav aria-label="Основная навигация">${(Object.keys(labels) as Page[]).map(p => `<button class="nav-item ${page === p ? 'active' : ''}" data-page="${p}" ${page === p ? 'aria-current="page"' : ''}>${icon(navIcons[p])}<span>${labels[p]}</span>${p === 'dataset' ? `<span class="nav-count">${images.length}</span>` : p === 'training' && isRunning() ? '<span class="live-dot running"></span>' : ''}</button>`).join('')}</nav><div class="sidebar-bottom"><div class="local-card"><span class="local-symbol">${icon('cpu')}</span><div><strong>Ваше пространство</strong><small>${desktop ? 'Работаем локально' : 'Предпросмотр интерфейса'}</small></div><span class="live-dot"></span></div><button class="sidebar-help" data-action="help">${icon('book')} Коротко о LoRA ${icon('arrow')}</button><span class="sidebar-version">СОЗДАНО ДЛЯ ВАШИХ ИДЕЙ <span>v0.9</span></span></div></aside>
    <div class="main-shell"><header class="topbar"><div class="breadcrumb"><span>Мои проекты</span>${icon('chevron')}<strong>${e(config.name)}</strong></div><div class="topbar-right"><span class="save-state">${icon('check')}<span id="save-status">Черновик сохранён</span></span><button class="avatar" title="Настройки приложения" data-page="settings">${logo}</button></div></header><main><div class="page-title-row"><span>${labels[page]}</span><span class="mode-badge">${desktop ? 'LOCAL STUDIO' : 'WEB PREVIEW'}</span></div><div class="page-content" id="page-content">${page === 'overview' ? overview() : page === 'dataset' ? dataset() : page === 'training' ? training() : settings()}</div><footer class="main-footer"><span>Меньше настроек. Больше творчества.</span><span>Flow creator studio <span class="footer-star">✦</span></span></footer></main></div></div><div id="toast" class="toast" role="status" aria-live="polite"></div><dialog id="modal"></dialog><input id="image-input" type="file" accept="image/png,image/jpeg,image/webp,.txt" multiple hidden><input id="config-input" type="file" accept="application/json,.json" hidden>`;
  bind();
}
function bind() {
  if (desktop) void invoke('set_presence_context', { page, architecture: config.architecture }).catch(() => {});
  bindIntegrationPreferences();
  themeController.sync();
  document.querySelectorAll<HTMLButtonElement>('[data-theme-option]').forEach(button => button.addEventListener('click', () => themeController.select(button.dataset.themeOption)));
  document.querySelector('.brand')?.addEventListener('click', event => { event.preventDefault(); navigate('overview'); });
  document.querySelectorAll<HTMLButtonElement>('[data-page]').forEach(button => button.addEventListener('click', () => navigate(button.dataset.page as Page)));
  document.querySelectorAll<HTMLInputElement | HTMLSelectElement>('[data-config]').forEach(input => input.addEventListener('change', () => {
    const key = input.dataset.config as keyof Config;
    if (key === 'model') config.modelId = '';
    if (key === 'architecture' && config.modelId) { config.modelId = ''; config.model = ''; }
    Object.assign(config, { [key]: typeof defaults[key] === 'number' ? Number(input.value) : input.value });
    save();
    if (key === 'engineMode') { if (applyManagedEngine(config, engine)) save(); render(); }
    else if (key === 'architecture' || key === 'name' || key === 'model') render(); else updateRuntimePanel();
  }));
  document.querySelectorAll<HTMLButtonElement>('[data-preset]').forEach(button => button.addEventListener('click', () => {
    const key = button.dataset.preset as Preset;
    config.preset = key; config.rank = presets[key].rank; config.epochs = presets[key].epochs; save(); render();
  }));
  document.querySelectorAll<HTMLButtonElement>('[data-browse]').forEach(button => button.addEventListener('click', () => void browse(button.dataset.browse as keyof Config, button.dataset.kind!)));
  document.querySelectorAll<HTMLButtonElement>('[data-action]').forEach(button => button.addEventListener('click', () => void action(button.dataset.action!)));
  document.querySelectorAll<HTMLButtonElement>('[data-image]').forEach(button => button.addEventListener('click', () => editImage(button.dataset.image!)));
  document.querySelector<HTMLInputElement>('#image-input')?.addEventListener('change', event => { const input = event.target as HTMLInputElement; void importFiles(Array.from(input.files || [])); });
  document.querySelector<HTMLInputElement>('#config-input')?.addEventListener('change', event => { const input = event.target as HTMLInputElement; if (input.files?.[0]) void importConfig(input.files[0]); });
  const drop = document.querySelector('#dropzone');
  drop?.addEventListener('dragover', event => { event.preventDefault(); drop.classList.add('drag-over'); });
  drop?.addEventListener('dragleave', () => drop.classList.remove('drag-over'));
  drop?.addEventListener('drop', event => { event.preventDefault(); drop.classList.remove('drag-over'); if (!isRunning() && !busy) { if (desktop) toast('Нажмите на область и выберите папку датасета.'); else void importFiles(Array.from((event as DragEvent).dataTransfer?.files || [])); } });
}
async function browse(key: keyof Config, kind: string) {
  if (!desktop) { toast('Выбор путей доступен в настольной версии. В браузере путь можно ввести вручную.'); return; }
  try {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const chosen = await open({ directory: kind === 'folder', multiple: false, filters: kind === 'model' ? [{ name: 'Stable Diffusion', extensions: ['safetensors', 'ckpt'] }] : undefined });
    if (typeof chosen === 'string') { if (key === 'model') config.modelId = ''; Object.assign(config, { [key]: chosen }); save(); render(); }
  } catch (error) { toast(String(error), true); }
}
async function importDataset() {
  if (isRunning() || busy) return;
  if (!desktop) { document.querySelector<HTMLInputElement>('#image-input')?.click(); return; }
  try {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const dir = await open({ directory: true, multiple: false, title: 'Папка с изображениями и подписями' });
    if (typeof dir !== 'string') return;
    busy = true; render();
    const imported = await invoke<DatasetImage[]>('scan_dataset', { dir });
    releasePreviews(); images = imported; config.datasetDir = dir; save();
    page = 'dataset'; toastAfterRender(`Загружено изображений: ${images.length}`);
  } catch (error) { toastAfterRender(String(error), true); }
  finally { busy = false; render(); }
}
function toastAfterRender(message: string, error = false) { window.setTimeout(() => toast(message, error), 0); }
function releasePreviews() { images.forEach(img => { if (img.preview.startsWith('blob:')) URL.revokeObjectURL(img.preview); }); }
async function importFiles(files: File[]) {
  if (busy || isRunning()) return;
  busy = true; render();
  let rejected = 0;
  const imported: DatasetImage[] = [];
  try {
    const captions = new Map<string, string>();
    for (const file of files.filter(f => /\.txt$/i.test(f.name))) {
      if (file.size <= 65536) captions.set(file.name.replace(/\.txt$/i, ''), await file.text());
    }
    for (const file of files.filter(f => /\.(png|jpe?g|webp)$/i.test(f.name))) {
      if (file.size > 30 * 1024 * 1024 || images.length + imported.length >= 200) { rejected++; continue; }
      const preview = URL.createObjectURL(file);
      try {
        const bitmap = await createImageBitmap(file);
        imported.push({ name: file.name, preview, caption: captions.get(file.name.replace(/\.[^.]+$/, '')) || '', width: bitmap.width, height: bitmap.height }); bitmap.close();
      } catch { rejected++; URL.revokeObjectURL(preview); }
    }
    const existing = new Set(images.map(i => i.name));
    imported.forEach(img => { if (existing.has(img.name)) URL.revokeObjectURL(img.preview); else { images.push(img); existing.add(img.name); } });
    images.forEach(img => { const caption = captions.get(img.name.replace(/\.[^.]+$/, '')); if (caption !== undefined) img.caption = caption; });
    page = 'dataset';
    toastAfterRender(rejected ? `Добавлено ${imported.length}. Пропущено ${rejected}: файл повреждён, больше 30 МБ или достигнут лимит 200.` : `В датасете ${images.length} изображений`);
  } catch (error) { toastAfterRender(String(error), true); }
  finally { busy = false; render(); }
}
function openModal(html: string) {
  const dialog = document.querySelector<HTMLDialogElement>('#modal')!;
  dialog.innerHTML = html;
  dialog.showModal();
  dialog.querySelector('[data-close]')?.addEventListener('click', () => dialog.close());
  dialog.addEventListener('click', event => { if (event.target === dialog) { const rect = dialog.getBoundingClientRect(); const ev = event as MouseEvent; if (ev.clientX < rect.left || ev.clientX > rect.right || ev.clientY < rect.top || ev.clientY > rect.bottom) dialog.close(); } }, { once: true });
  return dialog;
}
function editImage(name: string) {
  const img = images.find(i => i.name === name); if (!img) return;
  modalImage = img;
  const dialog = openModal(`<div class="modal-heading"><h2>Подпись изображения</h2><button class="icon-button" data-close aria-label="Закрыть">${icon('close')}</button></div><div class="caption-editor"><img src="${e(img.preview)}" alt="${e(img.name)}"><div><span class="eyebrow subtle">${e(img.name)}</span><label class="field"><span>Что на изображении?</span><textarea id="caption" rows="6" maxlength="8000" ${isRunning() ? 'disabled' : ''} placeholder="${e(config.trigger)}, portrait, soft light…">${e(img.caption)}</textarea><small>Добавьте триггер и опишите отличительные детали.</small></label><button class="text-button" id="add-trigger" ${isRunning() ? 'disabled' : ''}>${icon('plus')} Добавить триггер</button></div></div><div class="modal-footer"><button class="text-button danger" id="remove-image" ${isRunning() ? 'disabled' : ''}>${icon('trash')} Убрать из проекта</button><button class="button primary" id="save-caption" ${isRunning() ? 'disabled' : ''}>${icon('check')} Сохранить</button></div>`);
  dialog.querySelector('#add-trigger')?.addEventListener('click', () => { const input = dialog.querySelector<HTMLTextAreaElement>('#caption')!; input.value = withTrigger(input.value); });
  dialog.querySelector('#save-caption')?.addEventListener('click', () => void (async () => {
    const caption = dialog.querySelector<HTMLTextAreaElement>('#caption')!.value.trim();
    try {
      if (desktop) await invoke('save_caption', { dir: config.datasetDir, name: img.name, caption });
      img.caption = caption; modalImage = undefined; dialog.close(); render(); toast(desktop ? 'Подпись сохранена в файл' : 'Подпись сохранена в этом сеансе');
    } catch (error) { toast(String(error), true); }
  })());
  dialog.querySelector('#remove-image')?.addEventListener('click', () => {
    if (desktop) { toast('Датасет берётся целиком из папки. Уберите файл из папки и загрузите её заново.', true); return; }
    images = images.filter(i => i !== modalImage); URL.revokeObjectURL(img.preview); modalImage = undefined; dialog.close(); render(); toast('Изображение убрано из проекта');
  });
}
function withTrigger(caption: string) {
  const trigger = config.trigger.trim();
  return !trigger || caption.split(',').some(part => part.trim() === trigger) ? caption : `${trigger}${caption.trim() ? ', ' + caption.trim() : ''}`;
}
async function addCaptions() {
  if (!config.trigger.trim()) { toast('Сначала укажите триггер в параметрах обучения.', true); return; }
  if (isRunning() || busy) return;
  busy = true;
  try {
    for (const img of images) {
      const caption = withTrigger(img.caption);
      if (desktop) await invoke('save_caption', { dir: config.datasetDir, name: img.name, caption });
      img.caption = caption;
    }
    render(); toast('Триггер добавлен к подписям');
  } catch (error) { toast(String(error), true); }
  finally { busy = false; }
}
function exportConfig() {
  const data = { version: 1, config, captions: images.map(({ name, caption }) => ({ name, caption })) };
  const blob = new Blob([JSON.stringify(data, null, 2)], { type: 'application/json' });
  const url = URL.createObjectURL(blob); const a = document.createElement('a');
  a.href = url; a.download = 'flow-creator-studio-project.json'; a.click(); setTimeout(() => URL.revokeObjectURL(url), 1000);
  toast('Настройки экспортированы. Изображения остаются в вашей папке.');
}
async function importConfig(file: File) {
  if (isRunning()) { toast('Дождитесь окончания обучения.', true); return; }
  try {
    if (file.size > 2_000_000) throw new Error('Файл проекта слишком большой.');
    const data = JSON.parse(await file.text());
    if (data.version !== 1 || !data.config || typeof data.config !== 'object') throw new Error('Неизвестный формат проекта.');
    const next = { ...defaults };
    for (const key of Object.keys(defaults) as (keyof Config)[]) if (typeof data.config[key] === typeof defaults[key]) Object.assign(next, { [key]: data.config[key] });
    if (!['sdxl', 'sd15'].includes(next.architecture) || !(next.preset in presets) || !['fp16', 'bf16'].includes(next.precision) || !['managed', 'external'].includes(next.engineMode)) throw new Error('Некорректные параметры проекта.');
    if (data.config.engineMode === undefined && next.python && next.scriptsDir) next.engineMode = 'external';
    const numericErrors = validate(next, 1, true).filter(message => /эпох|ранг|rate|Повторы|Название|триггер/i.test(message));
    if (numericErrors.length) throw new Error(numericErrors.join(' '));
    // A native dataset is the source of truth: imported JSON must not silently
    // replace captions in memory without updating the actual training files.
    releasePreviews(); images = [];
    if (!['', 'sd15-base', 'sdxl-base'].includes(next.modelId)) throw new Error('Неизвестная базовая модель.');
    config = next; applyManagedEngine(config, engine); syncModel(config, models); save(); render(); toast('Проект импортирован. Загрузите папку датасета для обучения.');
  } catch (error) { toast(String(error), true); }
}
async function startTraining() {
  if (isRunning() || busy) return;
  const errors = validate(config, images.length, desktop, engine);
  if (errors.length) { openModal(`<div class="modal-heading"><h2>Ещё немного подготовки</h2><button class="icon-button" data-close aria-label="Закрыть">${icon('close')}</button></div><p class="modal-description">Перед запуском нужно закончить эти шаги:</p><ul class="validation-list">${errors.map(error => `<li>${icon('info')}<span>${e(error)}</span></li>`).join('')}</ul><div class="modal-footer"><button class="button primary" data-close-action>Понятно ${icon('check')}</button></div>`).querySelector('[data-close-action]')?.addEventListener('click', () => document.querySelector<HTMLDialogElement>('#modal')!.close()); return; }
  busy = true; updateRuntimePanel();
  try {
    runtime = await invoke<Runtime>('start_training', { config });
    beginPolling(); render(); toast('Обучение запущено');
  } catch (error) { toast(String(error), true); }
  finally { busy = false; updateRuntimePanel(); }
}
function updateRuntimePanel() {
  const panel = document.querySelector('#runtime-panel');
  if (panel) { panel.innerHTML = runtimePanel(); panel.querySelectorAll<HTMLButtonElement>('[data-action]').forEach(button => button.addEventListener('click', () => void action(button.dataset.action!))); }
}
async function pollRuntime() {
  if (polling || !desktop) return;
  polling = true;
  try {
    const oldStatus = runtime.status;
    runtime = await invoke<Runtime>('get_runtime');
    if (runtime.status !== oldStatus) { render(); if (runtime.status === 'completed') toast('Обучение завершено. Проверьте папку результата.'); }
    else updateRuntimePanel();
    if (!isRunning() && pollTimer) { clearInterval(pollTimer); pollTimer = undefined; }
  } catch (error) { if (pollTimer) clearInterval(pollTimer); pollTimer = undefined; toast(`Не удалось получить состояние обучения: ${String(error)}`, true); }
  finally { polling = false; }
}
function beginPolling() { if (!pollTimer) pollTimer = setInterval(() => void pollRuntime(), 1500); }
function updateEnginePanel() {
  const panel = document.querySelector('#engine-panel');
  if (!panel) return;
  const details = panel.querySelector<HTMLDetailsElement>('details');
  const pre = panel.querySelector('pre');
  const wasOpen = details?.open;
  const scroll = pre?.scrollTop || 0;
  const atBottom = !pre || pre.scrollHeight - pre.clientHeight - pre.scrollTop < 30;
  panel.innerHTML = engineCard(engine, desktop, isRunning());
  const nextDetails = panel.querySelector<HTMLDetailsElement>('details');
  if (nextDetails && wasOpen !== undefined) nextDetails.open = wasOpen;
  const nextPre = panel.querySelector('pre');
  if (nextPre) nextPre.scrollTop = atBottom ? nextPre.scrollHeight : scroll;
  panel.querySelectorAll<HTMLButtonElement>('[data-action]').forEach(button => button.addEventListener('click', () => void action(button.dataset.action!)));
}
function bindIntegrationPreferences() {
  document.querySelectorAll<HTMLInputElement>('[data-integration]').forEach(input => input.addEventListener('change', async () => {
    if (!desktop || integrationSaving) { input.checked = !!integration.preferences[input.dataset.integration as keyof IntegrationSettings['preferences']]; return; }
    integrationSaving = true;
    const next = { ...integration.preferences, [input.dataset.integration!]: input.checked };
    try { await invoke('save_integration_preferences', { preferences: next }); integration.preferences = next; }
    catch (error) { input.checked = !input.checked; toast(String(error), true); }
    finally { integrationSaving = false; void pollIntegrations(); }
  }));
}
function updateIntegrationPanel() {
  const panel = document.querySelector('#update-panel');
  if (panel) {
    panel.innerHTML = updatePanel(update, desktop, isRunning() || engine.status === 'installing' || transferring(models));
    panel.querySelectorAll<HTMLButtonElement>('[data-action]').forEach(button => button.addEventListener('click', () => void action(button.dataset.action!)));
  }
  const discord = document.querySelector('#discord-state'); if (discord) discord.textContent = integration.discordStatus;

}
async function pollIntegrations() {
  if (!desktop || integrationPolling) return;
  integrationPolling = true;
  try {
    const [settings, state] = await Promise.all([invoke<IntegrationSettings>('get_integration_settings'), invoke<UpdateSnapshot>('get_update_status')]);
    const first = !integrationLoaded; const before = update.status;
    integration = settings; update = state; integrationLoaded = true;
    if (first && page === 'settings') { render(); }
    else updateIntegrationPanel();
    if (before !== 'available' && update.status === 'available') toast(`Доступно обновление Flow ${update.version}. Откройте настройки.`);
  } catch (error) { if (!integrationLoaded) toast(`Не удалось прочитать настройки интеграций: ${String(error)}`, true); }
  finally { integrationPolling = false; }
}
function updateModelLibrary() {
  const panel = document.querySelector('#model-library');
  if (panel) {
    panel.innerHTML = modelLibrary(models, config.modelId, desktop, isRunning(), modelsLoaded);
    panel.querySelectorAll<HTMLButtonElement>('[data-action]').forEach(button => button.addEventListener('click', () => void action(button.dataset.action!)));
  }
  const storage = document.querySelector('#model-storage-settings');
  if (storage) {
    storage.innerHTML = modelStorageCard(models, desktop, isRunning(), modelsLoaded);
    storage.querySelectorAll<HTMLButtonElement>('[data-action]').forEach(button => button.addEventListener('click', () => void action(button.dataset.action!)));
  }
}
async function pollModels() {
  if (!desktop || modelsPolling) return;
  modelsPolling = true;
  try {
    const before = models.transfer.status;
    models = await invoke<ModelSnapshot>('get_models'); modelsLoaded = true;
    if (!isRunning() && syncModel(config, models)) {
      save();
      if (page === 'overview') render();
      const path = document.querySelector<HTMLInputElement>('[data-config="model"]');
      if (path && document.activeElement !== path) path.value = config.model;
    }
    updateModelLibrary(); updateRuntimePanel();
    if (transferring(models)) { if (!modelsTimer) modelsTimer = setInterval(() => void pollModels(), 1000); }
    else if (modelsTimer) { clearInterval(modelsTimer); modelsTimer = undefined; }
    if (['downloading', 'verifying', 'pausing'].includes(before) && models.transfer.status === 'completed') toast('Модель проверена и готова к обучению.');
    if (before !== 'failed' && models.transfer.status === 'failed') toast(models.transfer.error || 'Не удалось скачать модель.', true);
  } catch (error) {
    modelsLoaded = false;
    if (modelsTimer) { clearInterval(modelsTimer); modelsTimer = undefined; }
    updateModelLibrary(); toast(`Не удалось проверить модели: ${String(error)}`, true);
  } finally { modelsPolling = false; }
}
async function pollEngine() {
  if (!desktop || enginePolling) return;
  enginePolling = true;
  try {
    const before = engine.status;
    engine = await invoke<EngineSnapshot>('get_engine_status');
    const connected = applyManagedEngine(config, engine);
    if (connected) save();
    if (before !== engine.status && (page === 'overview' || page === 'settings' && config.engineMode === 'managed')) render();
    else { updateEnginePanel(); updateRuntimePanel(); }
    if (connected && page === 'training') {
      const output = document.querySelector<HTMLInputElement>('[data-config="outputDir"]');
      if (output && document.activeElement !== output) output.value = config.outputDir;
    }
    if (engine.status === 'installing') {
      if (!engineTimer) engineTimer = setInterval(() => void pollEngine(), 1500);
    } else if (engineTimer) { clearInterval(engineTimer); engineTimer = undefined; }
    if (before === 'installing' && engine.status === 'installed') toast(engine.health?.cudaAvailable ? 'Kohya установлена. CUDA и пути готовы к обучению.' : 'Kohya установлена. Проверьте NVIDIA и драйвер CUDA в настройках.');
    if (before === 'installing' && engine.status === 'failed') toast(engine.error || 'Установка не завершилась. Подробности в настройках.', true);
  } catch (error) {
    if (engineTimer) clearInterval(engineTimer); engineTimer = undefined;
    engine = { ...engine, status: 'failed', stage: 'Не удалось проверить установку', error: String(error) };
    updateEnginePanel(); toast(String(error), true);
  } finally { enginePolling = false; }
}
async function action(name: string) {
  if (updateApplying(update) && name !== 'help' && name !== 'export') { toast('Дождитесь завершения обновления приложения.'); return; }
  if (name === 'check-updates' || name === 'install-update') {
    if (!desktop || busy || updateBusy(update)) return;
    busy = true;
    try {
      update = { ...update, status: name === 'check-updates' ? 'checking' : 'downloading', error: null }; updateIntegrationPanel();
      update = await invoke<UpdateSnapshot>(name === 'check-updates' ? 'check_updates' : 'install_update');
      updateIntegrationPanel();
    } catch (error) { await pollIntegrations(); toast(String(error), true); }
    finally { busy = false; }
    return;
  }
  if (name === 'choose-models-directory' || name === 'reset-models-directory') {
    if (!desktop || busy || isRunning() || transferring(models)) return;
    busy = true;
    try {
      let directory: string | null = null;
      if (name === 'choose-models-directory') {
        const { open } = await import('@tauri-apps/plugin-dialog');
        const selected = await open({ directory: true, multiple: false, title: 'Куда скачивать базовые модели' });
        if (typeof selected !== 'string') return;
        directory = selected;
      }
      models = await invoke<ModelSnapshot>('set_models_directory', { directory }); modelsLoaded = true;
      syncModel(config, models); save(); render(); toast('Папка моделей сохранена. Файлы в прежней папке остались на месте.');
    } catch (error) { toast(String(error), true); }
    finally { busy = false; }
    return;
  }
  if (name === 'refresh-models') { await pollModels(); return; }
  if (name.startsWith('choose-model:') || name.startsWith('download-model:')) {
    if (!desktop || busy || isRunning() || transferring(models)) return;
    const id = name.slice(name.indexOf(':') + 1);
    if (!chooseModel(config, models, id)) return;
    save(); render();
    if (name.startsWith('download-model:')) {
      busy = true;
      try { models = await invoke<ModelSnapshot>('download_model', { id }); updateModelLibrary(); void pollModels(); }
      catch (error) { toast(String(error), true); }
      finally { busy = false; }
    }
    return;
  }
  if (name === 'pause-model') {
    if (!desktop || busy || !transferring(models)) return;
    busy = true;
    try { await invoke('pause_model_download'); models.transfer.status = 'pausing'; updateModelLibrary(); void pollModels(); }
    catch (error) { toast(String(error), true); }
    finally { busy = false; }
    return;
  }
  if (name === 'choose-engine-directory' || name === 'reset-engine-directory') {
    if (!desktop || busy || isRunning() || engine.status === 'installing') return;
    busy = true;
    try {
      let directory: string | null = null;
      if (name === 'choose-engine-directory') {
        const { open } = await import('@tauri-apps/plugin-dialog');
        const selected = await open({ directory: true, multiple: false, title: 'Куда установить Kohya и зависимости' });
        if (typeof selected !== 'string') return;
        directory = selected;
      }
      engine = await invoke<EngineSnapshot>('set_engine_directory', { directory });
      if (config.engineMode === 'managed') { config.python = ''; config.scriptsDir = ''; applyManagedEngine(config, engine); save(); }
      render(); toast(engine.status === 'installed' ? 'Среда найдена. Пути подключены автоматически.' : 'Папка сохранена. Нажмите «Установить Kohya».');
    } catch (error) { toast(String(error), true); }
    finally { busy = false; }
    return;
  }
  if (name === 'install-engine') {
    if (!desktop || isRunning() || busy || engine.status === 'installing') return;
    busy = true;
    try { engine = await invoke<EngineSnapshot>('install_engine'); render(); void pollEngine(); }
    catch (error) { toast(String(error), true); }
    finally { busy = false; }
    return;
  }
  if (name === 'cancel-engine') {
    if (busy) return;
    busy = true;
    try { engine = await invoke<EngineSnapshot>('cancel_engine_install'); updateEnginePanel(); void pollEngine(); }
    catch (error) { toast(String(error), true); }
    finally { busy = false; }
    return;
  }
  if (name === 'import') return importDataset();
  if (name === 'captions') return addCaptions();
  if (name === 'export') return exportConfig();
  if (name === 'import-config') { document.querySelector<HTMLInputElement>('#config-input')?.click(); return; }
  if (name === 'start') return startTraining();
  if (name === 'stop') {
    try { runtime = await invoke<Runtime>('stop_training'); render(); toast('Обучение остановлено. Уже записанные файлы сохранены.'); }
    catch (error) { toast(String(error), true); } return;
  }
  if (name === 'check-engine') {
    if (!desktop) { toast('Проверка окружения доступна в настольном приложении.'); return; }
    busy = true; render();
    try { const result = await invoke<string>('check_engine', { python: config.python, scriptsDir: config.scriptsDir }); toastAfterRender(result); }
    catch (error) { toastAfterRender(String(error), true); }
    finally { busy = false; render(); } return;
  }
  if (name === 'help') {
    openModal(`<div class="modal-heading"><h2>Ваша первая LoRA</h2><button class="icon-button" data-close aria-label="Закрыть">${icon('close')}</button></div><div class="help-content"><p>LoRA — небольшое дополнение к базовой модели, которое учит её вашему персонажу, предмету или стилю.</p><ol><li><strong>Подготовьте изображения.</strong> Возьмите чёткие примеры с разным фоном и ракурсами.</li><li><strong>Добавьте подписи.</strong> Используйте один триггер и опишите содержимое каждого изображения.</li><li><strong>Выберите базовую модель.</strong> LoRA для SDXL работает с совместимыми моделями SDXL.</li><li><strong>Подключите Kohya.</strong> В настройках выберите автоматическую установку и нажмите «Установить Kohya». Пути подключатся сами.</li><li><strong>Запустите обучение.</strong> Начните с профиля «Баланс» и оценивайте сохранённые версии LoRA.</li></ol><div class="notice">${icon('info')}<span>Обучение требует совместимой видеокарты и установленной среды Kohya. Flow creator studio устанавливает среду в свою папку. Базовую модель можно скачать в разделе «Обучение». Драйвер NVIDIA устанавливается отдельно.</span></div></div>`);
  }
}
render();
if (desktop) void (async () => {
  await pollIntegrations();
  setInterval(() => void pollIntegrations(), 1500);
  await pollModels();
  await pollEngine();
  await pollRuntime();
  if (isRunning()) beginPolling();
  if (config.datasetDir) {
    try { images = await invoke<DatasetImage[]>('scan_dataset', { dir: config.datasetDir }); render(); }
    catch (error) { toast(`Не удалось восстановить датасет: ${String(error)}`, true); }
  }
})();
