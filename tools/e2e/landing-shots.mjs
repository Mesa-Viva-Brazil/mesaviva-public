// Screenshots of the landing page (/) at desktop 1280 and iPhone 13: hero clip, hero QR, coverflow, full page.
//   OUT=docs/screens BASE=http://127.0.0.1:8788 QA_USER=... QA_PASS=... node tools/e2e/landing-shots.mjs
import { chromium, devices } from 'playwright-core';
import os from 'node:os';
const exe = process.env.CHROME ||
  `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const out = process.env.OUT || 'docs/screens';
const b = await chromium.launch({ executablePath: exe, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
for (const [n, o] of [['iphone', devices['iPhone 13']], ['desktop', { viewport: { width: 1280, height: 860 } }]]) {
  const ctx = await b.newContext({ ...o, baseURL: process.env.BASE });
  const p = await ctx.newPage();
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
  await p.goto('/'); await p.waitForTimeout(2200);
  await p.screenshot({ path: `${out}/landing-${n}-hero.png` });
  await p.locator('#mq').click(); await p.waitForTimeout(600);
  await p.screenshot({ path: `${out}/landing-${n}-dissolve.png` });
  await p.waitForTimeout(1200);
  await p.screenshot({ path: `${out}/landing-${n}-qr.png` });
  await p.locator('#cf').scrollIntoViewIfNeeded(); await p.locator('#cf').focus(); await p.evaluate(() => scrollBy(0, -120));
  await p.waitForTimeout(900);
  await p.screenshot({ path: `${out}/landing-${n}-coverflow.png` });
  await p.screenshot({ path: `${out}/landing-${n}-full.png`, fullPage: true });
  await ctx.close();
}
await b.close();
