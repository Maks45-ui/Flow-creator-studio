import { readFile, writeFile } from 'node:fs/promises';

// A self-contained browser preview. Native Tauri imports are never invoked here.
const indexUrl = new URL('../dist/index.html', import.meta.url);
let html = await readFile(indexUrl, 'utf8');
const script = html.match(/<script[^>]+src="([^"]+)"[^>]*><\/script>/);
const style = html.match(/<link[^>]+href="([^"]+\.css)"[^>]*>/);
if (!script || !style) throw new Error('Run the Vite production build first.');
let js = await readFile(new URL(`../dist/${script[1].replace(/^\//, '')}`, import.meta.url), 'utf8');
let css = await readFile(new URL(`../dist/${style[1].replace(/^\//, '')}`, import.meta.url), 'utf8');
const assets = [
  ['assets/flow-logo.png', 'image/png'],
  ['assets/boykisser-wallpaper.jpg', 'image/jpeg'],
  ['assets/boykisser-click.mp3', 'audio/mpeg'],
  ['fonts/InterVariable.woff2', 'font/woff2'],
  ['fonts/InterVariable-Italic.woff2', 'font/woff2'],
];
for (const [path, mime] of assets) {
  const data = await readFile(new URL(`../dist/${path}`, import.meta.url));
  const embedded = `data:${mime};base64,${data.toString('base64')}`;
  js = js.replaceAll(`/${path}`, embedded);
  css = css.replaceAll(`/${path}`, embedded);
  html = html.replaceAll(`/${path}`, embedded);
}
html = html.replace(script[0], () => `<script type="module">${js.replace(/<\/script/gi, '<\\/script')}</script>`);
html = html.replace(style[0], () => `<style>${css}</style>`);
await writeFile(new URL('../preview.html', import.meta.url), html);
console.log('Created preview.html — open directly in a browser.');
