// Screenshots of the owner's Custos pages into docs/screens/ (reads only; the demo restaurant's
// seeded estimates, migrations/0011_costs.sql).
//   BASE=http://127.0.0.1:8796 QA_USER=... QA_PASS=... node tools/e2e/custos-shots.mjs
//   custos-pratos-<dev>.png        fichas and CMV per dish
//   custos-ficha-<dev>.png         the ficha técnica editor (Picanha na chapa)
//   custos-ingredientes-<dev>.png  prices, history sparklines, price-list paste
//   custos-estoque-<dev>.png       theoretical vs actual between two counts
// <dev>: ipad (820x1180) and phone (390x844). THEME=dark for the dark theme (adds -dark).
import { chromium } from 'playwright-core';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const BASE = process.env.BASE || 'http://127.0.0.1:8796';
const SLUG = process.env.SLUG || 'casa-oliva';
const THEME = process.env.THEME || 'light';
const OUT = process.env.OUT || path.join(path.dirname(fileURLToPath(import.meta.url)), '../../docs/screens');
const exe = process.env.CHROME ||
  `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const only = process.env.ONLY ? process.env.ONLY.split(',') : null;

const b = await chromium.launch({ executablePath: exe });
for (const [name, vp] of [['ipad', { width: 820, height: 1180 }], ['phone', { width: 390, height: 844 }]]) {
  const ctx = await b.newContext({ viewport: vp, deviceScaleFactor: 2, locale: 'pt-BR', baseURL: BASE, colorScheme: THEME, isMobile: name === 'phone', hasTouch: name === 'phone' });
  await ctx.addInitScript(t => { try { localStorage.setItem('mv:theme', t); } catch { /* */ } }, THEME);
  const p = await ctx.newPage();
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
  const sfx = THEME === 'dark' ? `-${name}-dark` : `-${name}`;
  for (const [key, url] of [['pratos', '?aba=pratos'], ['ficha', '/prato/5'], ['ingredientes', '?aba=ingredientes'], ['estoque', '?aba=estoque']]) {
    if (only && !only.includes(key)) continue;
    await p.goto(`/admin/${SLUG}/custos${url}`);
    await p.waitForTimeout(400);
    const file = `custos-${key}${sfx}.png`;
    await p.screenshot({ path: path.join(OUT, file), fullPage: true });
    console.log('saved', file);
  }
  await ctx.close();
}
await b.close();
