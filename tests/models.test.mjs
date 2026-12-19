import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';
const catalog = JSON.parse(readFileSync(new URL('../src-tauri/src/model-catalog.json', import.meta.url), 'utf8'));
const exports = {};
runInNewContext(ts.transpileModule(readFileSync(new URL('../src/models.ts', import.meta.url), 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, esModuleInterop: true },
}).outputText, { exports, require: path => path === './icons' ? { icon: () => '<svg></svg>' } : catalog });
const { initialModels, chooseModel, syncModel, modelLibrary, modelStorage } = exports;
const installed = structuredClone(initialModels);
installed.models.forEach(model => { model.ready = true; model.path = `C:/Flow/models/${model.fileName}`; });

test('choosing a downloaded model supplies the matching architecture and file', () => {
  const config = { model: 'D:/old.safetensors', architecture: 'sdxl', modelId: '' };
  assert.equal(chooseModel(config, installed, 'sd15-base'), true);
  assert.equal(config.architecture, 'sd15'); assert.equal(config.modelId, 'sd15-base');
  assert.equal(config.model, installed.models[0].path);
  chooseModel(config, installed, 'sdxl-base'); assert.equal(config.architecture, 'sdxl');
});
test('incomplete or missing downloads never leave an old model selected for training', () => {
  const config = { model: 'D:/old.safetensors', architecture: 'sd15', modelId: '' };
  chooseModel(config, initialModels, 'sdxl-base'); assert.equal(config.model, '');
  assert.equal(config.architecture, 'sdxl');
  syncModel(config, installed); assert.equal(config.model, installed.models[1].path);
  syncModel(config, initialModels); assert.equal(config.model, '');
  assert.equal(chooseModel(config, installed, '../unknown'), false);
});
test('polling leaves manually selected checkpoints untouched', () => {
  const config = { model: 'D:/custom.safetensors', architecture: 'sdxl', modelId: '' };
  assert.equal(syncModel(config, installed), false); assert.equal(config.model, 'D:/custom.safetensors');
});
test('catalog pins exact model versions, hashes, sizes and license links', () => {
  assert.equal(catalog.length, 2);
  for (const model of catalog) {
    assert.match(model.sha256, /^[a-f0-9]{64}$/); assert.ok(model.size > 6e9);
    assert.match(model.url, /^https:\/\/huggingface.co\/.+\/resolve\/[a-f0-9]{40}\/[^/]+\.safetensors$/);
    assert.match(model.licenseUrl, /^https:\/\/huggingface.co\//);
  }
});
test('UI separates hash verification from downloading and escapes remote error text', () => {
  const state = structuredClone(initialModels);
  state.transfer = { id: 'sd15-base', status: 'verifying', downloaded: 7703324286, total: 7703324286 };
  let html = modelLibrary(state, 'sd15-base', true, false, true);
  assert.match(html, /Проверяем SHA-256/); assert.match(html, /indeterminate/);
  state.transfer.status = 'failed'; state.transfer.error = '<img src=x onerror=alert(1)>';
  html = modelLibrary(state, '', true, false, true);
  assert.ok(!html.includes('<img')); assert.match(html, /&lt;img/);
  assert.match(modelLibrary(state, '', false, false, true), /disabled/);
});

test('model storage path is escaped and cannot change during training or downloads', () => {
  const state = { ...structuredClone(initialModels), directory: 'D:/Модели & LoRA', defaultDirectory: 'C:/Flow/models' };
  const html = modelStorage(state, true, false, true);
  assert.match(html, /D:\/Модели &amp; LoRA/);
  assert.match(html, /data-action="choose-models-directory" >/);
  assert.match(html, /data-action="reset-models-directory"/);
  assert.match(modelStorage(state, true, true, true), /data-action="choose-models-directory" disabled/);
  state.transfer.status = 'verifying';
  assert.match(modelStorage(state, true, false, true), /data-action="choose-models-directory" disabled/);
});
test('existing model offers verification without another download', () => {
  const state = structuredClone(initialModels); state.models[0].canVerify = true;
  assert.match(modelLibrary(state, '', true, false, true), /Проверить и выбрать/);
});
