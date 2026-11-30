// Screenshots of the "Idioma e tema" popover: landing on iPhone 13 with the popover open (PT),
// the landing in English + dark, and the diner menu header on a 375 px phone with the popover open.
//   OUT=docs/screens BASE=http://127.0.0.1:8793 QA_USER=... QA_PASS=... node tools/e2e/settings-shots.mjs
import { chromium, devices } from 'playwright-core';
import os from 'node:os';
const exe = process.env.CHROME ||
  `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const out = process.env.OUT || 'docs/screens';
const slug = process.env.SLUG || 'casa-oliva';
const b = await chromium.launch({ executablePath: exe, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
const ctx = await b.newContext({ ...devices['iPhone 13'], locale: 'pt-BR', reducedMotion: 'reduce', baseURL: process.env.BASE });
const p = await ctx.newPage();
await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
await p.goto('/'); await p.waitForTimeout(1200);
await p.locator('.set-btn').click(); await p.waitForTimeout(200);
await p.screenshot({ path: `${out}/settings-landing-iphone-pt.png` });
await Promise.all([p.waitForEvent('load'), p.locator('[data-set-lang="en"]').click()]);
await p.waitForTimeout(400);
await p.locator('.set-btn').click();
await p.locator('[data-set-theme="dark"]').click();
await p.keyboard.press('Escape');
await p.waitForTimeout(1200);
await p.screenshot({ path: `${out}/settings-landing-iphone-en-dark.png` });
await p.setViewportSize({ width: 375, height: 667 });
await p.goto(`/m/${slug}?mesa=7&ver3d=1`); await p.waitForTimeout(800);
await p.locator('.set-btn').click(); await p.waitForTimeout(200);
await p.screenshot({ path: `${out}/settings-menu-375-en-dark.png` });
await ctx.close();
await b.close();
