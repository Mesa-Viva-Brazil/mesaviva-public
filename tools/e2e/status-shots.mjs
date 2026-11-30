// Screenshots of the live status features into docs/screens/ (local server only: it creates and
// closes test calls/orders).  BASE=http://127.0.0.1:8792 QA_USER=... QA_PASS=... node tools/e2e/status-shots.mjs
//   status-{call,order}-{pt,en}.png  diner tracker at "A caminho" (iPhone 13)
//   live-{garcom,cozinha,ao-vivo}.png  staff and owner screens (iPad, 820x1180)
import { chromium, devices } from 'playwright-core';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const BASE = process.env.BASE || 'http://127.0.0.1:8792';
const SLUG = process.env.SLUG || 'casa-oliva';
const OUT = process.env.OUT || path.join(path.dirname(fileURLToPath(import.meta.url)), '../../docs/screens');
const exe = process.env.CHROME ||
  `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;

async function login(p) {
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
}
// staff API from a signed-in page: close everything open, set a status, place an order
const closeAll = p => p.evaluate(async slug => {
  const f = await (await fetch(`/api/staff/${slug}/feed?lite=1`)).json();
  const post = (kind, id, status) => fetch(`/api/staff/${slug}/status`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ kind, id, status }) });
  for (const c of f.calls) await post('call', c.id, 'feito');
  for (const o of f.orders) await post('order', o.id, 'entregue');
}, SLUG);
const setStatus = (p, kind, id, status) => p.evaluate(({ slug, kind, id, status }) =>
  fetch(`/api/staff/${slug}/status`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ kind, id, status }) }), { slug: SLUG, kind, id, status });
const apiOrder = (p, t, lines) => p.evaluate(async ({ slug, t, lines }) => {
  const id = Math.random().toString(16).slice(2) + Date.now().toString(16);
  await fetch('/api/orders', { method: 'POST', headers: { 'content-type': 'text/plain' }, body: JSON.stringify({ id, r: slug, t, lines }) });
  return 'A-' + id;
}, { slug: SLUG, t, lines });
const apiCall = (p, t) => p.evaluate(async ({ slug, t }) => {
  const r = await (await fetch('/api/call', { method: 'POST', headers: { 'content-type': 'text/plain' }, body: JSON.stringify({ id: Math.random().toString(16).slice(2) + 'c', r: slug, t }) })).json();
  return r.id;
}, { slug: SLUG, t });

const b = await chromium.launch({ executablePath: exe, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
const phone = await b.newContext({ ...devices['iPhone 13'], locale: 'pt-BR', baseURL: BASE });
const api = await phone.newPage();
await login(api);
await api.goto(`/m/${SLUG}?mesa=60`);
const dishIds = await api.$$eval('.dish:not(.soldout)', ls => ls.map(l => +l.dataset.id));
await closeAll(api);

async function diner(lang, kind, table) {
  const p = await phone.newPage();
  await p.goto(`/m/${SLUG}?mesa=${table}${lang === 'en' ? '&lang=en' : ''}`);
  if (kind === 'call') {
    const r = p.waitForResponse(r => r.url().endsWith('/api/call'));
    await p.click('#call');
    const { id } = await (await r).json();
    await setStatus(api, 'call', id, 'visto'); await setStatus(api, 'call', id, 'a_caminho');
  } else {
    await p.locator(`.dish[data-id="${dishIds[1]}"] .photo`).click();
    await p.locator('#sheet-actions .btn:not([data-3d])').last().click();
    await p.waitForTimeout(300);
    await p.locator(`.dish[data-id="${dishIds[3]}"] .photo`).click();
    await p.locator('#sheet-actions .btn:not([data-3d])').last().click();
    await p.waitForTimeout(300);
    await p.locator('#cart-btn').click();
    const r = p.waitForResponse(r => r.url().endsWith('/api/orders'));
    await p.locator('#send').click(); await r;
    const id = await p.evaluate(k => 'A-' + JSON.parse(sessionStorage.getItem(k)).order.id, `mv_track_${SLUG}_${table}`);
    for (const s of ['confirmado', 'preparando', 'pronto', 'a_caminho']) await setStatus(api, 'order', id, s);
  }
  await p.waitForSelector(`.trk[data-kind="${kind}"][data-s="a_caminho"]`, { timeout: 8000 });
  await p.evaluate(() => scrollTo(0, 900)); await p.waitForTimeout(2600); // toast gone
  await p.screenshot({ path: `${OUT}/status-${kind}-${lang}.png` });
  console.log(`status-${kind}-${lang}.png`);
}
await diner('pt', 'call', 7);
await diner('pt', 'order', 12);
await diner('en', 'call', 3);
await diner('en', 'order', 9);

// a lunch rush for the staff screens
const k1 = await apiOrder(api, 4, [{ d: dishIds[0], q: 2 }, { d: dishIds[2], q: 1 }]);
const k2 = await apiOrder(api, 8, [{ d: dishIds[4], q: 1 }, { d: dishIds[5] || dishIds[1], q: 3 }]);
await setStatus(api, 'order', k2, 'preparando');
await apiOrder(api, 15, [{ d: dishIds[1], q: 1 }]);
const r1 = await apiOrder(api, 5, [{ d: dishIds[3], q: 2 }]);
await setStatus(api, 'order', r1, 'preparando'); await setStatus(api, 'order', r1, 'pronto');
await apiCall(api, 11);
const c2 = await apiCall(api, 2); await setStatus(api, 'call', c2, 'visto');

const tab = await b.newContext({ viewport: { width: 820, height: 1180 }, locale: 'pt-BR', baseURL: BASE, deviceScaleFactor: 1, hasTouch: true });
const t = await tab.newPage();
await login(t);
for (const [file, url] of [['live-garcom', `/staff/${SLUG}/garcom`], ['live-cozinha', `/staff/${SLUG}/cozinha`], ['live-ao-vivo', `/admin/${SLUG}/ao-vivo`]]) {
  await t.goto(url); await t.waitForTimeout(1500);
  await t.screenshot({ path: `${OUT}/${file}.png`, fullPage: file === 'live-ao-vivo' });
  console.log(`${file}.png`);
}
await closeAll(api);
await b.close();
