// Renders the staff-app PNG icons from static/icon.svg (headless Chromium, no image tools needed).
//   node tools/e2e/icons.mjs
// any:      icon-192.png, icon-512.png (rounded, transparent corners, like icon.svg)
// maskable: icon-maskable-192.png, icon-maskable-512.png (full bleed; the leaf sits inside the 80% safe zone)
// iOS:      apple-touch-icon.png (180, opaque square; iOS rounds the corners itself)
import { chromium } from 'playwright-core';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const svg = fs.readFileSync(path.join(root, 'static/icon.svg'), 'utf8');
const square = svg.replace(/ rx="[^"]*"/, '');
const exe = process.env.CHROME ||
  `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const out = [
  ['icon-192.png', 192, svg], ['icon-512.png', 512, svg],
  ['icon-maskable-192.png', 192, square], ['icon-maskable-512.png', 512, square],
  ['apple-touch-icon.png', 180, square],
];
const browser = await chromium.launch({ executablePath: exe, headless: true });
const page = await browser.newPage({ deviceScaleFactor: 1 });
for (const [name, px, src] of out) {
  await page.setViewportSize({ width: px, height: px });
  await page.setContent(`<style>html,body{margin:0;background:transparent}svg{display:block;width:${px}px;height:${px}px}</style>${src}`);
  await page.screenshot({ path: path.join(root, 'static', name), omitBackground: true, clip: { x: 0, y: 0, width: px, height: px } });
  console.log('wrote static/' + name);
}
await browser.close();
