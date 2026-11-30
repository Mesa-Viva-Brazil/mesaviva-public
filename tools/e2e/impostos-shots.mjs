// Screenshots of the owner's "Impostos e taxas" page (demo restaurant, its seeded demo settings)
// into docs/screens/. Read-only: changes nothing.
//   BASE=http://127.0.0.1:8797 QA_USER=... QA_PASS=... node tools/e2e/impostos-shots.mjs
//   impostos-ipad.png / impostos-phone.png   the whole page (iPad 820x1180, phone 390), light
//   impostos-phone-dark.png                  the top of the page on a phone, dark theme
import { chromium } from 'playwright-core';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const BASE = process.env.BASE || 'http://127.0.0.1:8797';
const SLUG = process.env.SLUG || 'casa-oliva';
const OUT = process.env.OUT || path.join(path.dirname(fileURLToPath(import.meta.url)), '../../docs/screens');
const exe = process.env.CHROME ||
  `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;

const b = await chromium.launch({ executablePath: exe });
for (const [name, vp, scheme, full] of [
  ['ipad', { width: 820, height: 1180 }, 'light', true],
  ['phone', { width: 390, height: 844 }, 'light', true],
  ['phone-dark', { width: 390, height: 844 }, 'dark', false],
]) {
  const phone = name.startsWith('phone');
  const ctx = await b.newContext({ viewport: vp, deviceScaleFactor: 2, locale: 'pt-BR', baseURL: BASE, isMobile: phone, hasTouch: phone, colorScheme: scheme });
  const p = await ctx.newPage();
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
  await p.goto(`/admin/${SLUG}/impostos`);
  await p.waitForTimeout(400);
  await p.screenshot({ path: path.join(OUT, `impostos-${name}.png`), fullPage: full });
  console.log('saved', `impostos-${name}.png`);
  await ctx.close();
}
await b.close();
