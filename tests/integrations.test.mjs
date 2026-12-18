import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';
const exports = {};
runInNewContext(ts.transpileModule(readFileSync(new URL('../src/integrations.ts', import.meta.url), 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
}).outputText, { exports, require: () => ({ icon: () => '<svg></svg>' }) });
const { updatePanel, integrationCards, initialIntegration, initialUpdate, updateBusy, updateApplying } = exports;
test('private updates require a token and do not interrupt active work', () => {
  const update = { ...initialUpdate, status: 'available', version: '0.6.0' };
  let html = updatePanel(update, false, true, false);
  assert.match(html, /data-action="install-update" disabled/);
  html = updatePanel(update, true, true, true);
  assert.match(html, /data-action="install-update" disabled/);
  html = updatePanel(update, true, true, false);
  assert.doesNotMatch(html, /data-action="install-update" disabled/);
});
test('untrusted release notes and network errors are escaped', () => {
  const html = updatePanel({ ...initialUpdate, status: 'error', version: '<img>', notes: '<script>bad()</script>', error: '<iframe>' }, true, true, false);
  assert.ok(!html.includes('<script>')); assert.ok(!html.includes('<iframe>')); assert.match(html, /&lt;script&gt;/);
});
test('signature verification is distinct from transfer progress', () => {
  const html = updatePanel({ ...initialUpdate, status: 'verifying', downloaded: 20, total: 20 }, true, true, false);
  assert.match(html, /Проверяем подпись/); assert.match(html, /indeterminate/);
  assert.equal(updateApplying({ status: 'checking' }), false); assert.equal(updateBusy({ status: 'checking' }), true);
  assert.equal(updateApplying({ status: 'installing' }), true);
});
test('token field is never populated from settings and Discord has an opt-out', () => {
  const html = integrationCards({ ...initialIntegration, tokenConfigured: true }, initialUpdate, true, true, false);
  assert.match(html, /id="update-token" type="password"/);
  assert.doesNotMatch(html, /id="update-token"[^>]*value=/);
  assert.match(html, /data-integration="discordEnabled"/);
  assert.match(html, /Contents: Read-only/);
});
