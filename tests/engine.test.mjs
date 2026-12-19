import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';

function module(name, dependencies = {}, localStorage = {}) {
  const exports = {};
  const source = ts.transpileModule(readFileSync(new URL(`../src/${name}.ts`, import.meta.url), 'utf8'), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  runInNewContext(source, { exports, require: path => dependencies[path], localStorage });
  return exports;
}
const model = module('model');
const engine = module('engine', { './icons': { icon: () => '<svg></svg>' } });
const installed = {
  ...engine.initialEngine, status: 'installed', supported: true,
  python: 'C:/Flow/engine/.venv/Scripts/python.exe', scriptsDir: 'C:/Flow/engine/sd-scripts', outputDir: 'C:/Flow/outputs',
  health: { torch: '2.11.0+cu128', cudaAvailable: true },
};

test('successful managed installation supplies paths while preserving a chosen output folder', () => {
  const config = { ...model.defaults, outputDir: 'D:/My LoRAs' };
  assert.equal(engine.applyManagedEngine(config, installed), true);
  assert.equal(config.python, installed.python); assert.equal(config.scriptsDir, installed.scriptsDir);
  assert.equal(config.outputDir, 'D:/My LoRAs');
  assert.equal(engine.applyManagedEngine(config, installed), false);
  const fresh = { ...model.defaults }; engine.applyManagedEngine(fresh, installed);
  assert.equal(fresh.outputDir, installed.outputDir);
});

test('failed installs never populate paths or replace an external setup', () => {
  const config = { ...model.defaults };
  assert.equal(engine.applyManagedEngine(config, { ...installed, status: 'failed' }), false);
  assert.equal(config.python, '');
  const external = { ...model.defaults, engineMode: 'external', python: 'D:/Python.exe', scriptsDir: 'D:/Kohya' };
  assert.equal(engine.applyManagedEngine(external, installed), false);
  assert.equal(external.python, 'D:/Python.exe');
});

test('training distinguishes dependencies installed from CUDA actually ready', () => {
  const config = { ...model.defaults, model: 'base.safetensors', datasetDir: 'images' };
  engine.applyManagedEngine(config, installed);
  assert.equal(model.validate(config, 20, true, installed).length, 0);
  const missingGpu = { ...installed, health: { ...installed.health, cudaAvailable: false } };
  assert.match(model.validate(config, 20, true, missingGpu).join(' '), /CUDA/);
  assert.match(model.validate(config, 20, true, { status: 'installing' }).join(' '), /завершения установки/);
  assert.match(model.validate(config, 20, true, { status: 'failed' }).join(' '), /Установите Kohya/);
});

test('old manual projects remain external after upgrading', () => {
  const legacy = { python: 'D:/Python.exe', scriptsDir: 'D:/Kohya' };
  const restored = module('model', {}, { getItem: () => JSON.stringify(legacy) }).restore();
  assert.equal(restored.engineMode, 'external');
  assert.equal(module('model', {}, { getItem: () => '{}' }).restore().engineMode, 'managed');
});

test('installer logs are escaped and no package-install percentage is fabricated', () => {
  const html = engine.engineCard({ ...installed, status: 'installing', stage: 'Dependencies', logs: ['<img src=x onerror=alert(1)>'] }, true, false);
  assert.match(html, /indeterminate/); assert.match(html, /&lt;img/); assert.doesNotMatch(html, /<img src=x/);
  const cpu = engine.engineCard({ ...installed, health: { ...installed.health, cudaAvailable: false } }, true, false);
  assert.doesNotMatch(cpu, /Готово к обучению/); assert.match(cpu, /CUDA недоступна/);
});

test('installation folder is visible and cannot be changed while installing or training', () => {
  const custom = { ...installed, installDirectory: 'D:/Мои модели/Kohya', defaultInstallDirectory: 'C:/Flow/engines' };
  const html = engine.engineCard(custom, true, false);
  assert.match(html, /D:\/Мои модели\/Kohya/);
  assert.match(html, /data-action="choose-engine-directory" >/);
  assert.match(html, /data-action="reset-engine-directory"/);
  for (const blocked of [engine.engineCard(custom, true, true), engine.engineCard({ ...custom, status: 'installing' }, true, false)]) {
    assert.match(blocked, /data-action="choose-engine-directory" disabled/);
    assert.match(blocked, /data-action="reset-engine-directory" disabled/);
  }
});
