// Dark-theme screenshots: staff tablet and owner dashboard at iPad size (820x1180), plus the
// diner menu on a phone. OUT=docs/screens BASE=... QA_USER=... QA_PASS=... node tools/e2e/shots-dark.mjs
import { chromium, devices } from 'playwright-core';
import os from 'node:os';
const exe = process.env.CHROME || `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const out = process.env.OUT || 'docs/screens', SLUG = process.env.SLUG || 'casa-oliva';
const theme = process.env.THEME || 'dark';
const b = await chromium.launch({ executablePath: exe, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
const shots = [
  ['ipad', { viewport: { width: 820, height: 1180 }, deviceScaleFactor: 1, hasTouch: true }, [[`/staff/${SLUG}`, 'staff'], [`/admin/${SLUG}`, 'admin']], true],
  ['phone', { ...devices['iPhone 13'], deviceScaleFactor: 1 }, [[`/m/${SLUG}?mesa=7&ver3d=1`, 'menu-phone']], false],
];
for (const [, o, pages, full] of shots) {
  const ctx = await b.newContext({ ...o, baseURL: process.env.BASE, colorScheme: 'light' });
  await ctx.addInitScript(t => { try { localStorage.setItem('mv:theme', t); } catch { /* */ } }, theme);
  const p = await ctx.newPage();
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
  for (const [url, name] of pages) {
    await p.goto(url); await p.waitForTimeout(1500);
    await p.screenshot({ path: `${out}/${theme}-${name}.png`, fullPage: full });
    console.log(`${out}/${theme}-${name}.png`);
  }
  await ctx.close();
}
await b.close();
