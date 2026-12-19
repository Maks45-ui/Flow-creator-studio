// Runs only after build/tests. App updates use public URLs without authentication.
import { readFile, writeFile } from 'node:fs/promises';
const repository = process.env.GITHUB_REPOSITORY;
if (repository !== 'Maks45-ui/Flow-creator-studio') throw new Error('Unexpected release repository');
const token = process.env.GITHUB_TOKEN;
if (!token) throw new Error('Missing GitHub Actions token');
const config = JSON.parse(await readFile('src-tauri/tauri.conf.json', 'utf8'));
const version = config.version;
if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error('Expected stable app version');
const headers = { Authorization: `Bearer ${token}`, Accept: 'application/vnd.github+json', 'X-GitHub-Api-Version': '2022-11-28' };
async function api(path, method = 'GET', body) {
  const response = await fetch(`https://api.github.com/repos/${repository}${path}`, { method, headers: { ...headers, 'Content-Type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  if (!response.ok) throw new Error(`Release API returned HTTP ${response.status}`);
  return response.status === 204 ? null : response.json();
}
const info = await api('');
if (info.private) throw new Error('Token-free updates require a public repository');
const tag = `v${version}`;
const existingResponse = await fetch(`https://api.github.com/repos/${repository}/releases/tags/${tag}`, { headers });
if (existingResponse.status !== 404 && !existingResponse.ok) throw new Error(`Cannot read release: HTTP ${existingResponse.status}`);
let release = existingResponse.ok ? await existingResponse.json() : null;
if (release && release.target_commitish !== process.env.GITHUB_SHA) throw new Error('This version already exists for another commit. Bump the app version before publishing.');
if (release && !release.draft) {
  console.log(`Public release ${tag} is already published for this commit.`);
  process.exit(0);
}
const notes = `Flow creator studio ${version}\n\nВыбор папки для базовых моделей в настройках и библиотеке SD 1.5 / SDXL. Сохранение пути после перезапуска, продолжение загрузок и проверка уже скачанных моделей без повторной загрузки. Существующие файлы сохраняются при смене папки.\n\nСборка: ${process.env.GITHUB_SHA}`;
if (!release) release = await api('/releases', 'POST', { tag_name: tag, target_commitish: process.env.GITHUB_SHA, name: `Flow creator studio ${version}`, body: notes, draft: true, prerelease: false });
async function upload(name, bytes, contentType = 'application/octet-stream') {
  const previous = release.assets?.find(asset => asset.name === name);
  if (previous) await api(`/releases/assets/${previous.id}`, 'DELETE');
  const url = release.upload_url.replace(/\{.*$/, '') + `?name=${encodeURIComponent(name)}`;
  const response = await fetch(url, { method: 'POST', headers: { ...headers, 'Content-Type': contentType }, body: bytes });
  if (!response.ok) throw new Error(`Asset upload failed for ${name}: HTTP ${response.status}`);
  return response.json();
}
await upload('Flow-Creator-Studio-Setup.exe', await readFile('downloads/Flow-Creator-Studio-Setup.exe'));
for (const name of ['Flow-Creator-Studio.exe', 'Flow-Creator-Studio-Setup.exe.sig', 'SHA256SUMS.txt', 'START-HERE.md']) await upload(name, await readFile(`downloads/${name}`));
const manifest = {
  version, notes, pub_date: new Date().toISOString(),
  platforms: { 'windows-x86_64': { signature: (await readFile('downloads/Flow-Creator-Studio-Setup.exe.sig', 'utf8')).trim(), url: `https://github.com/${repository}/releases/download/${tag}/Flow-Creator-Studio-Setup.exe` } },
};
await writeFile('downloads/latest.json', JSON.stringify(manifest, null, 2) + '\n');
await upload('latest.json', Buffer.from(JSON.stringify(manifest)), 'application/json');
release = await api(`/releases/${release.id}`, 'PATCH', { draft: false, make_latest: 'true' });
// No headers or credentials: this is the same public channel the app uses.
let verified = false;
for (let attempt = 0; attempt < 10; attempt++) {
  const response = await fetch(`https://github.com/${repository}/releases/latest/download/latest.json`);
  if (response.ok && (await response.json()).version === version) { verified = true; break; }
  await new Promise(resolve => setTimeout(resolve, 2000));
}
if (!verified) throw new Error('Anonymous update manifest check failed');
console.log(`Published and verified public update ${tag}: ${release.html_url}`);
