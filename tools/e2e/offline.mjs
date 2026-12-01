// Dropped-connection checks for the staff screens: offline bar, online resume, hung requests.
//   BASE=http://127.0.0.1:8787 node tools/e2e/offline.mjs
import { chromium } from 'playwright-core';
import fs from 'node:fs';
const BASE = process.env.BASE;
const env = Object.fromEntries(fs.readFileSync(new URL('../../.qa.env', import.meta.url), 'utf8').trim().split('\n').map(l => l.split(/=(.*)/s).slice(0, 2)));
const out = []; const rec = (n, ok, d = '') => { out.push(ok); console.log((ok ? 'PASS ' : 'FAIL ') + n + (d ? '  ' + d : '')); };
const sleep = ms => new Promise(r => setTimeout(r, ms));

const browser = await chromium.launch({ headless: true });
async function signedIn(user, pass) {
  const ctx = await browser.newContext({ baseURL: BASE, locale: 'pt-BR' });
  const page = await ctx.newPage();
  await page.goto('/login'); await page.fill('#username', user); await page.fill('#password', pass);
  await Promise.all([page.waitForURL(u => !u.pathname.startsWith('/login')), page.click('button[type=submit]')]);
  return { ctx, page };
}
const api = (page, method, path, body) => page.evaluate(async ([m, p, b]) => {
  const r = await fetch(p, { method: m, headers: b ? { 'content-type': 'application/json' } : {}, body: b ? JSON.stringify(b) : undefined });
  return r.status;
}, [method, path, body]);

// ---- Phase 4: offline bar, online resume, hung request does not stall polling ----
{
  const { ctx, page } = await signedIn(env.QA_USER, env.QA_PASS);
  await page.goto('/staff/casa-oliva/cozinha'); await sleep(1500);
  rec('kitchen screen: no connection bar while online', await page.locator('#netbar').count() === 0);
  await ctx.setOffline(true);
  await page.waitForSelector('#netbar', { timeout: 25000 }).catch(() => {});
  const txt = await page.locator('#netbar').textContent().catch(() => null);
  rec('offline: red "Sem conexão" bar appears after failed polls', !!txt && txt.includes('Sem conexão'), txt || 'no bar');
  const t0 = Date.now(); await ctx.setOffline(false);
  await page.waitForSelector('#netbar', { state: 'detached', timeout: 8000 }).catch(() => {});
  const gone = await page.locator('#netbar').count() === 0;
  rec('back online: bar clears quickly (online event)', gone, `${Date.now() - t0} ms`);

  // Hung request: the feed never answers. Before the fix polling stopped forever.
  await page.route('**/api/staff/**', () => {}); // never fulfilled
  await page.waitForSelector('#netbar', { timeout: 60000 }).catch(() => {});
  rec('hung requests time out and raise the bar (no permanent stall)', await page.locator('#netbar').count() === 1);
  await page.unroute('**/api/staff/**');
  await page.waitForSelector('#netbar', { state: 'detached', timeout: 40000 }).catch(() => {});
  rec('after the hang ends polling recovers and the bar clears', await page.locator('#netbar').count() === 0);
  await ctx.close();
}
await browser.close();
console.log(`\n${out.filter(Boolean).length}/${out.length} passed`);
process.exit(out.every(Boolean) ? 0 : 1);
