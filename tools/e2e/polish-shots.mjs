// UI polish screenshots: diner menu on a 390 px phone (light + dark, dish sheet open), staff tablet
// (iPad, 820x1180) and owner dashboard (1280). Written to docs/screens/polish-<TAG>-*.png.
//   TAG=after BASE=... QA_USER=... QA_PASS=... node tools/e2e/polish-shots.mjs
import { chromium } from 'playwright-core';
import os from 'node:os';
import fs from 'node:fs';
const macChrome = `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const exe = process.env.CHROME || (fs.existsSync(macChrome) ? macChrome : undefined);
const out = process.env.OUT || 'docs/screens', SLUG = process.env.SLUG || 'casa-oliva', tag = process.env.TAG || 'after';
const b = await chromium.launch({ executablePath: exe, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
const phone = { viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true };
const shots = [
  ['light', phone, `/m/${SLUG}?mesa=7&ver3d=1`, 'menu-390-light', true],
  ['dark', phone, `/m/${SLUG}?mesa=7&ver3d=1`, 'menu-390-dark', true],
  ['light', { viewport: { width: 820, height: 1180 }, deviceScaleFactor: 1, hasTouch: true }, `/staff/${SLUG}`, 'staff-ipad', false],
  ['light', { viewport: { width: 1280, height: 900 }, deviceScaleFactor: 1 }, `/admin/${SLUG}`, 'admin-1280', false],
];
for (const [theme, o, url, name, sheet] of shots) {
  const ctx = await b.newContext({ ...o, locale: 'pt-BR', baseURL: process.env.BASE, colorScheme: 'light' });
  await ctx.addInitScript(t => { try { localStorage.setItem('mv:theme', t); } catch { /* */ } }, theme);
  const p = await ctx.newPage();
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
  await p.goto(url); await p.waitForTimeout(1500);
  await p.screenshot({ path: `${out}/polish-${tag}-${name}.png` });
  console.log(`${out}/polish-${tag}-${name}.png`);
  if (sheet) {
    await p.locator('.dish [data-open]').first().click(); await p.waitForTimeout(600);
    await p.screenshot({ path: `${out}/polish-${tag}-${name}-sheet.png` });
    console.log(`${out}/polish-${tag}-${name}-sheet.png`);
  }
  await ctx.close();
}
await b.close();
