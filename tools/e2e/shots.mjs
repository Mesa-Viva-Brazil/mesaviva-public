// Screenshots of the menu (cards + 3D sheet) at phone and desktop size. OUT=<dir> BASE=... QA_USER=... QA_PASS=...
import { chromium, devices } from 'playwright-core';
import os from 'node:os';
const exe = `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const out = process.env.OUT;
const b = await chromium.launch({ executablePath: exe, args: ['--use-angle=swiftshader','--enable-unsafe-swiftshader'] });
for (const [n, o] of [['phone', devices['iPhone 13']], ['desktop', { viewport: { width: 1280, height: 860 } }]]) {
  const p = await (await b.newContext({ ...o, baseURL: process.env.BASE, deviceScaleFactor: 1 })).newPage();
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
  await p.goto('/m/casa-oliva?mesa=7&ver3d=1');
  for (let y = 0; y < 6000; y += 600) { await p.evaluate(y => scrollTo(0, y), y); await p.waitForTimeout(100); }
  await p.evaluate(() => document.getElementById('Principais').scrollIntoView()); await p.evaluate(() => scrollBy(0, -130)); await p.waitForTimeout(300);
  await p.screenshot({ path: `${out}/${n}-cards.png` });
  await p.evaluate(() => document.getElementById('Sobremesas').scrollIntoView()); await p.evaluate(() => scrollBy(0, -130)); await p.waitForTimeout(300);
  await p.screenshot({ path: `${out}/${n}-cards2.png` });
}
await b.close();
