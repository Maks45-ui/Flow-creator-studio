import { ThemeClickAudio } from './theme-click-audio';

export const themes = [
  { id: 'light', label: 'Светлая', description: 'Чистый нейтральный фон', group: 'standard' },
  { id: 'dark', label: 'Тёмная', description: 'Графит и холодный синий', group: 'standard' },
  { id: 'system', label: 'Системная', description: 'Следует за Windows', group: 'standard' },
  { id: 'pink', label: 'Розовая', description: 'Светлая пудра и ягодный акцент', group: 'extra' },
  { id: 'zakaz', label: 'Заказ', description: 'Уголь, янтарь и бордо', group: 'extra' },
  { id: 'crimson-moon', label: 'Багровая Луна', description: 'Уголь и приглушённый красный', group: 'extra' },
  { id: 'blueviolet-dusk', label: 'Синелетовые сумерки', description: 'Холодный синий и лаванда', group: 'extra' },
  { id: 'boykisser', label: 'Бойкиссер', description: 'Обои, прозрачные панели и звук клика', group: 'custom' },
] as const;
export type Theme = typeof themes[number]['id'];
export type ResolvedTheme = Exclude<Theme, 'system'>;
const key = 'flow.creator.theme';
export function isTheme(value: unknown): value is Theme { return themes.some(theme => theme.id === value); }
export function savedTheme(): Theme {
  try { const value = localStorage.getItem(key); return isTheme(value) ? value : 'dark'; }
  catch { return 'dark'; }
}
export function resolveTheme(theme: Theme, dark: boolean): ResolvedTheme {
  return theme === 'system' ? dark ? 'dark' : 'light' : theme;
}
export class ThemeController {
  private readonly systemDark = window.matchMedia('(prefers-color-scheme: dark)');
  private readonly audio = new ThemeClickAudio();
  selected = savedTheme();
  constructor() {
    this.apply();
    this.systemDark.addEventListener('change', () => { if (this.selected === 'system') this.apply(); });
  }
  private apply() {
    const resolved = resolveTheme(this.selected, this.systemDark.matches);
    document.documentElement.dataset.theme = resolved;
    this.audio.setEnabled(resolved === 'boykisser');
    this.sync();
  }
  sync() {
    document.querySelectorAll<HTMLButtonElement>('[data-theme-option]').forEach(button => {
      const selected = button.dataset.themeOption === this.selected;
      button.setAttribute('aria-pressed', String(selected));
      button.classList.toggle('selected', selected);
    });
    const label = document.querySelector('#theme-state');
    if (label) {
      const name = themes.find(theme => theme.id === this.selected)!.label;
      label.textContent = this.selected === 'system' ? `${name} · ${this.systemDark.matches ? 'тёмная' : 'светлая'}` : name;
    }
  }
  select(value: unknown) {
    if (!isTheme(value)) return;
    this.selected = value;
    this.apply();
    try { localStorage.setItem(key, value); } catch { /* Still applies in this window. */ }
  }
}
