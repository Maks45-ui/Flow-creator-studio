import { test } from 'node:test';
import assert from 'node:assert/strict';
import { needsIntegrationChecks } from '../.github/scripts/integration-checks.mjs';
const before = {
  'src-tauri/Cargo.toml': '[package]\nname = "lora-studio"\nversion = "0.9.0"\n[dependencies]\nsha2 = "0.10"\n',
  'src-tauri/Cargo.lock': '[[package]]\nname = "lora-studio"\nversion = "0.9.0"\n[[package]]\nname = "sha2"\nversion = "0.10.9"\n',
  'src-tauri/tauri.conf.json': JSON.stringify({ version: '0.9.0', plugins: { updater: { requireSignedVersion: true } } }),
};
test('cosmetic changes with app version bumps do not repeat unchanged runtime downloads', async () => {
  const after = Object.fromEntries(Object.entries(before).map(([path, text]) => [path, text.replace('0.9.0', '0.9.1')]));
  assert.equal(await needsIntegrationChecks(['src/appearance.css', ...Object.keys(before)], async p => before[p], async p => after[p]), false);
});
test('native source or model manifests always require full integration checks', async () => {
  for (const path of ['src-tauri/src/main.rs', 'src-tauri/src/models.rs', 'src-tauri/src/installer.rs', 'src-tauri/src/model-catalog.json', 'src-tauri/src/engine-manifest.json', 'src-tauri/build.rs']) {
    assert.equal(await needsIntegrationChecks([path], () => '', () => ''), true);
  }
});
test('dependency and updater configuration changes remain covered by full checks', async () => {
  for (const [path, changed] of [
    ['src-tauri/Cargo.toml', before['src-tauri/Cargo.toml'].replace('0.10', '0.11')],
    ['src-tauri/Cargo.lock', before['src-tauri/Cargo.lock'].replace('0.10.9', '0.10.10')],
    ['src-tauri/tauri.conf.json', before['src-tauri/tauri.conf.json'].replace('true', 'false')],
  ]) assert.equal(await needsIntegrationChecks([path], async p => before[p], async () => changed), true);
});
