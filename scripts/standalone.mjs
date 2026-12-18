import { readFile, writeFile } from 'node:fs/promises';

// A self-contained browser preview. Native Tauri imports are never invoked here.
const indexUrl = new URL('../dist/index.html', import.meta.url);
let html = await readFile(indexUrl, 'utf8');
const script = html.match(/<script[^>]+src="([^"]+)"[^>]*><\/script>/);
const style = html.match(/<link[^>]+href="([^"]+\.css)"[^>]*>/);
if (!script || !style) throw new Error('Run the Vite production build first.');
const js = await readFile(new URL(`../dist/${script[1].replace(/^\//, '')}`, import.meta.url), 'utf8');
const css = await readFile(new URL(`../dist/${style[1].replace(/^\//, '')}`, import.meta.url), 'utf8');
html = html.replace(script[0], () => `<script type="module">${js.replace(/<\/script/gi, '<\\/script')}</script>`);
html = html.replace(style[0], () => `<style>${css}</style>`);
await writeFile(new URL('../preview.html', import.meta.url), html);
console.log('Created preview.html — open directly in a browser.');
