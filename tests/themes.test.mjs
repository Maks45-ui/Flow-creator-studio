import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';

function environment({ stored, systemDark = true, blockedStorage = false } = {}) {
  const memory = new Map(stored ? [['flow.creator.theme', stored]] : []);
  const buttons = ['light', 'dark', 'system', 'pink', 'zakaz', 'crimson-moon', 'blueviolet-dusk', 'boykisser'].map(id => ({
    dataset: { themeOption: id }, attributes: {}, selected: false,
    setAttribute(key, value) { this.attributes[key] = value; },
    classList: { toggle() {} },
  }));
  const media = { matches: systemDark, addEventListener(_type, listener) { this.onChange = listener; } };
  const label = { textContent: '' };
  const document = { documentElement: { dataset: {} }, querySelectorAll: () => buttons, querySelector: () => label };
  const localStorage = {
    getItem(key) { if (blockedStorage) throw new Error('blocked'); return memory.get(key) ?? null; },
    setItem(key, value) { if (blockedStorage) throw new Error('blocked'); memory.set(key, value); },
  };
  class AudioStub { setEnabled(value) { this.enabled = value; } }
  const exports = {};
  const source = ts.transpileModule(readFileSync(new URL('../src/theme.ts', import.meta.url), 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  runInNewContext(source, { exports, require: () => ({ ThemeClickAudio: AudioStub }), document, localStorage, window: { matchMedia: () => media } });
  return { ...exports, memory, buttons, media, label, document };
}

test('a saved Flow theme is restored and invalid stored values fall back safely', () => {
  const env = environment({ stored: 'crimson-moon' });
  new env.ThemeController();
  assert.equal(env.document.documentElement.dataset.theme, 'crimson-moon');
  const invalid = environment({ stored: '<script>' });
  assert.equal(invalid.savedTheme(), 'dark');
});

test('system mode follows Windows changes; an explicit choice stays fixed', () => {
  const env = environment({ stored: 'system' });
  const controller = new env.ThemeController();
  assert.equal(env.document.documentElement.dataset.theme, 'dark');
  env.media.matches = false; env.media.onChange();
  assert.equal(env.document.documentElement.dataset.theme, 'light');
  assert.equal(env.label.textContent, 'Системная · светлая');
  controller.select('pink');
  env.media.matches = true; env.media.onChange();
  assert.equal(env.document.documentElement.dataset.theme, 'pink');
  assert.equal(env.memory.get('flow.creator.theme'), 'pink');
});

test('all eight choices apply and report the active option accessibly', () => {
  const env = environment(); const controller = new env.ThemeController();
  for (const { id } of env.themes) {
    controller.select(id);
    const selected = env.buttons.filter(button => button.attributes['aria-pressed'] === 'true');
    assert.equal(selected.length, 1); assert.equal(selected[0].dataset.themeOption, id);
    assert.equal(env.document.documentElement.dataset.theme, id === 'system' ? 'dark' : id);
  }
  controller.select('unknown');
  assert.equal(controller.selected, 'boykisser');
});

test('themes keep working when persistent storage is unavailable', () => {
  const env = environment({ blockedStorage: true });
  const controller = new env.ThemeController();
  assert.doesNotThrow(() => controller.select('blueviolet-dusk'));
  assert.equal(env.document.documentElement.dataset.theme, 'blueviolet-dusk');
});
