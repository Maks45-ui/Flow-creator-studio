import { readFile, appendFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

export function normalizedRuntimeFile(path, text) {
  text = text.replaceAll('\r\n', '\n');
  if (path === 'src-tauri/Cargo.toml') return text.replace(/(\[package\][\s\S]*?\nversion\s*=\s*")[^"]+("|$)/, '$1<APP_VERSION>$2');
  if (path === 'src-tauri/Cargo.lock') return text.replace(/(\[\[package\]\]\nname = "lora-studio"\nversion = ")[^"]+("|$)/, '$1<APP_VERSION>$2');
  if (path === 'src-tauri/tauri.conf.json') { const config = JSON.parse(text); delete config.version; return JSON.stringify(config); }
  return text;
}
export async function needsIntegrationChecks(files, readBefore, readAfter) {
  // These tests exercise the native engine/download implementation. UI changes
  // still run frontend tests, all Rust unit tests and the signed-installer check.
  if (files.some(path => path.startsWith('src-tauri/src/') || path === 'src-tauri/build.rs')) return true;
  for (const path of ['src-tauri/Cargo.toml', 'src-tauri/Cargo.lock', 'src-tauri/tauri.conf.json']) {
    if (files.includes(path) && normalizedRuntimeFile(path, await readBefore(path)) !== normalizedRuntimeFile(path, await readAfter(path))) return true;
  }
  return false;
}

async function run() {
  let full = true;
  try {
    if (process.env.GITHUB_EVENT_NAME !== 'workflow_dispatch') {
      const repository = process.env.GITHUB_REPOSITORY;
      if (repository !== 'Maks45-ui/Flow-creator-studio') throw new Error('Unexpected repository');
      const headers = { Authorization: `Bearer ${process.env.GITHUB_TOKEN}`, Accept: 'application/vnd.github+json', 'X-GitHub-Api-Version': '2022-11-28' };
      const api = async path => {
        const response = await fetch(`https://api.github.com/repos/${repository}/${path}`, { headers });
        if (!response.ok) throw new Error(`GitHub HTTP ${response.status}`);
        return response.json();
      };
      const release = await api('releases/latest');
      if (!/^v\d+\.\d+\.\d+$/.test(release.tag_name)) throw new Error('Unexpected baseline tag');
      const compared = await api(`compare/${release.tag_name}...${process.env.GITHUB_SHA}`);
      if (!['ahead', 'identical'].includes(compared.status) || compared.merge_base_commit?.sha !== compared.base_commit?.sha) throw new Error('Release is not an ancestor of this build');
      // The compare API truncates file lists; use the full tests when uncertain.
      if (!Array.isArray(compared.files) || compared.files.length >= 300) throw new Error('Incomplete change list');
      const files = compared.files.flatMap(file => [file.filename, ...(file.previous_filename ? [file.previous_filename] : [])]);
      full = await needsIntegrationChecks(files, async path => {
        const response = await fetch(`https://raw.githubusercontent.com/${repository}/${release.tag_name}/${path}`);
        if (!response.ok) throw new Error(`Baseline HTTP ${response.status}`);
        return response.text();
      }, path => readFile(path, 'utf8'));
      console.log(full ? `Native runtime changed since ${release.tag_name}: run full download/installation tests.` : `Native runtime unchanged since published ${release.tag_name}: skip large model/Kohya downloads for this UI-only update.`);
    }
  } catch (error) {
    full = true;
    console.log(`Could not establish an unchanged runtime (${error.message}); run full integration tests.`);
  }
  await appendFile(process.env.GITHUB_OUTPUT, `full=${full}\n`);
}
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) await run();
