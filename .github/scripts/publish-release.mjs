// Runs only after build/tests. The repository and its update assets stay private.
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
if (!info.private) throw new Error('Private update distribution requires a private repository');
const tag = `v${version}`;
const existingResponse = await fetch(`https://api.github.com/repos/${repository}/releases/tags/${tag}`, { headers });
if (existingResponse.status !== 404 && !existingResponse.ok) throw new Error(`Cannot read release: HTTP ${existingResponse.status}`);
let release = existingResponse.ok ? await existingResponse.json() : null;
if (release && release.target_commitish !== process.env.GITHUB_SHA) throw new Error('This version already exists for another commit. Bump the app version before publishing.');
if (release && !release.draft) {
  console.log(`Private release ${tag} is already published for this commit.`);
  process.exit(0);
}
const notes = `Flow creator studio ${version}\n\nАвтоматическая проверка приватных обновлений, подписанные пакеты и Discord Rich Presence.\n\nСборка: ${process.env.GITHUB_SHA}`;
if (!release) release = await api('/releases', 'POST', { tag_name: tag, target_commitish: process.env.GITHUB_SHA, name: `Flow creator studio ${version}`, body: notes, draft: true, prerelease: false });
async function upload(name, bytes, contentType = 'application/octet-stream') {
  const previous = release.assets?.find(asset => asset.name === name);
  if (previous) await api(`/releases/assets/${previous.id}`, 'DELETE');
  const url = release.upload_url.replace(/\{.*$/, '') + `?name=${encodeURIComponent(name)}`;
  const response = await fetch(url, { method: 'POST', headers: { ...headers, 'Content-Type': contentType }, body: bytes });
  if (!response.ok) throw new Error(`Asset upload failed for ${name}: HTTP ${response.status}`);
  return response.json();
}
const installer = await upload('Flow-Creator-Studio-Setup.exe', await readFile('downloads/Flow-Creator-Studio-Setup.exe'));
for (const name of ['Flow-Creator-Studio.exe', 'Flow-Creator-Studio-Setup.exe.sig', 'SHA256SUMS.txt', 'START-HERE.md']) await upload(name, await readFile(`downloads/${name}`));
const manifest = {
  version, notes, pub_date: new Date().toISOString(),
  platforms: { 'windows-x86_64': { signature: (await readFile('downloads/Flow-Creator-Studio-Setup.exe.sig', 'utf8')).trim(), url: installer.url } },
};
await writeFile('downloads/latest.json', JSON.stringify(manifest, null, 2) + '\n');
await upload('latest.json', Buffer.from(JSON.stringify(manifest)), 'application/json');
release = await api(`/releases/${release.id}`, 'PATCH', { draft: false, make_latest: 'true' });
// Verify authenticated access to exactly the manifest URL the application will use.
const published = await api('/releases/latest');
const manifestAsset = published.assets.find(asset => asset.name === 'latest.json');
if (!manifestAsset || published.tag_name !== tag) throw new Error('Published update manifest is missing');
const response = await fetch(manifestAsset.url, { headers: { ...headers, Accept: 'application/octet-stream' } });
if (!response.ok || (await response.json()).version !== version) throw new Error('Authenticated update manifest check failed');
console.log(`Published and verified private update ${tag}: ${release.html_url}`);
