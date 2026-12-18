export type Page = 'overview' | 'dataset' | 'training' | 'settings';
export type Preset = 'balanced' | 'detail' | 'light';
export interface Config {
  engineMode: 'managed' | 'external';
  name: string;
  trigger: string;
  architecture: 'sdxl' | 'sd15';
  model: string;
  modelId: string;
  datasetDir: string;
  outputDir: string;
  python: string;
  scriptsDir: string;
  preset: Preset;
  epochs: number;
  rank: number;
  learningRate: number;
  repeats: number;
  precision: 'fp16' | 'bf16';
}
export interface DatasetImage {
  name: string;
  preview: string;
  caption: string;
  width?: number;
  height?: number;
}
export interface Runtime {
  status: 'idle' | 'running' | 'completed' | 'failed' | 'stopped';
  logs: string[];
  step: number;
  total: number;
  startedAt?: number;
}
export const defaults: Config = {
  engineMode: 'managed',
  name: 'Моя первая LoRA', trigger: 'my_style', architecture: 'sdxl', model: '', modelId: '',
  datasetDir: '', outputDir: '', python: '', scriptsDir: '', preset: 'balanced',
  epochs: 10, rank: 32, learningRate: 0.0001, repeats: 10, precision: 'fp16',
};
export const presets: Record<Preset, {title: string; hint: string; rank: number; epochs: number; icon: string}> = {
  light: { title: 'Лёгкий', hint: 'Меньше памяти', rank: 16, epochs: 6, icon: 'leaf' },
  balanced: { title: 'Баланс', hint: 'Хорошая отправная точка', rank: 32, epochs: 10, icon: 'spark' },
  detail: { title: 'Детальный', hint: 'Больше ёмкость LoRA', rank: 64, epochs: 15, icon: 'sliders' },
};
export function restore(): Config {
  try {
    const saved = JSON.parse(localStorage.getItem('lora-studio.project') || '{}');
    const c = { ...defaults };
    for (const key of Object.keys(defaults) as (keyof Config)[]) {
      if (typeof saved[key] === typeof defaults[key]) Object.assign(c, { [key]: saved[key] });
    }
    if (!['sdxl', 'sd15'].includes(c.architecture)) c.architecture = 'sdxl';
    if (!(c.preset in presets)) c.preset = 'balanced';
    if (!['fp16', 'bf16'].includes(c.precision)) c.precision = 'fp16';
    if (saved.engineMode === undefined && c.python && c.scriptsDir) c.engineMode = 'external';
    if (!['managed', 'external'].includes(c.engineMode)) c.engineMode = 'managed';
    if (!['', 'sd15-base', 'sdxl-base'].includes(c.modelId)) { c.modelId = ''; c.model = ''; }
    return c;
  } catch { return { ...defaults }; }
}
export function persist(config: Config): boolean {
  try { localStorage.setItem('lora-studio.project', JSON.stringify(config)); return true; }
  catch { return false; }
}
export function validate(config: Config, count: number, desktop: boolean, engine?: { status: string; health?: { cudaAvailable: boolean } | null }): string[] {
  const errors: string[] = [];
  if (!desktop) errors.push('Запуск обучения доступен в настольном приложении. Здесь можно подготовить проект и экспортировать настройки.');
  if (!count) errors.push('Добавьте изображения в датасет.');
  if (!config.model.trim()) errors.push('Выберите базовую модель.');
  if (!config.datasetDir.trim()) errors.push('Выберите папку датасета в настольном приложении.');
  if (config.engineMode === 'managed') {
    if (engine?.status === 'installing') errors.push('Дождитесь завершения установки Kohya.');
    else if (engine?.status !== 'installed') errors.push('Установите Kohya в настройках — пути подключатся автоматически.');
    else if (!engine.health?.cudaAvailable) errors.push('Среда установлена, но CUDA не готова. Проверьте видеокарту и драйвер NVIDIA в настройках.');
  } else if (!config.python.trim() || !config.scriptsDir.trim()) errors.push('Подключите свою среду Kohya в настройках.');
  if (!config.outputDir.trim()) errors.push('Выберите папку для готовой LoRA.');
  if (!/^[\p{L}\p{N}_ -]{1,80}$/u.test(config.name.trim())) errors.push('Название: до 80 букв, цифр, пробелов, дефисов или подчёркиваний.');
  if (!config.trigger.trim()) errors.push('Укажите триггер для подписей.');
  if (!Number.isInteger(config.epochs) || config.epochs < 1 || config.epochs > 100) errors.push('Количество эпох должно быть от 1 до 100.');
  if (![16, 32, 64, 128].includes(config.rank)) errors.push('Выберите допустимый ранг LoRA.');
  if (!Number.isFinite(config.learningRate) || config.learningRate <= 0 || config.learningRate > 0.01) errors.push('Learning rate должен быть больше 0 и не больше 0.01.');
  if (!Number.isInteger(config.repeats) || config.repeats < 1 || config.repeats > 100) errors.push('Повторы должны быть от 1 до 100.');
  return errors;
}
