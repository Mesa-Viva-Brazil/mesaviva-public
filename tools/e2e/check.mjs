// Mesa Viva browser check: back navigation, 3D rendering, click targets, on desktop and phones.
//   BASE=http://127.0.0.1:8096 node tools/e2e/check.mjs   (logins from .qa.env, see tests/qa-users.sh)
// Exits 1 if any check fails. Prints one line per check.
import { chromium, devices } from 'playwright-core';
import os from 'node:os';
import fs from 'node:fs';
import jsQR from 'jsqr';
import { createRequire } from 'node:module';
const AXE = createRequire(import.meta.url).resolve('axe-core/axe.min.js');
import { ledgerChecks } from './ledger.mjs';
import { impostosChecks } from './impostos.mjs';
import { custosChecks } from './custos.mjs';

// Test logins: env first, else .qa.env at the repo root (written by tests/qa-users.sh).
const QA_ENV = new URL('../../.qa.env', import.meta.url);
if (fs.existsSync(QA_ENV)) for (const line of fs.readFileSync(QA_ENV, 'utf8').split('\n')) {
  const m = line.match(/^(QA_[A-Z_]+)=(.*)$/); if (m && !process.env[m[1]]) process.env[m[1]] = m[2];
}
const BASE = process.env.BASE || 'http://127.0.0.1:8096';
const USER = process.env.QA_USER, PASS = process.env.QA_PASS;
const SLUG = process.env.SLUG || 'casa-oliva';
// Chrome for Testing on a Mac if present, else Playwright's own Chromium (CI: npx playwright install chromium)
const macChrome = `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;
const exe = process.env.CHROME || (fs.existsSync(macChrome) ? macChrome : undefined);
const only = process.env.ONLY ? process.env.ONLY.split(',') : null;

const results = [];
// Table 7's signed token (`k`, HMAC with MV_TABLE_KEY), read from the landing page's demo link:
// ordering and calling the waiter need it.
let K7 = '';
// Signed token (`k`) for any table, read from the printed QR sheet (needs an owner/superadmin
// login in `page`'s context). Ordering and calling the waiter only work on signed links.
const KT = {};
async function tableK(page, t) {
  if (KT[t] === undefined) {
    const html = await page.evaluate(async (u) => (await fetch(u)).text(), `/admin/${SLUG}/qr?de=${t}&ate=${t}`);
    const m = html.match(new RegExp(`mesa=${t}&(?:amp;)?k=([\\w-]{16})`));
    KT[t] = m ? m[1] : '';
  }
  return KT[t];
}

function rec(dev, name, ok, info = '') {
  results.push({ dev, name, ok });
  console.log(`${ok ? 'PASS' : 'FAIL'}  [${dev}] ${name}${info ? '  ' + info : ''}`);
}

async function login(page) {
  await page.goto(BASE + '/login');
  await page.fill('#username', USER);
  await page.fill('#password', PASS);
  await Promise.all([page.waitForURL(u => !u.pathname.startsWith('/login')), page.click('button[type=submit]')]);
}

async function sheetOpen(page) { return page.evaluate(() => !document.getElementById('sheet').hidden); }

async function run(devName, ctxOpts) {
  const browser = await chromium.launch({ executablePath: exe, headless: true,
    args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] });
  // Brazilian phone: the menu picks its language from Accept-Language, and these checks read Portuguese.
  const ctx = await browser.newContext({ locale: 'pt-BR', ...ctxOpts, baseURL: BASE });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', e => errors.push('pageerror: ' + e.message));
  page.on('console', m => { if (m.type() === 'error') errors.push('console: ' + m.text()); });
  page.on('requestfailed', r => { if (!r.url().includes('/api/events') && r.failure()?.errorText !== 'net::ERR_ABORTED') errors.push('reqfail: ' + r.url() + ' ' + (r.failure()?.errorText || '')); });
  page.on('response', r => { if (r.status() >= 400 && !r.url().includes('favicon')) errors.push(`http ${r.status()}: ${r.url()}`); });
  const T = name => !only || only.some(o => name.includes(o));

  await login(page);
  if (!K7) {
    await page.goto('/');
    K7 = new URL(await page.getAttribute(`a.btn[href^="/m/${SLUG}?"]`, 'href'), BASE).searchParams.get('k') || '';
    rec(devName, 'table token on the demo link', K7.length === 16, K7);
  }

  // 1. Every inner page offers a way back to where you came from.
  for (const p of [`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`, `/staff/${SLUG}`, `/admin/${SLUG}`, `/admin/${SLUG}/whatsapp`, `/admin/${SLUG}/vendas`, `/admin/${SLUG}/impostos`]) {
    if (!T('backlink')) break;
    await page.goto(p);
    const n = await page.locator('a[data-back], a[href="/"]').filter({ visible: true }).count();
    rec(devName, `backlink on ${p}`, n > 0, n ? '' : 'no visible link back');
  }

  // 2. Browser back closes the dish sheet and keeps you on the menu.
  if (T('history')) {
    await page.goto('/');
    await page.click(`a[href^="/m/${SLUG}?"]`);
    await page.waitForURL(/\/m\//);
    await page.locator('[data-open]').first().click();
    const opened = await sheetOpen(page);
    await page.goBack();
    await page.waitForTimeout(400);
    const url = new URL(page.url());
    rec(devName, 'history: back closes dish sheet', opened && url.pathname.startsWith('/m/') && !(await sheetOpen(page)),
      `opened=${opened} url=${url.pathname} sheetOpen=${await sheetOpen(page).catch(() => '?')}`);
    await page.goBack();
    await page.waitForTimeout(400);
    rec(devName, 'history: second back returns to index', new URL(page.url()).pathname === '/', new URL(page.url()).pathname);
    // Back after login must not land on the login form.
    await page.goto(`/admin/${SLUG}`);
    await page.goBack();
    rec(devName, 'history: back never shows login form when signed in', !new URL(page.url()).pathname.startsWith('/login'), page.url());
  }

  // 3. Category chips: heading visible below the sticky bars after tapping.
  if (T('chips')) {
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    const chips = page.locator('.chips a');
    const n = await chips.count();
    for (let i = 0; i < n; i++) {
      const c = chips.nth(i), label = (await c.textContent()).trim();
      await c.click();
      // Smooth scroll: wait until the heading is in place (up to 4 s; a busy CI runner needs more than 700 ms)
      await page.waitForFunction((label) => {
        const h = [...document.querySelectorAll('.cat h2')].find(h => h.textContent.trim() === label);
        const top = Math.max(...[...document.querySelectorAll('.top,.chips')].map(e => e.getBoundingClientRect().bottom));
        const t = h.getBoundingClientRect().top;
        return t >= top - 1 && t < innerHeight;
      }, label, { timeout: 4000 }).catch(() => {});
      const ok = await page.evaluate((label) => {
        const h = [...document.querySelectorAll('.cat h2')].find(h => h.textContent.trim() === label);
        const r = h.getBoundingClientRect();
        const covers = [...document.querySelectorAll('.top,.chips')].map(e => e.getBoundingClientRect().bottom);
        const top = Math.max(...covers);
        return { ok: r.top >= top - 1 && r.top < innerHeight, top: Math.round(r.top), bars: Math.round(top) };
      }, label);
      rec(devName, `chip "${label}" shows its heading`, ok.ok, `heading.top=${ok.top} bars.bottom=${ok.bars}`);
    }
  }

  // 4. Every dish with a model renders in 3D (model-viewer `loaded`), and the sheet can be closed.
  if (T('3d')) {
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    const ids = await page.$$eval('.dish:has(.chip3d)', ls => ls.map(l => l.dataset.id));
    for (const id of ids) {
      errors.length = 0;
      const name = await page.locator(`.dish[data-id="${id}"] h3`).textContent();
      await page.locator(`.dish[data-id="${id}"] .photo`).click();
      const btn = page.locator('#sheet-actions .btn', { hasText: '3D' });
      let ok = false, why = '';
      try {
        await btn.click({ timeout: 4000 });
        await page.waitForFunction(() => { const m = document.querySelector('#viewer model-viewer'); return m && m.loaded; }, null, { timeout: 25000 });
        // the page's own load handler must run and clear the "loading" text
        await page.waitForFunction(() => !document.querySelector('#viewer .loading'), null, { timeout: 3000 }).catch(() => {});
        const vis = await page.evaluate(() => {
          const m = document.querySelector('#viewer model-viewer'); const r = m.getBoundingClientRect();
          const loading = document.querySelector('#viewer .loading');
          return { w: r.width, h: r.height, loadingLeft: !!loading };
        });
        ok = vis.w > 100 && vis.h > 100 && !vis.loadingLeft;
        why = JSON.stringify(vis);
      } catch (e) { why = e.message.split('\n')[0]; }
      rec(devName, `3d renders: ${name.trim()}`, ok, why + (errors.length ? ' | ' + errors.slice(0, 3).join(' | ') : ''));
      await page.locator('#sheet .close').click();
      rec(devName, `close button closes sheet: ${name.trim()}`, !(await sheetOpen(page)));
    }
  }

  // 5. Re-opening a dish after 3D, and switching dishes, starts clean.
  if (T('reopen')) {
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    const ids = await page.$$eval('.dish:has(.chip3d)', ls => ls.map(l => l.dataset.id));
    await page.locator(`.dish[data-id="${ids[0]}"] .photo`).click();
    await page.locator('#sheet-actions .btn', { hasText: '3D' }).click();
    await page.waitForFunction(() => { const m = document.querySelector('#viewer model-viewer'); return m && m.loaded; }, null, { timeout: 25000 }).catch(() => {});
    await page.locator('#sheet .close').click();
    await page.locator(`.dish[data-id="${ids[1]}"] .photo`).click();
    const st = await page.evaluate(() => ({ mv: !!document.querySelector('#viewer model-viewer'), img: !!document.querySelector('#viewer img'),
      btn: [...document.querySelectorAll('#sheet-actions .btn')].map(b => b.textContent.trim() + (b.disabled ? '(disabled)' : '')) }));
    rec(devName, 'second dish opens with poster + enabled 3D button', !st.mv && st.img && st.btn.some(b => b.includes('3D') && !b.includes('disabled')), JSON.stringify(st));
    // tapping the dark backdrop closes it
    const box = await page.locator('#sheet').boundingBox();
    await page.mouse.click(box.x + 5, box.y + 5);
    // closing is animated: give a slow CI runner up to 2 s
    await page.waitForFunction(() => document.getElementById('sheet').hidden, null, { timeout: 2000 }).catch(() => {});
    rec(devName, 'tap outside closes sheet', !(await sheetOpen(page)));
    // background must not scroll while the sheet is open
    await page.locator(`.dish[data-id="${ids[0]}"] .photo`).click();
    const before = await page.evaluate(() => scrollY);
    await page.mouse.wheel(0, 800); await page.waitForTimeout(300);
    const after = await page.evaluate(() => scrollY);
    rec(devName, 'page behind the sheet does not scroll', before === after, `${before} -> ${after}`);
    await page.keyboard.press('Escape');
    await page.waitForTimeout(300);
    rec(devName, 'Esc closes sheet and unlocks the page', !(await sheetOpen(page)) && (await page.evaluate(() => document.documentElement.className)) === '');
    // cart (mode A): add, open, close with x, page usable afterwards
    await page.locator(`.dish[data-id="${ids[1]}"] .photo`).click();
    await page.locator('#sheet-actions .btn', { hasText: 'Adicionar' }).click();
    await page.waitForTimeout(400);
    await page.locator('#cart-btn').click();
    const cartOpen = await page.evaluate(() => !document.getElementById('cart').hidden);
    await page.locator('#cart .close').click();
    await page.waitForTimeout(300);
    const st2 = await page.evaluate(() => ({ cart: !document.getElementById('cart').hidden, card: document.querySelector('#cart .sheet-card').hidden }));
    rec(devName, 'cart opens and x closes it completely', cartOpen && !st2.cart && !st2.card, JSON.stringify({ cartOpen, ...st2 }));
    await page.locator(`.dish[data-id="${ids[0]}"] .photo`).click({ timeout: 4000 }).then(() => rec(devName, 'dishes still tappable after closing cart', true), e => rec(devName, 'dishes still tappable after closing cart', false, e.message.split('\n')[0]));
    await page.goBack(); await page.waitForTimeout(300);
    rec(devName, 'back closes dish opened after cart', !(await sheetOpen(page)) && new URL(page.url()).pathname.startsWith('/m/'), page.url());
  }

  // 5b. Card layout: every dish card has a photo, title, price and "Conhecer o prato"; 3D chip opens 3D directly.
  if (T('cards')) {
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    const bad = await page.$$eval('.dish', ls => ls.filter(l => { const i = l.querySelector('.photo img');
      return !i || !i.complete || i.naturalWidth === 0 || !l.querySelector('.title-row .price') || !l.querySelector('.more'); }).map(l => l.dataset.id));
    // lazy images: scroll through so they load, then re-check
    if (bad.length) { for (let y = 0; y < 6000; y += 500) { await page.evaluate(y => scrollTo(0, y), y); await page.waitForTimeout(120); } }
    const bad2 = await page.$$eval('.dish', ls => ls.filter(l => { const i = l.querySelector('.photo img'); return !i || !i.complete || i.naturalWidth === 0; }).map(l => l.dataset.id));
    rec(devName, 'every card shows a loaded photo, price and link', bad2.length === 0, bad2.join(','));
    await page.evaluate(() => scrollTo(0, 0));
    await page.locator('.chip3d').first().click();
    const ok = await page.waitForFunction(() => document.querySelector('#viewer model-viewer')?.loaded && !document.querySelector('#viewer .loading'), null, { timeout: 25000 }).then(() => true, () => false);
    rec(devName, 'card "Ver em 3D e na mesa" opens the dish in 3D', ok);
    await page.goBack(); await page.waitForTimeout(300);
    rec(devName, 'back closes it again', !(await sheetOpen(page)));
    const cols = await page.evaluate(() => getComputedStyle(document.querySelector('.dishes')).gridTemplateColumns.split(' ').length);
    const want = innerWidthFor(devName);
    rec(devName, `card grid has ${want} column(s)`, cols === want, `got ${cols}`);
  }

  // 5c. Table QR codes: every printed code decodes (with the logo in the middle) to that table's menu.
  if (T('qrcode')) {
    await page.goto(`/admin/${SLUG}/qr?de=1&ate=12`);
    // render each card's SVG to pixels in the page, decode in Node with jsQR (no script injected into the page)
    const shots = await page.evaluate(async () => {
      const out = [];
      for (const card of document.querySelectorAll('.qr-card')) {
        let xml = new XMLSerializer().serializeToString(card.querySelector('.qc-code svg'));
        if (!xml.includes('xmlns=')) xml = xml.replace('<svg', '<svg xmlns="http://www.w3.org/2000/svg"');
        const img = new Image(); img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(xml);
        await img.decode();
        const c = document.createElement('canvas'); c.width = c.height = 360; const x = c.getContext('2d');
        x.drawImage(img, 0, 0, 360, 360);
        const px = x.getImageData(0, 0, 360, 360).data;
        let bin = ''; for (let i = 0; i < px.length; i += 8192) bin += String.fromCharCode.apply(null, px.subarray(i, i + 8192));
        out.push({ table: card.querySelector('.qc-table b').textContent, b64: btoa(bin) });
      }
      return out;
    });
    const res = shots.map(sh => { const q = jsQR(new Uint8ClampedArray(Buffer.from(sh.b64, 'base64')), 360, 360); return { table: sh.table, data: q && q.data }; });
    const bad = res.filter(r => !r.data || !new RegExp(`/m/${SLUG}\\?mesa=${r.table}&k=[\\w-]{16}$`).test(r.data));
    rec(devName, `all ${res.length} table QR codes scan to their table`, res.length === 12 && bad.length === 0, bad.length ? JSON.stringify(bad.slice(0, 3)) : res[0].data);
    const dl = await page.evaluate(async (u) => { const r = await fetch(u); return { ok: r.ok, type: r.headers.get('content-type') || '', body: await r.text() }; }, `/admin/${SLUG}/qr/mesa-7.svg`);
    rec(devName, 'single table QR downloads as SVG', dl.ok && dl.type.includes('svg') && dl.body.includes('xmlns'), dl.type);
  }

  // 5d. Pointer tilt (static/fx.js): desktop mouse only; never on phones; photo still opens the sheet.
  if (T('tilt')) {
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    const tf = sel => page.$eval(sel, e => getComputedStyle(e).transform);
    const card = page.locator('.dish.has-photo').first();
    await card.scrollIntoViewIfNeeded();
    const loaded = await page.evaluate(() => !!document.querySelector('script[src^="/static/fx.js"]') && !!document.querySelector('link[href^="/static/fx.css"]'));
    const b = await card.boundingBox();
    if (devName === 'desktop') {
      await page.mouse.move(b.x + b.width * 0.8, b.y + b.height * 0.75, { steps: 4 });
      await page.waitForTimeout(350);
      const on = await page.evaluate(() => { const d = document.querySelector('.dish.has-photo');
        return { t: getComputedStyle(d).transform, live: d.classList.contains('live'), overflow: document.documentElement.scrollWidth - innerWidth }; });
      rec(devName, 'tilt: mouse over a card tilts it', loaded && on.live && on.t !== 'none', JSON.stringify({ loaded, ...on }));
      rec(devName, 'tilt: no sideways scroll while tilted', on.overflow <= 1, `overflow=${on.overflow}px`);
      await page.mouse.move(b.x + b.width / 2, Math.max(2, b.y - 40), { steps: 4 });
      await page.waitForTimeout(900);
      const off = await tf('.dish.has-photo');
      rec(devName, 'tilt: leaving the card resets it', off === 'none', off);
      await card.locator('.photo').hover(); await page.waitForTimeout(200);
      await card.locator('.photo').click();
      rec(devName, 'tilt: clicking the photo of a tilted card opens the sheet', await sheetOpen(page));
      await page.keyboard.press('Escape'); await page.waitForTimeout(300);
      await page.goto(`/admin/${SLUG}`);
      const k = await page.locator('.kpi').first().boundingBox();
      await page.mouse.move(k.x + k.width * 0.2, k.y + k.height * 0.3, { steps: 3 }); await page.waitForTimeout(350);
      const kt = await tf('.kpi');
      rec(devName, 'tilt: dashboard KPI card tilts under the mouse', kt !== 'none', kt);
    } else {
      // a touch on the card (its description, which is not a button) must not tilt it
      const d = await card.locator('.desc').boundingBox();
      await page.mouse.move(d.x + d.width * 0.8, d.y + d.height / 2, { steps: 4 });
      await page.touchscreen.tap(d.x + d.width * 0.8, d.y + d.height / 2);
      await page.waitForTimeout(350);
      const t = await tf('.dish.has-photo');
      rec(devName, 'tilt: no transform on touch devices', loaded && t === 'none', JSON.stringify({ loaded, t }));
      if (await sheetOpen(page)) { await page.keyboard.press('Escape'); await page.waitForTimeout(300); }
      const why = await card.locator('.photo').tap({ timeout: 6000 }).then(() => '', e => e.message.split('\n').slice(0, 12).join(' / '));
      rec(devName, 'tilt: tapping the photo still opens the sheet', await sheetOpen(page), why);
      await page.keyboard.press('Escape'); await page.waitForTimeout(300);
    }
  }

  // 5e. Photo hero (original style): nothing hidden at any width; stamp never covers text; readable.
  if (T('hero')) {
    const vp0 = page.viewportSize();
    for (const w of [360, 375, 390, 412, 600, 700, 820, 1024, 1280, 1920]) {
      await page.setViewportSize({ width: w, height: 900 });
      await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
      await page.waitForFunction(() => { const i = document.querySelector('.hero-img'); return i && i.complete && i.naturalWidth > 0; }, null, { timeout: 8000 }).catch(() => {});
      const r = await page.evaluate(() => {
        const hero = document.querySelector('.hero-photo'); if (!hero) return { hero: false };
        const st = hero.querySelector('.hero-stamp').getBoundingClientRect(), hb = hero.getBoundingClientRect();
        const texts = [...hero.querySelectorAll('.hero-kicker, h1, .hero-sub, .hero-ar')];
        const hit = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        const overlap = texts.filter(t => [...t.getClientRects()].some(rc => hit(rc, st))).map(t => t.className || t.tagName);
        const clipped = texts.filter(t => { const b = t.getBoundingClientRect(); return b.left < hb.left - 1 || b.right > hb.right + 1 || b.top < hb.top - 1 || b.bottom > hb.bottom + 1 || t.scrollWidth > t.clientWidth + 1; }).map(t => t.className || t.tagName);
        const img = hero.querySelector('.hero-img');
        return { hero: true, overlap, clipped, img: img.complete && img.naturalWidth > 0, sideways: document.documentElement.scrollWidth - innerWidth,
          h1: getComputedStyle(hero.querySelector('h1')).color, stampVisible: st.width > 40 };
      });
      rec(devName, `hero @${w}px: photo loads, stamp clear of text, nothing clipped`, r.hero && r.img && r.overlap.length === 0 && r.clipped.length === 0 && r.sideways <= 1 && r.stampVisible && r.h1 === 'rgb(247, 243, 233)', JSON.stringify(r));
    }
    // landing page hero band: same rules, and the stamp must also stay clear of the buttons and the QR card
    for (const w of [360, 375, 390, 412, 600, 700, 820, 1024, 1280, 1920]) {
      await page.setViewportSize({ width: w, height: 900 });
      await page.goto('/');
      await page.waitForFunction(() => { const i = document.querySelector('.hero-band .hero-img'); return i && i.complete && i.naturalWidth > 0; }, null, { timeout: 8000 }).catch(() => {});
      const r = await page.evaluate(() => {
        const band = document.querySelector('.hero-band'); if (!band) return { band: false };
        const st = band.querySelector('.hero-stamp').getBoundingClientRect(), bb = band.getBoundingClientRect();
        const els = [...band.querySelectorAll('.hero-kicker, h1, .lede, .l-cta .btn, .mq, figcaption')];
        const hit = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        const overlap = els.filter(t => [...t.getClientRects()].some(rc => hit(rc, st))).map(t => t.className || t.tagName);
        const clipped = els.filter(t => { const b = t.getBoundingClientRect(); return b.left < bb.left - 1 || b.right > bb.right + 1 || b.bottom > bb.bottom + 1 || t.scrollWidth > t.clientWidth + 1; }).map(t => t.className || t.tagName);
        const img = band.querySelector('.hero-img');
        const next = band.nextElementSibling ? band.nextElementSibling.getBoundingClientRect().top - bb.bottom : 99;
        return { band: true, overlap, clipped, img: img.complete && img.naturalWidth > 0, sideways: document.documentElement.scrollWidth - innerWidth, gap: Math.round(next) };
      });
      rec(devName, `landing hero @${w}px: photo loads, stamp clear of text/buttons/QR, nothing clipped`, r.band && r.img && r.overlap.length === 0 && r.clipped.length === 0 && r.sideways <= 1 && r.gap >= 16, JSON.stringify(r));
    }
    // login page band: stamp clear of the welcome text and the sign-in card, nothing clipped
    for (const w of [360, 375, 390, 412, 600, 700, 820, 1024, 1280, 1920]) {
      await page.setViewportSize({ width: w, height: 900 });
      await page.goto('/login');
      await page.waitForFunction(() => { const i = document.querySelector('.login-band .hero-img'); return i && i.complete && i.naturalWidth > 0; }, null, { timeout: 8000 }).catch(() => {});
      const r = await page.evaluate(() => {
        const band = document.querySelector('.login-band'); if (!band) return { band: false };
        const st = band.querySelector('.hero-stamp').getBoundingClientRect(), bb = band.getBoundingClientRect();
        const els = [...band.querySelectorAll('.hero-kicker, h1, .hero-sub, .login-card, .login-card input:not([type=hidden]), .login-card button')];
        const hit = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
        const overlap = els.filter(t => [...t.getClientRects()].some(rc => hit(rc, st))).map(t => t.className || t.tagName);
        const clipped = els.filter(t => { const b = t.getBoundingClientRect(); return b.left < bb.left - 1 || b.right > bb.right + 1 || b.bottom > bb.bottom + 1; }).map(t => t.className || t.tagName);
        return { band: true, overlap, clipped, h1s: document.querySelectorAll('h1').length, sideways: document.documentElement.scrollWidth - innerWidth,
          tap: Math.min(...[...band.querySelectorAll('input:not([type=hidden]), button')].map(e => e.getBoundingClientRect().height)) };
      });
      rec(devName, `login hero @${w}px: stamp clear of text and card, nothing clipped`, r.band && r.overlap.length === 0 && r.clipped.length === 0 && r.sideways <= 1 && r.h1s === 1 && r.tap >= 44, JSON.stringify(r));
    }
    await page.setViewportSize(vp0);
    // contrast: the darkest-possible gradient stop under the text is the left/bottom; sample the rendered pixels behind the h1 and sub
    for (const [url, sel, label] of [[`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`, '.hero-photo', 'menu'], ['/', '.hero-band', 'landing'], ['/login', '.login-band', 'login']]) {
    await page.goto(url);
    await page.waitForTimeout(500);
    // screenshot the band with the words hidden, then sample the real background under each line
    await page.addStyleTag({ content: `${sel} .hero-copy, ${sel} .l-copy, ${sel} .login-copy, ${sel} .login-card{visibility:hidden}` });
    const shot = await page.locator(sel).screenshot();
    const { PNG } = await import('pngjs').catch(() => ({ PNG: null }));
    if (PNG) {
      const png = PNG.sync.read(shot);
      const boxes = await page.evaluate((sel) => { const h = document.querySelector(sel).getBoundingClientRect(); return [...document.querySelectorAll(`${sel} .hero-kicker, ${sel} h1, ${sel} .hero-sub, ${sel} .lede`)].map(e => { const b = e.getBoundingClientRect(); return [b.left - h.left, b.top - h.top, b.width, b.height]; }); }, sel);
      const L = (r, g, b) => [r, g, b].map(v => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }).reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
      const darkestText = Math.min(L(247, 243, 233), L(201, 220, 155), L(223, 232, 198)); // cream, italic green, kicker
      let worst = 99, dpr = png.width / (await page.locator(sel).boundingBox()).width;
      for (const [x, y, w, h] of boxes) for (let i = 0; i < 96; i++) {
        const px = Math.min(png.width - 1, Math.floor((x + (i % 12) / 12 * w) * dpr)), py = Math.min(png.height - 1, Math.floor((y + Math.floor(i / 12) / 8 * h) * dpr)), o = (py * png.width + px) * 4;
        const bl = L(png.data[o], png.data[o + 1], png.data[o + 2]);
        worst = Math.min(worst, (darkestText + 0.05) / (bl + 0.05));
      }
      rec(devName, `hero text contrast on the photo ≥ 4.5:1 (${label})`, worst >= 4.5, `worst ${worst.toFixed(2)}:1`);
    }
    }
  }

  // 5d. Falling line sketches: on guest pages (menu, credits), behind content, never on work screens.
  if (T('sketches')) {
    for (const p of [`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`, '/creditos']) {
      await page.goto(p); await page.waitForTimeout(400);
      const r = await page.evaluate(() => {
        const box = document.querySelector('.sketches');
        if (!box) return { box: false };
        const cs = getComputedStyle(box), main = document.querySelector('main');
        return { box: true, n: box.querySelectorAll('svg').length, pe: cs.pointerEvents, z: cs.zIndex,
          mainZ: getComputedStyle(main).zIndex, anim: getComputedStyle(box.querySelector('svg')).animationName };
      });
      rec(devName, `sketches fall behind ${p.split('?')[0]}`, r.box && r.n >= 5 && r.pe === 'none' && r.z === '0' && r.mainZ === '1' && /skfall/.test(r.anim), JSON.stringify(r));
    }
    // taps still reach the dish cards and buttons through the layer
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    await page.locator('.dish .photo').first().click();
    rec(devName, 'sketches never block taps (dish opens)', await sheetOpen(page));
    await page.keyboard.press('Escape');
    for (const p of [`/staff/${SLUG}`, `/staff/${SLUG}/cozinha`, `/admin/${SLUG}`]) {
      await page.goto(p);
      rec(devName, `no sketches on the work screen ${p}`, (await page.locator('.sketches').count()) === 0);
    }
  }

  // 6. Nothing on the menu is covered by the fixed bottom bar at the end of the page.
  if (T('bottom')) {
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    await page.evaluate(() => scrollTo(0, document.body.scrollHeight)); await page.waitForTimeout(300);
    const r = await page.evaluate(() => {
      const foot = document.querySelector('.foot').getBoundingClientRect(), bar = document.getElementById('bar').getBoundingClientRect();
      return { footBottom: Math.round(foot.bottom), barTop: Math.round(bar.top) };
    });
    rec(devName, 'bottom bar does not cover the last content', r.footBottom <= r.barTop, JSON.stringify(r));
  }

  // 7. Staff and admin pages: no JS errors, every button responds.
  if (T('pages')) {
    for (const p of [`/staff/${SLUG}`, `/admin/${SLUG}`, `/admin/${SLUG}/vendas`, `/admin/${SLUG}/impostos`]) {
      errors.length = 0;
      await page.goto(p); await page.waitForTimeout(1500);
      rec(devName, `no errors on ${p}`, errors.length === 0, errors.slice(0, 3).join(' | '));
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
      rec(devName, `no sideways scroll on ${p}`, overflow <= 1, `overflow=${overflow}px`);
    }
  }

  // 8. Staff tablet app: manifest + icons, service worker caches only /static/*, offline page.
  if (T('pwa')) {
    errors.length = 0;
    await page.goto(`/staff/${SLUG}`);
    const href = await page.getAttribute('link[rel=manifest]', 'href');
    const man = await page.evaluate(async (u) => {
      const r = await fetch(u, { credentials: 'omit' }); // browsers fetch manifests without cookies
      let j = null; try { j = JSON.parse(await r.text()); } catch { /* invalid */ }
      const icons = [];
      for (const i of (j && j.icons) || []) {
        const ir = await fetch(i.src); const b = await ir.blob();
        const img = await createImageBitmap(b).catch(() => null);
        icons.push({ src: i.src, purpose: i.purpose, ok: ir.ok && !!img && `${img.width}x${img.height}` === i.sizes });
      }
      return { status: r.status, type: r.headers.get('content-type'), j, icons };
    }, href);
    const j = man.j || {};
    rec(devName, 'pwa: manifest served, valid JSON, opens the staff page standalone',
      man.status === 200 && /manifest\+json/.test(man.type) && j.name === 'Mesa Viva · Equipe' && j.start_url === `/staff/${SLUG}` && j.display === 'standalone' && !!j.theme_color && !!j.background_color,
      JSON.stringify({ status: man.status, type: man.type, start: j.start_url }));
    rec(devName, 'pwa: manifest icons load (192, 512, maskable)',
      man.icons.length >= 4 && man.icons.every(i => i.ok) && man.icons.some(i => i.purpose === 'maskable') && man.icons.some(i => i.src.includes('512')),
      JSON.stringify(man.icons.filter(i => !i.ok)));
    const sw = await page.evaluate(async () => {
      const reg = await Promise.race([navigator.serviceWorker.ready, new Promise(r => setTimeout(() => r(null), 10000))]);
      if (!reg) return { reg: false };
      // the polling feed and a page load must not end up in the cache
      await fetch(location.pathname.replace('/staff/', '/api/staff/') + '/feed');
      await fetch('/static/admin.js'); // a static file fetched through the worker gets cached
      const urls = [];
      for (const k of await caches.keys()) for (const r of await (await caches.open(k)).keys()) urls.push(new URL(r.url).pathname);
      return { reg: true, scope: reg.scope, urls };
    });
    rec(devName, 'pwa: service worker registers on the staff page', sw.reg && new URL(sw.scope).pathname === '/', JSON.stringify({ reg: sw.reg, scope: sw.scope }));
    rec(devName, 'pwa: cache holds only /static/ files (no pages, no /api/)',
      sw.reg && sw.urls.length > 0 && sw.urls.every(u => u.startsWith('/static/')) && sw.urls.includes('/static/offline'),
      JSON.stringify((sw.urls || []).filter(u => !u.startsWith('/static/')).concat([`n=${(sw.urls || []).length}`])));
    // offline: the page request falls back to the Portuguese offline page
    await page.reload(); // now controlled by the worker
    await ctx.setOffline(true);
    let off = '';
    try { await page.goto(`/staff/${SLUG}`); off = await page.textContent('h1'); } catch (e) { off = e.message.split('\n')[0]; }
    await ctx.setOffline(false);
    rec(devName, 'pwa: offline page when the network is down', /Sem conexão/.test(off), off);
    await page.goto(`/staff/${SLUG}`); await page.waitForTimeout(600);
    rec(devName, 'pwa: no errors on staff page with the service worker', errors.filter(e => !e.includes('ERR_INTERNET_DISCONNECTED')).length === 0, errors.slice(0, 3).join(' | '));
  }

  // 9. Dark theme: "Idioma e tema" popover -> Escuro changes --bg at once and survives reload.
  if (T('theme')) {
    errors.length = 0;
    const bg = () => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--bg').trim());
    for (const p of [`/staff/${SLUG}`, `/admin/${SLUG}`, `/admin/${SLUG}/vendas`, `/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`]) {
      await page.goto(p);
      await page.evaluate(() => localStorage.removeItem('mv:theme'));
      await page.reload();
      const btn = page.locator('.set-btn');
      const vis = await btn.isVisible();
      await page.evaluate(() => window.mvTheme.set('light'));
      const light = await bg();
      await btn.click();
      await page.locator('[data-set-theme="dark"]').click();
      const dark = await bg();
      const attr = await page.getAttribute('html', 'data-theme');
      const checked = await page.getAttribute('[data-set-theme="dark"]', 'aria-checked');
      await page.reload();
      const kept = await bg(), stored = await page.evaluate(() => localStorage.getItem('mv:theme'));
      rec(devName, `theme: Escuro switches ${p} to dark and it persists`, vis && light !== dark && attr === 'dark' && checked === 'true' && kept === dark && stored === 'dark',
        JSON.stringify({ vis, light, dark, attr, checked, kept, stored }));
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
      rec(devName, `theme: no sideways scroll in dark on ${p}`, overflow <= 1, `overflow=${overflow}px`);
    }
    // QR preview stays dark-on-light in dark mode
    await page.goto(`/admin/${SLUG}`);
    const qr = await page.evaluate(() => { const s = document.querySelector('.qr-preview svg'); return s ? getComputedStyle(s).backgroundColor : 'none'; });
    rec(devName, 'theme: table QR stays dark-on-light in dark mode', qr === 'rgb(255, 253, 249)', qr);
    await page.evaluate(() => localStorage.removeItem('mv:theme')); // back to auto
    rec(devName, 'theme: no console errors while switching', errors.length === 0, errors.slice(0, 3).join(' | '));
  }

  // 8. Languages: ?lang= > mv_lang cookie > Accept-Language > Portuguese (diner menu and /creditos only).
  if (T('i18n')) {
    const lang = () => page.evaluate(() => document.documentElement.lang);
    const first = () => page.locator('.dish h3').first().textContent().then(s => s.trim());
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`);
    rec(devName, 'i18n: pt-BR phone gets Portuguese', (await lang()) === 'pt-BR' && (await first()) === 'Frango assado com legumes', `${await lang()} ${await first()}`);
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1&lang=en`);
    const en = await page.evaluate(() => ({ chips: [...document.querySelectorAll('.chips a')].map(a => a.textContent), pill: document.querySelector('.pill').textContent,
      cur: document.querySelector('.lang [aria-current]')?.textContent, more: document.querySelector('.more').textContent.trim() }));
    rec(devName, 'i18n: ?lang=en shows English dishes and <html lang="en">', (await lang()) === 'en' && (await first()) === 'Roast chicken with vegetables'
      && en.chips.join() === 'Mains,Desserts,Drinks' && en.pill === 'Table 7' && en.cur === 'EN' && en.more === 'About this dish', `${await lang()} ${await first()} ${JSON.stringify(en)}`);
    // the cookie carries the choice to pages without ?lang (Accept-Language still says pt-BR)
    await page.goto('/creditos');
    const cr = await page.locator('h1').textContent();
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}`);
    rec(devName, 'i18n: cookie keeps English on /creditos and the menu', cr === 'Photo credits' && (await lang()) === 'en' && (await first()) === 'Roast chicken with vegetables', `${cr} / ${await lang()}`);
    // the "Idioma e tema" popover changes language, keeps the table, and persists
    await page.locator('.set-btn').click();
    await Promise.all([page.waitForEvent('load'), page.locator('[data-set-lang="es"]').click()]);
    await page.waitForFunction(() => document.documentElement.lang === 'es');
    const esUrl = new URL(page.url());
    await page.goto('/creditos');
    const crEs = await page.locator('h1').textContent();
    await page.goto(`/m/${SLUG}`);
    rec(devName, 'i18n: switcher picks Spanish, keeps the table and persists', esUrl.searchParams.get('mesa') === '7' && crEs === 'Créditos de las fotos'
      && (await lang()) === 'es' && (await first()) === 'Pollo asado con verduras', `${esUrl.search} ${crEs} ${await lang()}`);
    // English cart and order flow (mode A)
    await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1&lang=en`);
    const plain = await page.$$eval('.dish:not(.soldout)', ls => ls.filter(l => !l.querySelector('.chip3d')).map(l => l.dataset.id));
    const model = await page.$eval('.dish:has(.chip3d)', l => l.dataset.id);
    await page.locator(`.dish[data-id="${model}"] .photo`).click();
    const b3 = await page.locator('#sheet-actions .btn').first().textContent();
    await page.locator('#sheet .close').click();
    await page.locator(`.dish[data-id="${plain[0]}"] .photo`).click();
    const sheet = await page.evaluate(() => ({ cat: document.getElementById('sheet-cat').textContent, title: document.getElementById('sheet-title').textContent }));
    await page.locator('#sheet-actions .btn', { hasText: 'Add to order' }).click();
    const added = await page.locator('#toast').textContent();
    await page.waitForTimeout(300);
    const cartBtn = (await page.locator('#cart-btn').textContent()).trim();
    await page.locator('#cart-btn').click();
    const lines = await page.locator('#cart-lines li > span:first-child').allTextContents();
    const line = lines.find(l => l === sheet.title) || lines.join('|');
    const less = await page.locator('#cart-lines button').first().getAttribute('aria-label');
    const sent = page.waitForResponse(r => r.url().includes('/api/orders'));
    await page.locator('#send', { hasText: 'Send to the kitchen' }).click();
    const st = (await sent).status();
    await page.waitForTimeout(300);
    const done = await page.locator('#toast').textContent();
    rec(devName, 'i18n: cart and order flow work in English', b3.includes('3D') && b3.includes('See in 3D') && sheet.cat === 'Mains' && added.endsWith('added to your order')
      && /^View order \(\d+\)$/.test(cartBtn) && line === sheet.title && less === 'One less' && st === 200 && done.startsWith('Order sent'),
      JSON.stringify({ b3, sheet, added, cartBtn, line, less, st, done }));
    // a phone that asks for Spanish (no cookie yet) gets Spanish
    const ctxEs = await browser.newContext({ ...ctxOpts, locale: 'es-AR', baseURL: BASE });
    const pes = await ctxEs.newPage();
    await login(pes);
    await pes.goto(`/m/${SLUG}?mesa=7&k=${K7}`);
    const es = await pes.evaluate(() => ({ lang: document.documentElement.lang, dish: document.querySelector('.dish h3').textContent.trim(), cat: document.querySelector('.cat h2').textContent }));
    rec(devName, 'i18n: Accept-Language es gives Spanish', es.lang === 'es' && es.dish === 'Pollo asado con verduras' && es.cat === 'Principales', JSON.stringify(es));
    await ctxEs.close();
    // 375 px phone: the settings button replaces PT/EN/ES and fits next to the name and the table pill
    const vp = page.viewportSize();
    await page.setViewportSize({ width: 375, height: 812 });
    for (const l of ['en', 'es', 'pt']) {
      await page.goto(`/m/${SLUG}?mesa=7&k=${K7}&ver3d=1&lang=${l}`);
      const m = await page.evaluate(() => {
        const r = e => e.getBoundingClientRect();
        const b = r(document.querySelector('.set-btn')), top = r(document.querySelector('.top')), name = r(document.querySelector('.top .brand span'));
        const pill = r(document.querySelector('.top .pill'));
        return { overflow: document.documentElement.scrollWidth - innerWidth, tap: Math.round(Math.min(b.width, b.height)),
          inlineLinks: getComputedStyle(document.querySelector('.lang')).display, topH: Math.round(top.height), nameW: Math.round(name.width),
          noOverlap: name.right <= pill.left && pill.right <= b.left + 1, inside: b.right <= innerWidth, code: document.querySelector('.set-code').textContent };
      });
      rec(devName, `i18n: 375px header with settings button (${l})`, m.overflow <= 1 && m.tap >= 44 && m.inlineLinks === "none" && m.topH <= 64 && m.noOverlap && m.inside
        && m.nameW >= 60 && m.code === l.toUpperCase(), JSON.stringify(m));
    }
    await page.setViewportSize(vp);
    // back to Portuguese for the checks that follow (the cookie now says pt)
    await page.goto(`/m/${SLUG}?lang=pt`);
  }

  // 8b. "Idioma e tema" on every page: visible, 44 px, popover opens/closes, no sideways scroll.
  if (T('settings')) {
    errors.length = 0;
    const pages = ['/', `/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`, '/creditos', '/login', `/staff/${SLUG}`, `/admin/${SLUG}`, `/admin/${SLUG}/qr?de=1&ate=4`, `/admin/${SLUG}/whatsapp`, `/admin/${SLUG}/impostos`];
    const vp = page.viewportSize();
    const widths = devName === 'desktop' ? [vp.width] : devName === 'iphone' ? [375, 390] : [vp.width];
    for (const w of widths) {
      await page.setViewportSize({ width: w, height: vp.height });
      for (const p of pages) {
        await page.goto(p);
        const m = await page.evaluate(() => {
          const b = document.querySelector('.set-btn'); if (!b) return { missing: true };
          const r = b.getBoundingClientRect(), cs = getComputedStyle(b);
          return { w: Math.round(r.width), h: Math.round(r.height), vis: cs.display !== 'none' && cs.visibility !== 'hidden' && r.width > 0,
            inside: r.left >= 0 && r.right <= innerWidth + 0.5, top: Math.round(r.top), label: b.getAttribute('aria-label'), overflow: document.documentElement.scrollWidth - innerWidth };
        });
        await page.locator('.set-btn').click();
        const o = await page.evaluate(() => { const p = document.getElementById('set-pop').getBoundingClientRect();
          return { open: !document.getElementById('set-pop').hidden, exp: document.querySelector('.set-btn').getAttribute('aria-expanded'),
            inPop: document.getElementById('set-pop').contains(document.activeElement), popInside: p.left >= 0 && p.right <= innerWidth + 0.5,
            overflow: document.documentElement.scrollWidth - innerWidth }; });
        await page.keyboard.press('Escape');
        const c = await page.evaluate(() => ({ closed: document.getElementById('set-pop').hidden, exp: document.querySelector('.set-btn').getAttribute('aria-expanded'),
          focus: document.activeElement === document.querySelector('.set-btn') }));
        rec(devName, `settings: ${w}px ${p} button visible, >=44px, popover opens and Escape closes`,
          !m.missing && m.vis && m.w >= 44 && m.h >= 44 && m.inside && m.overflow <= 1 && o.open && o.exp === 'true' && o.inPop && o.popInside && o.overflow <= 1
          && c.closed && c.exp === 'false' && c.focus, JSON.stringify({ ...m, ...o, closed: c.closed, focus: c.focus }));
      }
    }
    await page.setViewportSize(vp);
    rec(devName, 'settings: no console errors on any page', errors.length === 0, errors.slice(0, 3).join(' | '));

    // a new visitor (Brazilian phone): English on the landing page, then on the menu; Escuro applies at once
    const nctx = await browser.newContext({ locale: 'pt-BR', ...ctxOpts, baseURL: BASE });
    const np = await nctx.newPage();
    const nerr = [];
    np.on('pageerror', e => nerr.push('pageerror: ' + e.message));
    np.on('console', m => { if (m.type() === 'error') nerr.push('console: ' + m.text()); });
    await login(np); // private mode: the demo sits behind the login wall
    await np.goto('/');
    const pt = await np.evaluate(() => ({ lang: document.documentElement.lang, h1: document.querySelector('h1').textContent, code: document.querySelector('.set-code').textContent }));
    await np.locator('.set-btn').click();
    // outside click closes it
    await np.mouse.click(5, 300);
    const outside = await np.evaluate(() => document.getElementById('set-pop').hidden);
    await np.locator('.set-btn').click();
    await Promise.all([np.waitForEvent('load'), np.locator('[data-set-lang="en"]').click()]);
    await np.waitForFunction(() => document.documentElement.lang === 'en');
    const en = await np.evaluate(() => ({ lang: document.documentElement.lang, title: document.title, h1: document.querySelector('h1').textContent,
      how: document.querySelector('.l-steps h2').textContent, demos: document.getElementById('demos-h').textContent,
      btns: [...document.querySelectorAll('#demos .card-row')].slice(0, 1).map(r => [...r.querySelectorAll('.links a')].map(a => a.textContent.trim()).join('|'))[0],
      cf: document.querySelector('#cf .cf-item b')?.textContent, mq: document.getElementById('mq')?.getAttribute('aria-label'), code: document.querySelector('.set-code').textContent,
      checked: document.querySelector('[data-set-lang="en"]').getAttribute('aria-checked'), cookie: document.cookie, url: location.search,
      overflow: document.documentElement.scrollWidth - innerWidth }));
    rec(devName, 'settings: choosing English translates the landing page', pt.lang === 'pt-BR' && pt.code === 'PT' && outside && en.lang === 'en' && en.h1.startsWith('The dish reaches the table')
      && en.title.includes('3D menu') && en.how === 'Point your camera' && en.demos === 'Demos' && en.btns === 'Menu · table 7|Server / kitchen|Owner dashboard'
      && en.mq.includes('Show the menu QR') && en.code === 'EN' && en.checked === 'true' && en.cookie.includes('mv_lang=en') && en.url === '' && en.overflow <= 1,
      JSON.stringify({ pt, outside, ...en }));
    await np.goto(`/m/${SLUG}?mesa=7&k=${K7}`);
    const menu = await np.evaluate(() => ({ lang: document.documentElement.lang, dish: document.querySelector('.dish h3').textContent.trim() }));
    rec(devName, 'settings: English persists to the menu', menu.lang === 'en' && menu.dish === 'Roast chicken with vegetables', JSON.stringify(menu));
    const bgOf = () => np.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--bg').trim());
    await np.evaluate(() => window.mvTheme.set('light'));
    const before = await bgOf();
    await np.locator('.set-btn').click();
    await np.locator('[data-set-theme="dark"]').click();
    const now = await bgOf();
    const stillOpen = await np.evaluate(() => !document.getElementById('set-pop').hidden);
    await np.goto('/');
    const afterNav = await bgOf();
    const dark = await np.evaluate(() => ({ theme: document.documentElement.dataset.theme, h1: document.querySelector('h1').textContent }));
    rec(devName, 'settings: Escuro switches --bg at once and persists', before !== now && now === '#14180f' && stillOpen && afterNav === now && dark.theme === 'dark' && dark.h1.startsWith('The dish'),
      JSON.stringify({ before, now, stillOpen, afterNav, ...dark }));
    // keyboard: Enter opens, arrow keys move inside a group, Escape closes and returns focus
    await np.locator('.set-btn').focus();
    await np.keyboard.press('Enter');
    const k1 = await np.evaluate(() => document.activeElement.getAttribute('data-set-lang'));
    await np.keyboard.press('ArrowRight');
    const k2 = await np.evaluate(() => document.activeElement.getAttribute('data-set-lang'));
    await np.keyboard.press('Escape');
    const k3 = await np.evaluate(() => ({ closed: document.getElementById('set-pop').hidden, btn: document.activeElement.classList.contains('set-btn') }));
    rec(devName, 'settings: keyboard opens, moves and closes the popover', k1 === 'en' && k2 === 'es' && k3.closed && k3.btn, JSON.stringify({ k1, k2, ...k3 }));
    rec(devName, 'settings: no console errors for the new visitor', nerr.length === 0, nerr.slice(0, 3).join(' | '));
    await nctx.close();
  }

  // 8. Landing page: motion clip <-> QR hero, coverflow, sketches, demo list.
  if (T('landing')) {
    errors.length = 0;
    await page.goto('/'); await page.waitForTimeout(1500);
    rec(devName, 'landing: no errors on /', errors.length === 0, errors.slice(0, 3).join(' | '));
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    rec(devName, 'landing: no sideways scroll on /', overflow <= 1, `overflow=${overflow}px`);
    const rows = await page.$$eval('#demos .card-row:not(.card-d)', rs => rs.map(r => [...r.querySelectorAll('.links a')].map(a => a.textContent.trim()).join('|')));
    rec(devName, 'landing: demo list keeps the three buttons per restaurant', rows.length > 0 && rows.every(r => r.includes('Cardápio · mesa 7') && r.includes('Garçom') && r.includes('Painel do dono')), `${rows.length} rows`);
    const dRow = await page.$$eval('#demos .card-d', rs => rs.map(r => [r.querySelector('h2').textContent.trim(), [...r.querySelectorAll('.links a')].map(a => a.getAttribute('href')).join('|')]));
    rec(devName, 'landing: Mode D card links sales, costs and taxes', dRow.length === 1 && dRow[0][0].includes('Modo D') && ['/vendas', '/custos', '/impostos'].every(x => dRow[0][1].includes(x)), JSON.stringify(dRow));

    const playing = await page.evaluate(async () => { const v = document.querySelector('#mq video'); const t0 = v.currentTime; await new Promise(r => setTimeout(r, 700)); return { paused: v.paused, moved: v.currentTime !== t0, can: v.canPlayType('video/mp4; codecs="avc1.4D401E"') }; });
    rec(devName, 'landing: hero clip plays', !playing.paused && playing.moved, JSON.stringify(playing));
    await page.locator('#mq').scrollIntoViewIfNeeded();
    const waitMq = (want) => page.waitForFunction((w) => { const m = document.getElementById('mq'); const c = m.className; return w ? c.includes('qr-on') : !c.includes('is-qr') && !c.includes('qr-on') && !m.querySelector('video').paused; }, want, { timeout: 6000 }).catch(() => {});
    await page.locator('#mq').click();
    await waitMq(true); // the dissolve runs ~1.2 s; slower on a loaded machine
    const st = await page.evaluate(() => { const m = document.getElementById('mq'); return { cls: m.className, pressed: m.getAttribute('aria-pressed'), canvas: m.querySelector('canvas').hidden, paused: m.querySelector('video').paused, url: m.dataset.url }; });
    rec(devName, 'landing: tap turns the clip into the QR', st.cls.includes('is-qr') && st.cls.includes('qr-on') && st.pressed === 'true' && st.canvas && st.paused, JSON.stringify(st));
    // decode what is actually on screen: element screenshot -> pixels in the page -> jsQR in Node
    const png = (await page.locator('#mq').screenshot()).toString('base64');
    const px = await page.evaluate(async (b64) => {
      const img = new Image(); img.src = 'data:image/png;base64,' + b64; await img.decode();
      const c = document.createElement('canvas'); c.width = img.naturalWidth; c.height = img.naturalHeight;
      const x = c.getContext('2d'); x.drawImage(img, 0, 0); const d = x.getImageData(0, 0, c.width, c.height).data;
      let bin = ''; for (let i = 0; i < d.length; i += 8192) bin += String.fromCharCode.apply(null, d.subarray(i, i + 8192));
      return { w: c.width, h: c.height, b64: btoa(bin) };
    }, png);
    const q = jsQR(new Uint8ClampedArray(Buffer.from(px.b64, 'base64')), px.w, px.h);
    const want = `/m/${SLUG}?mesa=7&k=${K7}&ver3d=1`;
    rec(devName, 'landing: hero QR scans to the table-7 demo menu', !!q && q.data === st.url && q.data.endsWith(want), q ? q.data : 'no decode');
    await page.locator('#mq').focus();
    await page.keyboard.press('Enter');
    await waitMq(false);
    const back = await page.evaluate(() => { const m = document.getElementById('mq'); return { cls: m.className, paused: m.querySelector('video').paused, canvas: m.querySelector('canvas').hidden }; });
    rec(devName, 'landing: Enter turns the QR back into the clip', !back.cls.includes('is-qr') && !back.cls.includes('qr-on') && !back.paused && back.canvas, JSON.stringify(back));
    await page.keyboard.press(' ');
    await waitMq(true);
    rec(devName, 'landing: Space shows the QR again', (await page.getAttribute('#mq', 'class')).includes('qr-on'));

    // coverflow: arrow keys, buttons, swipe, tapping the front dish opens the menu
    const idx = async () => +(await page.getAttribute('#cf', 'data-index'));
    const nCf = await page.locator('#cf .cf-item').count(), nx = i => (i + 1) % nCf;
    await page.locator('#cf').focus();
    const i0 = await idx();
    await page.keyboard.press('ArrowRight'); const i1 = await idx();
    await page.keyboard.press('ArrowLeft'); const i2 = await idx();
    rec(devName, 'landing: coverflow moves with arrow keys', i1 === nx(i0) && i2 === i0, `${i0}->${i1}->${i2}`);
    await page.locator('#cf [data-go="1"]').click(); const i3 = await idx();
    rec(devName, 'landing: coverflow next button', i3 === nx(i2), `${i2}->${i3}`);
    await page.locator('#cf .cf-stage').scrollIntoViewIfNeeded(); // the photo hero made the page taller
    const box = await page.locator('#cf .cf-stage').boundingBox();
    const y = box.y + box.height / 2, x0 = box.x + box.width / 2;
    const at = await page.evaluate(([x, y]) => { const e = document.elementFromPoint(x, y); return `${Math.round(y)}/${innerHeight} sy=${scrollY} ${e ? e.className : 'none'}`; }, [x0 + 90, y]);
    if (ctxOpts.hasTouch) { // a real finger swipe on phones
      const cdp = await ctx.newCDPSession(page);
      const touch = (type, x) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y }] });
      await touch('touchStart', x0 + 90);
      for (let s = 1; s <= 6; s++) { await touch('touchMove', x0 + 90 - s * 30); await page.waitForTimeout(16); }
      await touch('touchEnd');
      await cdp.detach();
    } else {
      await page.mouse.move(x0 + 90, y); await page.mouse.down(); await page.mouse.move(x0 - 20, y, { steps: 4 }); await page.mouse.move(x0 - 90, y, { steps: 4 }); await page.mouse.up();
    }
    await page.waitForFunction((i) => +document.getElementById('cf').dataset.index !== i, i3, { timeout: 2000 }).catch(() => {});
    const i4 = await idx();
    rec(devName, 'landing: coverflow swipes', i4 === nx(i3) && new URL(page.url()).pathname === '/', `${i3}->${i4} url=${new URL(page.url()).pathname} at=${at}`);
    await page.waitForTimeout(900);
    await Promise.all([page.waitForURL(/\/m\//, { timeout: 5000 }).catch(() => {}), page.locator('#cf .cf-item.cur').click()]);
    rec(devName, 'landing: front dish opens the demo menu', new URL(page.url()).pathname === `/m/${SLUG}`, page.url());
    await page.goBack();

    const sk = await page.evaluate(() => { const s = document.querySelector('.sketches'); if (!s) return null;
      const svgs = [...s.querySelectorAll('svg')]; return { n: svgs.length, z: getComputedStyle(s).zIndex, land: getComputedStyle(document.querySelector('.land')).zIndex,
        maxOp: Math.max(...svgs.map(v => +getComputedStyle(v).opacity)), events: getComputedStyle(s).pointerEvents }; });
    const wantN = devName === 'desktop' ? 14 : 7;
    rec(devName, 'landing: faint line sketches fall behind the content', !!sk && sk.n === wantN && sk.z === '0' && sk.land === '1' && sk.maxOp <= 0.2 && sk.events === 'none', JSON.stringify(sk));

    // reduced motion: the QR is shown still, no sketches, no autoplay
    const rctx = await browser.newContext({ ...ctxOpts, baseURL: BASE, reducedMotion: 'reduce', storageState: await ctx.storageState() });
    const rp = await rctx.newPage();
    await rp.goto('/'); await rp.waitForTimeout(800);
    const r = await rp.evaluate(() => ({ cls: document.getElementById('mq').className, paused: document.querySelector('#mq video').paused, sketches: !!document.querySelector('.sketches') }));
    rec(devName, 'landing: reduced motion shows the QR still, no sketches', r.cls.includes('qr-on') && r.paused && !r.sketches, JSON.stringify(r));
    await rctx.close();
  }

  // 10. Live status: the diner follows a waiter call and a phone order step by step (phone only).
  if (T('status') && devName === 'iphone') await statusChecks(devName, ctx, page, errors);
  // 11. Garçom / Cozinha / Ao vivo screens (desktop context, checked at iPad and phone sizes).
  if (T('live') && devName === 'desktop') await liveChecks(devName, ctx, errors);
  // 12. Free-plan budget: D1 rows per poll, polling pauses/backs off, cached menu survives D1, QR pages.
  if (T('perf') && devName === 'desktop') await perfChecks(devName, ctx, errors);
  // 13. Sales ledger: rollups = raw report, D1 rows per view, imports, dedupe, Associar, fechamento.
  if (T('ledger') && devName === 'desktop') await ledgerChecks(devName, ctx, errors, { rec, watchErrors, SLUG });
  // 14. Taxes and fees estimates: hand-computed month, settings, manual rate, disclaimer, 44 px, rows read.
  if (T('impostos') && devName === 'desktop') await impostosChecks(devName, ctx, errors, { rec, watchErrors, SLUG });
  // 15. Recipe costing: fichas, price list paste, CMV math, stock variance, real cost in the matrix.
  if (T('custos') && devName === 'desktop') await custosChecks(devName, ctx, errors, { rec, watchErrors, SLUG });
  await browser.close();
}

/* ---------- performance / free-plan budget ---------- */
// QR codes of the cards on the current page, decoded in Node (same method as the qrcode check).
async function decodeCards(p) {
  const shots = await p.evaluate(async () => {
    const out = [];
    for (const card of document.querySelectorAll('.qr-card')) {
      let xml = new XMLSerializer().serializeToString(card.querySelector('.qc-code svg'));
      if (!xml.includes('xmlns=')) xml = xml.replace('<svg', '<svg xmlns="http://www.w3.org/2000/svg"');
      const img = new Image(); img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(xml);
      await img.decode();
      const c = document.createElement('canvas'); c.width = c.height = 360; const x = c.getContext('2d');
      x.drawImage(img, 0, 0, 360, 360);
      const px = x.getImageData(0, 0, 360, 360).data;
      let bin = ''; for (let i = 0; i < px.length; i += 8192) bin += String.fromCharCode.apply(null, px.subarray(i, i + 8192));
      out.push({ table: card.querySelector('.qc-table b').textContent, b64: btoa(bin) });
    }
    return out;
  });
  return shots.map(sh => { const q = jsQR(new Uint8ClampedArray(Buffer.from(sh.b64, 'base64')), 360, 360); return { table: sh.table, ok: !!q && new RegExp(`/m/${SLUG}\\?mesa=${sh.table}&k=[\\w-]{16}$`).test(q.data) }; });
}

async function perfChecks(dev, ctx, errors) {
  const p = await ctx.newPage(); watchErrors(p, errors);
  await p.goto(`/staff/${SLUG}/garcom`);
  // nothing pending: close whatever is open at this restaurant
  await p.evaluate(async slug => {
    const f = await (await fetch(`/api/staff/${slug}/feed?lite=1`)).json();
    const post = (kind, id, status) => fetch(`/api/staff/${slug}/status`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ kind, id, status }) });
    for (const c of f.calls) await post('call', c.id, 'feito');
    for (const o of f.orders) await post('order', o.id, 'entregue');
  }, SLUG);
  await p.close();
  errors.length = 0;

  // Plain fetches from a page (its cookies; not watched for errors: some answers are 503 on purpose).
  const dp = await ctx.newPage();
  await dp.goto(`/m/${SLUG}?mesa=7`);
  const get = path => dp.evaluate(async path => { const r = await fetch(path); return { status: r.status, rows: r.headers.get('x-d1-rows-read'), cc: r.headers.get('cache-control'), body: await r.text() }; }, path);
  // D1 rows read per idle poll (x-d1-rows-read: local dev only). The first request warms the
  // session cache; the login-session lookup is then 0 rows too.
  const rows = async path => { const r = await get(path); return { status: r.status, rows: r.rows }; };
  await rows(`/api/staff/${SLUG}/feed`);
  const hub = await rows(`/api/staff/${SLUG}/feed`), lite = await rows(`/api/staff/${SLUG}/feed?lite=1`);
  rec(dev, 'perf: idle staff poll reads <= 5 D1 rows (hub and Garçom/Cozinha)', hub.status === 200 && hub.rows != null && +hub.rows <= 5 && +lite.rows <= 5, JSON.stringify({ hub, lite }));

  // Staff hub polling: 4 s while busy, slower when idle, nothing while hidden, 4 s again on a tap.
  const sp = await ctx.newPage(); watchErrors(sp, errors);
  await sp.clock.install();
  const polls = [];
  sp.on('request', r => { if (r.url().includes('/feed')) polls.push(Date.now()); });
  await sp.goto(`/staff/${SLUG}`);
  const sim = async secs => { for (let i = 0; i < secs; i++) { await sp.clock.runFor(1000); await sp.waitForTimeout(25); } };
  const count = async secs => { const n = polls.length; await sim(secs); return polls.length - n; };
  const first30 = await count(30);
  await sim(100); // idle for over 2 min in all
  const idle60 = await count(60);
  rec(dev, 'perf: staff polling backs off to 15 s when nothing is pending', first30 >= 6 && idle60 >= 3 && idle60 <= 5, `first 30 s: ${first30} polls, after 2 min idle: ${idle60} per minute`);
  await sp.evaluate(() => document.dispatchEvent(new Event('pointerdown')));
  const afterTap = await count(5);
  rec(dev, 'perf: a tap brings polling back to 4 s', afterTap >= 1, `${afterTap} poll(s) within 5 s of the tap`);
  const setHidden = h => sp.evaluate(h => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => h ? 'hidden' : 'visible' });
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => h });
    document.dispatchEvent(new Event('visibilitychange'));
  }, h);
  await setHidden(true);
  const hidden60 = await count(60);
  const nb = polls.length;
  await setHidden(false);
  await sim(1);
  const back = polls.length - nb;
  rec(dev, 'perf: polling stops while the tab is hidden, resumes when shown', hidden60 === 0 && back >= 1, `hidden 60 s: ${hidden60}, on show: ${back}`);
  await sp.close();

  // Diner menu: served from the Cache API when D1 fails (?_d1fail=1, dev only), neutral error page.
  await dp.goto(`/m/${SLUG}?mesa=7`);
  const n0 = await dp.locator('.dish').count();
  const r = await dp.goto(`/m/${SLUG}?mesa=7&_d1fail=1`);
  const n1 = await dp.locator('.dish').count();
  rec(dev, 'perf: menu still renders when D1 fails (cached copy)', r.status() === 200 && n1 === n0 && n1 > 0, `status ${r.status()}, ${n1}/${n0} dishes`);
  const err = await get(`/m/nao-existe-${Date.now().toString(36)}?_d1fail=1`);
  rec(dev, 'perf: diner error page is neutral (no Cloudflare/quota wording)', err.status === 503 && err.body.includes('Cardápio indisponível') && !/cloudflare|quota|cota|limite|plano|US\$/i.test(err.body), `status ${err.status}`);
  // the cached menu is refreshed at once by a sold-out switch (and again when it is switched back)
  const did = await dp.$eval('.dish:not(.soldout)', l => +l.dataset.id);
  const so = v => dp.evaluate(async ({ slug, d, v }) => (await fetch(`/api/staff/${slug}/soldout`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ d, v }) })).status, { slug: SLUG, d: did, v });
  const marked = async () => new RegExp(`class="dish[^"]*\\bsoldout\\b[^"]*" data-id="${did}"`).test((await get(`/m/${SLUG}?mesa=7`)).body);
  const s1 = await so(true), on = await marked(), s2 = await so(false), off = await marked();
  rec(dev, 'perf: sold-out switch shows on the cached diner menu right away', s1 === 200 && s2 === 200 && on && !off, JSON.stringify({ did, on, off }));
  const imgs = await dp.$$eval('.dish .photo img', ls => ls.map(i => [i.getAttribute('loading'), i.getAttribute('fetchpriority')]));
  rec(dev, 'perf: first dish photo loads eagerly with high priority, the rest lazily', imgs.length > 1 && imgs[0].join() === 'eager,high' && imgs.slice(1).every(a => a[0] === 'lazy' && a[1] === null), JSON.stringify(imgs.slice(0, 3)));

  // Analytics queues left by earlier visits are sent (bounded, < 24 h) and then removed; a queue
  // the server refuses (unsigned session) and the old array format are dropped.
  const op = await ctx.newPage();
  await op.goto(`/m/${SLUG}?mesa=7`);
  const old = await op.evaluate(() => JSON.parse(document.getElementById('cfg').textContent).sid); // a real, signed session
  await op.close();
  const now = Date.now(), bad = 'perfbad' + now.toString(36);
  await dp.evaluate(({ old, bad, slug, now }) => {
    localStorage.setItem('mv_q_' + old, JSON.stringify({ s: { id: old, r: slug, t: 7 }, e: [
      { id: 'perfa' + now, kind: 'dish_open', d: null, v: null, at: now - 60000 },
      { id: 'perfb' + now, kind: 'dish_open', d: null, v: null, at: now - 25 * 3600000 }] }));
    localStorage.setItem('mv_q_' + bad, JSON.stringify({ s: { id: bad, r: slug, t: 7 }, e: [{ id: 'perfc' + now, kind: 'dish_open', d: null, v: null, at: now }] }));
    localStorage.setItem('mv_q_' + bad + 'x', JSON.stringify([{ id: 'perfd' + now, kind: 'menu_open', d: null, v: null }])); // old format
  }, { old, bad, slug: SLUG, now });
  const sent = dp.waitForResponse(r => r.url().includes('/api/events') && (r.request().postData() || '').includes(old), { timeout: 8000 }).catch(() => null);
  await dp.reload();
  const sr = await sent;
  const qb = sr ? JSON.parse(sr.request().postData()) : null;
  await dp.waitForTimeout(1500);
  const left = await dp.evaluate(() => Object.keys(localStorage).filter(k => k.startsWith('mv_q_')));
  rec(dev, 'perf: old analytics queues are sent (only < 24 h) and nothing is left behind', sr && sr.status() === 200 && qb.e.length === 1 && qb.e[0].id === 'perfa' + now && left.length === 0,
    JSON.stringify({ status: sr && sr.status(), sent: qb && qb.e.map(e => e.id), left }));

  // Versioned CSS/JS are immutable for a year; media keep a day.
  const v = (await get(`/m/${SLUG}`)).body.match(/\/static\/app\.css\?v=(\w+)/)[1];
  const css = await get(`/static/app.css?v=${v}`), photo = await get('/static/photos/espresso.webp');
  rec(dev, 'perf: /static/app.css?v=.. is immutable, photos cached a day', /max-age=31536000/.test(css.cc) && /immutable/.test(css.cc) && /max-age=86400/.test(photo.cc), `${css.cc} | ${photo.cc}`);
  await dp.close();

  // QR sheet: at most 20 tables per page, prev/next links, every code still scans.
  const qp = await ctx.newPage(); watchErrors(qp, errors);
  await qp.goto(`/admin/${SLUG}/qr?de=1&ate=45`);
  const c1 = await qp.locator('.qr-card').count();
  await qp.click('.qr-pages a[rel="next"]');
  await qp.waitForURL(/pag=2/);
  const p2 = await decodeCards(qp);
  const tables = p2.map(x => x.table).join(',');
  await qp.click('.qr-pages a[rel="next"]');
  await qp.waitForURL(/pag=3/);
  const c3 = await qp.locator('.qr-card').count(), prev = await qp.locator('.qr-pages a[rel="prev"]').count(), next = await qp.locator('.qr-pages a[rel="next"]').count();
  rec(dev, 'perf: QR sheet pages 20 tables at a time and every code scans', c1 === 20 && p2.length === 20 && p2.every(x => x.ok) && tables.startsWith('21,') && tables.endsWith(',40') && c3 === 5 && prev === 1 && next === 0,
    JSON.stringify({ c1, p2: p2.length, bad: p2.filter(x => !x.ok).map(x => x.table), c3, prev, next }));
  await qp.close();

  rec(dev, 'perf: no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
}

/* ---------- live status helpers ---------- */
function watchErrors(p, errors) {
  p.on('pageerror', e => errors.push('pageerror: ' + e.message));
  p.on('console', m => { if (m.type() === 'error') errors.push('console: ' + m.text()); });
  p.on('response', r => { if (r.status() >= 400 && !r.url().includes('favicon')) errors.push(`http ${r.status()}: ${r.url()}`); });
}
// Close whatever earlier runs left open at these test tables (calls -> feito, orders -> entregue).
async function cleanTables(p, tables) {
  await p.evaluate(async ({ slug, tables }) => {
    const f = await (await fetch(`/api/staff/${slug}/feed?lite=1`)).json();
    const post = (kind, id, status) => fetch(`/api/staff/${slug}/status`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ kind, id, status }) });
    for (const c of f.calls) if (tables.includes(c.t)) await post('call', c.id, 'feito');
    for (const o of f.orders) if (tables.includes(o.t)) await post('order', o.id, 'entregue');
  }, { slug: SLUG, tables });
}
async function trk(p, kind) {
  return p.evaluate(k => {
    const c = document.querySelector(`.trk[data-kind="${k}"]`);
    if (!c) return null;
    const cur = c.querySelector('.steps li.cur span');
    return { s: c.dataset.s, msg: c.querySelector('.trk-msg').textContent, cur: cur ? cur.textContent : null,
      steps: [...c.querySelectorAll('.steps span')].map(s => s.textContent), x: !!c.querySelector('.trk-x'),
      live: document.getElementById('track').getAttribute('aria-live') };
  }, kind);
}
// Wait for the diner's tracker to reach `s`; returns ms taken (or -1).
async function waitTrk(p, kind, s, ms = 7000) {
  const t = Date.now();
  try { await p.waitForSelector(`.trk[data-kind="${kind}"][data-s="${s}"]`, { timeout: ms }); return Date.now() - t; } catch { return -1; }
}
async function orderOnPhone(p) {
  const id = await p.$eval('.dish:not(.soldout)', l => l.dataset.id);
  await p.locator(`.dish[data-id="${id}"] .photo`).click();
  await p.locator('#sheet-actions .btn:not([data-3d])').last().click();
  await p.waitForTimeout(300);
  await p.locator('#cart-btn').click();
  const sent = p.waitForResponse(r => r.url().includes('/api/orders'));
  await p.locator('#send').click();
  return (await sent).status();
}

async function statusChecks(dev, ctx, page, errors) {
  const staff = await ctx.newPage(); watchErrors(staff, errors);
  await staff.goto(`/staff/${SLUG}`);
  await cleanTables(staff, [41, 42, 43]);
  errors.length = 0;
  const statusReqs = [];
  page.on('request', r => { if (r.url().includes('/api/status')) statusReqs.push(Date.now()); });
  const press = async (kind, t, st) => {
    const b = staff.locator(`#feed li[data-kind="${kind}"][data-t="${t}"] button[data-st="${st}"]`);
    await b.waitFor({ timeout: 6000 });
    // the feed is updated in place: wait until the row is enabled (no request of ours in flight)
    await staff.waitForFunction(sel => { const e = document.querySelector(sel); return e && !e.disabled; }, `#feed li[data-kind="${kind}"][data-t="${t}"] button[data-st="${st}"]`, { timeout: 6000 }).catch(() => {});
    await b.click();
  };

  // waiter call: received -> seen -> on the way -> done
  await page.goto(`/m/${SLUG}?mesa=41&k=${await tableK(page, 41)}`);
  await page.click('#call');
  await page.waitForSelector('.trk[data-kind="call"]', { timeout: 4000 }).catch(() => {});
  const c0 = await trk(page, 'call');
  const btn = await page.$eval('#call', b => ({ dis: b.disabled, txt: b.textContent }));
  rec(dev, 'status: call shows "Recebido" and the button turns into "Chamado enviado"', c0 && c0.s === 'novo' && c0.cur === 'Recebido' && c0.live === 'polite' && btn.dis && btn.txt === 'Chamado enviado', JSON.stringify({ c0, btn }));
  await press('call', 41, 'visto');
  let ms = await waitTrk(page, 'call', 'visto');
  let c = await trk(page, 'call');
  rec(dev, 'status: staff "Marcar visto" -> diner sees "O garçom viu seu chamado"', ms >= 0 && c.msg === 'O garçom viu seu chamado.' && c.cur === 'Visto', `${ms} ms ${JSON.stringify(c)}`);
  await press('call', 41, 'a_caminho');
  ms = await waitTrk(page, 'call', 'a_caminho');
  c = await trk(page, 'call');
  rec(dev, 'status: staff "Estou indo" -> diner sees it on the way to table 41', ms >= 0 && c.msg === 'Está a caminho da mesa 41.', `${ms} ms ${JSON.stringify(c)}`);
  await page.reload();
  ms = await waitTrk(page, 'call', 'a_caminho', 3000);
  rec(dev, 'status: reload keeps the tracker and the disabled call button', ms >= 0 && await page.$eval('#call', b => b.disabled), `${ms} ms`);
  await press('call', 41, 'feito');
  ms = await waitTrk(page, 'call', 'feito');
  c = await trk(page, 'call');
  const n0 = statusReqs.length;
  await page.waitForTimeout(11000);
  const btn2 = await page.$eval('#call', b => ({ dis: b.disabled, txt: b.textContent }));
  rec(dev, 'status: "Marcar atendido" -> tracker done, close button, call button back', ms >= 0 && c.x && c.msg.startsWith('Chamado atendido') && !btn2.dis && btn2.txt === 'Chamar garçom', `${ms} ms ${JSON.stringify({ c, btn2 })}`);
  rec(dev, 'status: polling stops once done (no /api/status in 11 s)', statusReqs.length === n0, `${statusReqs.length - n0} extra`);
  await page.click('.trk[data-kind="call"] .trk-x');
  rec(dev, 'status: close button hides the tracker', await page.$eval('#track', t => t.hidden));

  // phone order: received -> confirmed -> preparing -> ready -> on the way -> delivered
  await page.goto(`/m/${SLUG}?mesa=42&k=${await tableK(page, 42)}`);
  const st = await orderOnPhone(page);
  await page.waitForSelector('.trk[data-kind="order"]', { timeout: 4000 }).catch(() => {});
  const o0 = await trk(page, 'order');
  rec(dev, 'status: phone order shows "Recebido"', st === 200 && o0 && o0.s === 'novo' && o0.cur === 'Recebido' && o0.steps.join('|') === 'Recebido|Confirmado|Preparando|Pronto|Entregue', JSON.stringify(o0));
  const want = { confirmado: ['Confirmar', 'Confirmado', 'Pedido confirmado pela equipe.'], preparando: ['Começar preparo', 'Preparando', 'A cozinha está preparando seu pedido.'],
    pronto: ['Marcar pronto', 'Pronto', 'Pronto, já vai sair.'], a_caminho: ['Levar à mesa', 'Pronto', 'Está a caminho da mesa 42.'], entregue: ['Marcar entregue', null, 'Pedido entregue. Bom apetite!'] };
  for (const [s, [label, cur, msg]] of Object.entries(want)) {
    await press('order', 42, s);
    ms = await waitTrk(page, 'order', s);
    const o = await trk(page, 'order');
    rec(dev, `status: staff "${label}" -> diner order shows ${s}`, ms >= 0 && o.msg === msg && o.cur === cur, `${ms} ms ${JSON.stringify(o)}`);
  }
  const n1 = statusReqs.length;
  await page.waitForTimeout(6000);
  rec(dev, 'status: order polling stops after "Entregue"', statusReqs.length === n1, `${statusReqs.length - n1} extra`);

  // English, at 375 px
  const vp = page.viewportSize();
  await page.setViewportSize({ width: 375, height: 812 });
  await page.goto(`/m/${SLUG}?mesa=43&k=${await tableK(page, 43)}&lang=en`);
  await page.click('#call');
  await page.waitForSelector('.trk[data-kind="call"]', { timeout: 4000 }).catch(() => {});
  const e0 = await trk(page, 'call');
  await press('call', 43, 'visto');
  ms = await waitTrk(page, 'call', 'visto');
  const e1 = await trk(page, 'call');
  const ov = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  rec(dev, 'status: English tracker ("Call received" -> "Your server has seen your call.")', e0 && e0.msg.startsWith('Call received') && e0.steps.join('|') === 'Received|Seen|On the way|Done'
    && ms >= 0 && e1.msg === 'Your server has seen your call.' && (await page.textContent('#call')) === 'Call sent', JSON.stringify({ e0, e1, ms }));
  rec(dev, 'status: no sideways scroll at 375 px with the tracker open', ov <= 1, `overflow=${ov}px`);
  await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
  await page.waitForTimeout(300);
  const cover = await page.evaluate(() => ({ foot: Math.round(document.querySelector('.foot').getBoundingClientRect().bottom), bar: Math.round(document.getElementById('bar').getBoundingClientRect().top) }));
  rec(dev, 'status: the taller bar does not cover the end of the menu', cover.foot <= cover.bar, JSON.stringify(cover));
  await press('call', 43, 'feito');
  await waitTrk(page, 'call', 'feito');
  await page.setViewportSize(vp);
  rec(dev, 'status: no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
  await staff.close();
}

async function liveChecks(dev, ctx, errors) {
  const open = async path => { const p = await ctx.newPage(); watchErrors(p, errors); await p.goto(path); return p; };
  const kp = await open(`/staff/${SLUG}/cozinha`), gp = await open(`/staff/${SLUG}/garcom`), bp = await open(`/admin/${SLUG}/ao-vivo`);
  await cleanTables(kp, [44]);
  const dp = await ctx.newPage(); watchErrors(dp, errors);
  await dp.goto(`/m/${SLUG}?mesa=44&k=${await tableK(kp, 44)}`);
  errors.length = 0;
  const t0 = Date.now();
  await orderOnPhone(dp);
  let ok = await kp.waitForSelector('.ticket[data-t="44"]', { timeout: 6500 }).then(() => true, () => false);
  const tk = ok ? await kp.$eval('.ticket[data-t="44"]', t => ({ items: [...t.querySelectorAll('.items li')].map(l => l.textContent), btns: [...t.querySelectorAll('button')].map(b => b.textContent) })) : null;
  rec(dev, 'live: phone order appears in Cozinha within 6 s', ok && tk.items.length > 0 && /^\d+× /.test(tk.items[0]) && tk.btns.join('|') === 'Começar preparo|Marcar pronto', `${Date.now() - t0} ms ${JSON.stringify(tk)}`);
  await kp.locator('.ticket[data-t="44"] button[data-st="preparando"]').click();
  let ms = await waitTrk(dp, 'order', 'preparando');
  rec(dev, 'live: "Começar preparo" -> diner shows Preparando', ms >= 0 && (await trk(dp, 'order')).cur === 'Preparando', `${ms} ms`);
  await kp.locator('.ticket[data-t="44"] button[data-st="pronto"]').click();
  const t1 = Date.now();
  ok = await gp.waitForSelector('.tcard[data-t="44"] .trow[data-kind="order"][data-s="pronto"]', { timeout: 6500 }).then(() => true, () => false);
  rec(dev, 'live: "Marcar pronto" -> order appears in Garçom within 6 s', ok, `${Date.now() - t1} ms`);
  ms = await waitTrk(dp, 'order', 'pronto');
  rec(dev, 'live: diner shows "Pronto, já vai sair."', ms >= 0 && (await trk(dp, 'order')).msg === 'Pronto, já vai sair.', `${ms} ms`);
  await kp.waitForTimeout(4500);
  rec(dev, 'live: ready ticket left the kitchen screen', (await kp.$('.ticket[data-t="44"]')) === null);
  // owner board: rendered counts match the data it received
  const resp = await bp.waitForResponse(r => r.url().includes(`/api/admin/${SLUG}/live`), { timeout: 12000 });
  const d = await resp.json(); await bp.waitForTimeout(200);
  const want = { call: d.calls.length, novo: 0, confirmado: 0, preparando: 0, pronto: 0, a_caminho: 0 };
  for (const o of d.orders) want[o.s === 'visto' ? 'confirmado' : o.s]++;
  const got = await bp.$$eval('#counts .kpi', ks => Object.fromEntries(ks.map(k => [k.dataset.k, k.querySelector('strong').textContent])));
  const match = Object.entries(want).every(([k, v]) => got[k] === String(v)) && want.pronto >= 1;
  const row44 = await bp.$eval('#tables-live', t => { const c = t.querySelector('.lt[data-t="44"]'); return c ? c.textContent : ''; });
  rec(dev, 'live: board counts match the open calls/orders', match && row44.includes('Pronto'), JSON.stringify({ want, got, row44 }));
  await gp.locator('.tcard[data-t="44"] .trow[data-kind="order"] button[data-st="entregue"]').click();
  ms = await waitTrk(dp, 'order', 'entregue');
  rec(dev, 'live: "Marcar entregue" (Garçom) -> diner order done', ms >= 0 && (await trk(dp, 'order')).x, `${ms} ms`);
  await bp.waitForResponse(r => r.url().includes(`/api/admin/${SLUG}/live`), { timeout: 12000 }); await bp.waitForTimeout(200);
  const ev = await bp.$$eval('#events li', ls => ls.slice(0, 5).map(l => l.textContent));
  const avgs = await bp.$$eval('#avgs .kpi', ks => ks.map(k => k.dataset.k));
  rec(dev, 'live: last changes list the delivery, averages shown', ev.some(e => e.includes('Mesa 44') && e.includes('Entregue')) && avgs.join() === 'to_confirm,to_ready,to_deliver,to_answer', JSON.stringify({ ev, avgs }));
  // waiting colours come with words
  const w = await gp.evaluate(() => [...document.querySelectorAll('.wait.warn,.wait.late')].map(e => e.textContent));
  rec(dev, 'live: overdue items say so in words', w.every(t => /^(Atenção|Atrasado) · \d+ min$/.test(t)), JSON.stringify(w.slice(0, 3)));
  for (const [name, size] of [['iPad', { width: 820, height: 1180 }], ['phone', { width: 375, height: 812 }]]) {
    for (const p of [kp, gp, bp]) {
      await p.setViewportSize(size); await p.waitForTimeout(200);
      const ov = await p.evaluate(() => document.documentElement.scrollWidth - innerWidth);
      rec(dev, `live: no sideways scroll on ${new URL(p.url()).pathname} (${name})`, ov <= 1, `overflow=${ov}px`);
    }
  }
  // the old hub still works and links to both screens
  const hub = await open(`/staff/${SLUG}`);
  const links = await hub.$$eval('.ops-links a', as => as.map(a => a.getAttribute('href')));
  rec(dev, 'live: staff hub links Garçom and Cozinha', links.join() === `/staff/${SLUG}/garcom,/staff/${SLUG}/cozinha`, links.join());
  const dash = await open(`/admin/${SLUG}`);
  rec(dev, 'live: dashboard links to Ao vivo', !!(await dash.$(`a[href="/admin/${SLUG}/ao-vivo"]`)));
  rec(dev, 'live: no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
  for (const p of [kp, gp, bp, dp, hub, dash]) await p.close();
}

// 9. Security (HTTP only, once): roles per restaurant, signed table links and sessions,
// abuse limits. Accounts from tests/qa-users.sh. Works in private mode (MV_PRIVATE=1, the
// default) and public mode (wrangler dev --var MV_PRIVATE:0, then ONLY=security).
const STAFF = process.env.QA_STAFF_USER || 'qa-staff', STAFF_PASS = process.env.QA_STAFF_PASS;
const OWNER = process.env.QA_OWNER_USER || 'qa-owner', OWNER_PASS = process.env.QA_OWNER_PASS;
const OWNED = 'casa-oliva-a'; // qa-owner's restaurant; qa-staff is staff of SLUG
let testIp = 0;
const freshIp = () => `10.${(process.pid >> 8) & 255}.${process.pid & 255}.${++testIp}`;
async function http(method, path, { cookie, body, form, headers = {} } = {}) {
  const h = { origin: BASE, ...headers };
  if (cookie) h.cookie = cookie;
  let b = body;
  if (form) { b = new URLSearchParams(form).toString(); h['content-type'] = 'application/x-www-form-urlencoded'; }
  else if (body !== undefined && typeof body !== 'string') { b = JSON.stringify(body); h['content-type'] = 'text/plain;charset=UTF-8'; }
  const r = await fetch(BASE + path, { method, headers: h, body: b, redirect: 'manual' });
  return { status: r.status, text: await r.text(), headers: r.headers };
}
async function signin(user, pass) {
  const r = await http('POST', '/login', { form: { username: user, password: pass, next: '/' }, headers: { 'x-mv-test-ip': freshIp() } });
  const m = (r.headers.get('set-cookie') || '').match(/__Host-mv_session=([0-9a-f]{64})/);
  return m ? `__Host-mv_session=${m[1]}` : null;
}
const cfgOf = html => { const m = html.match(/<script id="cfg" type="application\/json">([^<]*)<\/script>/); return m ? JSON.parse(m[1]) : null; };
const hrefs = html => [...html.matchAll(/href="([^"]+)"/g)].map(m => m[1].replace(/&amp;/g, '&'));

async function security() {
  const D = 'http';
  const priv = (await http('GET', '/')).status === 303;
  rec(D, `security: running in ${priv ? 'private' : 'public'} mode`, true);

  // signed out
  const out = await http('GET', '/');
  if (priv) {
    rec(D, 'security: signed out, / goes to the login form', out.status === 303 && /^\/login/.test(out.headers.get('location') || ''), String(out.status));
  } else {
    const hs = hrefs(out.text);
    rec(D, 'security: public landing shows no staff/owner links', out.status === 200 && !hs.some(h => h.startsWith('/admin') || h.startsWith('/staff')) && !out.text.includes('id="demos"'),
      hs.filter(h => /^\/(admin|staff)/.test(h)).join(' '));
    rec(D, 'security: public landing demo link carries a table token', hs.some(h => /^\/m\/[^?]+\?mesa=7&k=[\w-]{16}&ver3d=1$/.test(h)), hs.filter(h => h.startsWith('/m/')).join(' '));
  }
  const so = [await http('GET', `/admin/${SLUG}`), await http('GET', `/api/staff/${SLUG}/feed`), await http('POST', `/api/admin/${SLUG}/reset`, { form: { confirm: SLUG } })];
  rec(D, 'security: signed out, admin page -> login, APIs -> 401', so[0].status === 303 && so[1].status === 401 && so[2].status === 401, so.map(r => r.status).join(','));

  // staff of SLUG
  const st = await signin(STAFF, STAFF_PASS);
  rec(D, `security: ${STAFF} can sign in`, !!st);
  if (st) {
    const get = p => http('GET', p, { cookie: st }).then(r => r.status);
    const own = [await get(`/staff/${SLUG}`), await get(`/api/staff/${SLUG}/feed`)];
    rec(D, 'security: staff opens its staff tablet and feed', own.every(s => s === 200), own.join(','));
    const adm = [await get(`/admin/${SLUG}`), await get(`/admin/${SLUG}/qr`), await get(`/admin/${SLUG}/whatsapp`), await get(`/api/admin/${SLUG}/report.json`), await get(`/admin/${SLUG}/qr/mesa-1.svg`),
      (await http('POST', `/api/admin/${SLUG}/reset`, { cookie: st, form: { confirm: SLUG } })).status,
      (await http('POST', `/admin/${SLUG}/settings`, { cookie: st, form: { ar_schedule: 'off' } })).status,
      (await http('POST', `/api/admin/${SLUG}/pos`, { cookie: st, body: 'comanda;data;mesa;item\n1;2026-11-01 12:00;1;x' })).status];
    rec(D, 'security: staff gets 403 on every owner page and API', adm.every(s => s === 403), adm.join(','));
    const other = [await get(`/staff/${OWNED}`), await get(`/api/staff/${OWNED}/feed`),
      (await http('POST', `/api/staff/${OWNED}/soldout`, { cookie: st, body: { d: 1, v: true } })).status,
      (await http('POST', `/api/staff/${OWNED}/ack`, { cookie: st, body: { kind: 'call', id: 'x' } })).status];
    rec(D, "security: staff gets 403 on another restaurant's staff pages and APIs", other.every(s => s === 403), other.join(','));
    const land = await http('GET', '/', { cookie: st });
    const hs = hrefs(land.text);
    rec(D, 'security: staff landing lists only its own staff link', land.status === 200 && hs.includes(`/staff/${SLUG}`) && !hs.some(h => h.startsWith('/admin')) && !hs.some(h => h.startsWith(`/staff/${OWNED}`)),
      hs.filter(h => /^\/(admin|staff)/.test(h)).join(' '));
    const forb = await http('GET', `/admin/${SLUG}`, { cookie: st });
    rec(D, 'security: forbidden owner page is a 403 page, not the dashboard', forb.status === 403 && forb.text.includes('Sem acesso') && !forb.text.includes('pos-file'));
  }

  // owner of OWNED
  const ow = await signin(OWNER, OWNER_PASS);
  rec(D, `security: ${OWNER} can sign in`, !!ow);
  if (ow) {
    const get = p => http('GET', p, { cookie: ow }).then(r => r.status);
    const mine = [await get(`/admin/${OWNED}`), await get(`/api/admin/${OWNED}/report.json`), await get(`/staff/${OWNED}`), await get(`/admin/${OWNED}/qr?de=1&ate=2`)];
    rec(D, 'security: owner opens its own dashboard, report, QR and staff page', mine.every(s => s === 200), mine.join(','));
    const theirs = [await get(`/admin/${SLUG}`), await get(`/api/admin/${SLUG}/report.json`), await get(`/api/staff/${SLUG}/feed`),
      (await http('POST', `/api/admin/${SLUG}/reset`, { cookie: ow, form: { confirm: SLUG } })).status,
      (await http('POST', `/admin/${SLUG}/settings`, { cookie: ow, form: { ar_schedule: 'off' } })).status,
      (await http('POST', `/api/admin/${SLUG}/pos`, { cookie: ow, body: 'comanda;data;mesa;item\n1;2026-11-01 12:00;1;x' })).status];
    rec(D, "security: owner of A gets 403 on restaurant B's pages and APIs", theirs.every(s => s === 403), theirs.join(','));
    const rs = [(await http('POST', `/api/admin/${OWNED}/reset`, { cookie: ow })).status,
      (await http('POST', `/api/admin/${OWNED}/reset`, { cookie: ow, form: { confirm: SLUG } })).status,
      (await http('POST', `/api/admin/${OWNED}/reset`, { cookie: ow, form: { confirm: OWNED } })).status];
    rec(D, 'security: reset needs confirm=<slug> (none 400, wrong 400, right 200)', rs[0] === 400 && rs[1] === 400 && rs[2] === 200, rs.join(','));
  }

  // signed table links and sessions (as the superadmin in private mode; as a diner in public mode)
  const su = priv ? await signin(USER, PASS) : null;
  const ck = su || undefined;
  const k7 = new URL(hrefs((await http('GET', '/', { cookie: ck })).text).find(h => h.startsWith(`/m/${SLUG}?mesa=7&k=`)) || '/', BASE).searchParams.get('k');
  rec(D, 'security: landing demo link carries the table-7 token', !!k7 && k7.length === 16, String(k7));
  const menu = cfgOf((await http('GET', `/m/${SLUG}?mesa=7&k=${k7}`, { cookie: ck })).text);
  const plain = cfgOf((await http('GET', `/m/${SLUG}?mesa=7`, { cookie: ck })).text);
  const wrongPage = await http('GET', `/m/${SLUG}?mesa=7&k=AAAAAAAAAAAAAAAA`, { cookie: ck });
  const wrong = cfgOf(wrongPage.text);
  rec(D, 'security: menu opens for browsing without a token, ordering/call only with it',
    menu && menu.k === k7 && menu.modeA && plain && plain.k === null && !plain.modeA && wrong && wrong.k === null && !wrongPage.text.includes('id="call"'),
    JSON.stringify({ k: menu && menu.k, plainK: plain && plain.k, plainA: plain && plain.modeA }));
  const dish = menu.dishes.find(d => !d.soldOut).id;
  const order = (extra) => http('POST', '/api/orders', { cookie: ck, body: { id: 'sec' + Date.now() + Math.random().toString(16).slice(2, 8), r: SLUG, s: menu.sid, t: 7, lines: [{ d: dish, q: 1 }], ...extra } });
  const os = [(await order({})).status, (await order({ k: 'AAAAAAAAAAAAAAAA' })).status, (await order({ k: k7, t: 8, s: undefined })).status, (await order({ k: k7, s: 'f'.repeat(32) + '_AAAAAAAAAAAAAAAA' })).status, (await order({ k: k7 })).status];
  rec(D, 'security: order without token 403, wrong token 403, token of another table 403, forged sid 403, QR token 200',
    os[0] === 403 && os[1] === 403 && os[2] === 403 && os[3] === 403 && os[4] === 200, os.join(','));
  const xk = await http('POST', '/api/orders', { cookie: ck, headers: { 'x-key': 'not-the-simulator-key-000' }, body: { id: 'secx' + Date.now(), r: SLUG, t: 7, lines: [{ d: dish, q: 1 }] } });
  rec(D, 'security: a wrong x-key does not bypass the table token', xk.status === 403, String(xk.status));
  const call = (k) => http('POST', '/api/call', { cookie: ck, body: { id: 'secc' + Date.now() + Math.random().toString(16).slice(2, 6), r: SLUG, t: 7, k } });
  const cs = [(await call(undefined)).status, (await call('AAAAAAAAAAAAAAAA')).status, (await call(k7)).status];
  rec(D, 'security: waiter call without/wrong token 403, with QR token 200', cs[0] === 403 && cs[1] === 403 && cs[2] === 200, cs.join(','));
  if (su) { // close the call again so the staff tablet stays clean
    const feed = JSON.parse((await http('GET', `/api/staff/${SLUG}/feed`, { cookie: ck })).text);
    for (const c of feed.calls.filter(c => c.t === 7)) await http('POST', `/api/staff/${SLUG}/ack`, { cookie: ck, body: { kind: 'call', id: c.id } });
  }
  const ev = (s, n = 1, t = 7) => http('POST', '/api/events', { cookie: ck, body: { s: { id: s, r: SLUG, t }, e: Array.from({ length: n }, (_, i) => ({ id: `sece${Date.now()}x${i}`, kind: 'dish_open', d: dish })) } });
  const es = [(await ev(menu.sid)).status, (await ev(menu.sid.split('_')[0])).status, (await ev(menu.sid.split('_')[0] + '_AAAAAAAAAAAAAAAA')).status, (await ev(menu.sid, 1, 8)).status];
  rec(D, 'security: events with the issued sid 200; unsigned, forged or moved sid 403', es[0] === 200 && es[1] === 403 && es[2] === 403 && es[3] === 403, es.join(','));
  const caps = [(await ev(menu.sid, 50)).status, (await ev(menu.sid, 51)).status,
    (await http('POST', '/api/events', { cookie: ck, body: JSON.stringify({ s: { id: menu.sid, r: SLUG, t: 7 }, e: [], pad: 'x'.repeat(40000) }) })).status];
  rec(D, 'security: 50 events 200, 51 events 400, oversized body 413', caps[0] === 200 && caps[1] === 400 && caps[2] === 413, caps.join(','));
  const cfgRaw = (await http('GET', `/m/${SLUG}?mesa=7&k=${k7}`, { cookie: ck })).text.match(/<script id="cfg" type="application\/json">([\s\S]*?)<\/script>/);
  rec(D, 'security: cfg JSON has no raw < or > (script-safe)', !!cfgRaw && !/[<>]/.test(cfgRaw[1]));

  // rate limits (Workers Rate Limiting; local wrangler simulates the binding)
  const ip = freshIp();
  let st429 = [];
  for (let i = 0; i < 62; i++) st429.push(await http('POST', '/api/call', { headers: { 'x-mv-test-ip': ip }, body: { id: 'rl' + i, r: SLUG, t: 7, k: 'AAAAAAAAAAAAAAAA' } }));
  const last = st429[st429.length - 1];
  rec(D, 'security: 62 waiter calls in a minute from one IP end in 429 + Retry-After', last.status === 429 && last.headers.get('retry-after') === '60' && st429[0].status !== 429,
    `${st429.filter(r => r.status === 429).length} x 429`);
  const lip = freshIp();
  const logins = [];
  let l429 = null;
  for (let i = 0; i < 11; i++) { l429 = await http('POST', '/login', { headers: { 'x-mv-test-ip': lip }, form: { username: STAFF, password: STAFF_PASS, next: '/' } }); logins.push(l429.status); }
  rec(D, 'security: 11th login in a minute from one IP gets 429', logins.slice(0, 10).every(s => s === 303) && logins[10] === 429, logins.join(','));
  // ...as the sign-in form with the reason, not a bare text line
  rec(D, 'security: the 429 login answer is the sign-in form with "Aguarde um minuto"', /text\/html/.test(l429.headers.get('content-type') || '') && /id="password"/.test(l429.text) && /Aguarde um minuto/.test(l429.text),
    (l429.headers.get('content-type') || '') + ' ' + l429.text.slice(0, 60));
}

/* ---------- accessibility: axe-core on every screen, light + dark, phone + desktop ----------
   Axe is injected with addScriptTag, so these contexts bypass the page CSP (only for the audit). */
async function a11yChecks() {
  const browser = await chromium.launch({ executablePath: exe, headless: true, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
  const pages = [['/', 'landing'], [`/m/${SLUG}?mesa=7&ver3d=1`, 'menu + sheet', true], [`/staff/${SLUG}`, 'staff'], [`/staff/${SLUG}/garcom`, 'garçom'],
    [`/staff/${SLUG}/cozinha`, 'cozinha'], [`/admin/${SLUG}/ao-vivo`, 'ao-vivo'], [`/admin/${SLUG}`, 'admin'], [`/admin/${SLUG}/qr?de=1&ate=4`, 'QR sheet'],
    [`/admin/${SLUG}/whatsapp`, 'whatsapp'], [`/admin/${SLUG}/vendas`, 'vendas'], [`/admin/${SLUG}-b/vendas`, 'vendas + fila'],
    [`/admin/${SLUG}/custos`, 'custos: pratos'], [`/admin/${SLUG}/custos?aba=ingredientes`, 'custos: ingredientes'],
    [`/admin/${SLUG}/custos?aba=estoque`, 'custos: estoque'], [`/admin/${SLUG}/custos/prato/5`, 'custos: ficha'], [`/admin/${SLUG}/impostos`, 'impostos'], ['/login', 'login', false, true]];
  let total = 0;
  for (const width of [390, 1280]) for (const theme of ['light', 'dark']) {
    const ctx = await browser.newContext({ viewport: { width, height: 844 }, locale: 'pt-BR', bypassCSP: true, baseURL: BASE, colorScheme: theme, reducedMotion: 'reduce' });
    await ctx.addInitScript(t => { try { localStorage.setItem('mv:theme', t); } catch { /* */ } }, theme);
    const page = await ctx.newPage();
    const out = await ctx.newPage(); // signed-out tab for /login (same theme)
    await login(page);
    for (const [path, name, sheet, anon] of pages) {
      const p = anon ? await (await browser.newContext({ viewport: { width, height: 844 }, locale: 'pt-BR', bypassCSP: true, baseURL: BASE, colorScheme: theme })).newPage() : page;
      if (anon) await p.addInitScript(t => { try { localStorage.setItem('mv:theme', t); } catch { /* */ } }, theme);
      await p.goto(path);
      await p.waitForTimeout(1200);
      if (sheet) { await p.locator('.dish [data-open]').first().click(); await p.waitForTimeout(500); }
      await p.addScriptTag({ path: AXE });
      const v = await p.evaluate(async () => (await axe.run(document, { resultTypes: ['violations'] })).violations
        .filter(v => v.impact === 'serious' || v.impact === 'critical')
        .map(v => ({ id: v.id, impact: v.impact, n: v.nodes.length, at: v.nodes.slice(0, 2).map(n => n.target.join(' ')) })));
      const n = v.reduce((a, x) => a + x.n, 0); total += n;
      rec('a11y', `axe: no serious/critical issues on ${name} (${width}px, ${theme})`, n === 0, v.map(x => `${x.impact} ${x.id} x${x.n} ${x.at.join(', ')}`).join(' | '));
      if (anon) await p.context().close();
    }
    await out.close(); await ctx.close();
  }
  console.log(`a11y: ${total} serious/critical axe nodes in total`);
  await browser.close();
}

/* ---------- UI polish: focus trap/return, touch targets, steady staff lists, CSP, copy ---------- */
async function polishChecks() {
  const dev = 'polish';
  const browser = await chromium.launch({ executablePath: exe, headless: true, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] });
  const errors = [];
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 860 }, locale: 'pt-BR', baseURL: BASE });
  const page = await ctx.newPage(); watchErrors(page, errors);
  await login(page);
  const menu = `/m/${SLUG}?mesa=7&k=${await tableK(page, 7)}&ver3d=1`;

  // CSP: no third-party script origins; model-viewer and the Draco decoder come from this site
  const res = await page.goto(menu);
  const csp = res.headers()['content-security-policy'] || '';
  rec(dev, 'csp: no googleapis / gstatic, script-src self + wasm', !/googleapis|gstatic/.test(csp) && /script-src 'self' 'wasm-unsafe-eval';/.test(csp), csp.slice(0, 120));
  const ext = [];
  page.on('request', r => { const u = new URL(r.url()); if (!['127.0.0.1', 'localhost'].includes(u.hostname) && !u.protocol.startsWith('data') && !u.protocol.startsWith('blob')) ext.push(r.url()); });
  const vendor = [];
  page.on('response', r => { if (r.url().includes('/static/vendor/')) vendor.push(r.url().split('/static/vendor/')[1] + ' ' + r.status()); });
  await page.locator('.chip3d').first().click();
  const loaded = await page.waitForFunction(() => document.querySelector('#viewer model-viewer')?.loaded, null, { timeout: 25000 }).then(() => true, () => false);
  const mv = await page.evaluate(() => { const m = document.querySelector('#viewer model-viewer');
    return m ? { ar: m.getAttribute('ar'), modes: m.getAttribute('ar-modes'), scale: m.getAttribute('ar-scale'), ios: (m.getAttribute('ios-src') || '').endsWith('.usdz'), draco: m.constructor.dracoDecoderLocation } : null; });
  rec(dev, 'csp: 3D loads from self-hosted model-viewer + Draco, AR attributes unchanged', loaded && ext.length === 0 && vendor.some(v => v.startsWith('model-viewer/4.0.0/model-viewer.min.js 200'))
    && vendor.some(v => v.startsWith('draco/1.5.6/draco_decoder.wasm 200')) && mv && mv.ar === '' && mv.modes === 'webxr scene-viewer quick-look' && mv.scale === 'fixed' && mv.ios && mv.draco === '/static/vendor/draco/1.5.6/',
    JSON.stringify({ loaded, ext: ext.slice(0, 2), vendor, mv }));
  // after loading, "turn it with your finger" is helper text, not a disabled button
  // (menu.js swaps it in right after model-viewer's load event: wait up to 3 s for it)
  await page.waitForFunction(() => !!document.querySelector('#sheet-actions p.helper') && !document.querySelector('#sheet-actions button[disabled]'), null, { timeout: 3000 }).catch(() => {});
  const hint = await page.evaluate(() => ({ p: !!document.querySelector('#sheet-actions p.helper'), dis: document.querySelectorAll('#sheet-actions button[disabled]').length }));
  rec(dev, 'copy: 3D rotate hint is plain helper text (no disabled button)', hint.p && hint.dis === 0, JSON.stringify(hint));
  await page.keyboard.press('Escape'); await page.waitForTimeout(300);

  // focus: open a dish with the keyboard, Tab stays in the sheet, Escape returns focus to the opener
  await page.goto(menu);
  const opener = page.locator('.dish .linkish').first();
  await opener.focus(); await page.keyboard.press('Enter'); await page.waitForTimeout(300);
  const f0 = await page.evaluate(() => document.activeElement.className);
  const n = await page.evaluate(() => document.querySelectorAll('#sheet button:not([disabled])').length);
  let inside = true;
  for (let i = 0; i < n + 3; i++) { await page.keyboard.press('Tab'); inside = inside && await page.evaluate(() => document.getElementById('sheet').contains(document.activeElement)); }
  await page.keyboard.press('Shift+Tab');
  inside = inside && await page.evaluate(() => document.getElementById('sheet').contains(document.activeElement));
  await page.keyboard.press('Escape'); await page.waitForTimeout(400);
  const back = await page.evaluate(() => ({ open: !document.getElementById('sheet').hidden, txt: document.activeElement.textContent.trim(), cls: document.activeElement.className }));
  const want = (await opener.textContent()).trim();
  rec(dev, 'focus: dish sheet takes focus, traps Tab, Escape returns focus to the dish', f0 === 'close' && inside && !back.open && back.cls === 'linkish' && back.txt === want, JSON.stringify({ f0, inside, ...back }));

  // cart: add, then open the cart at once: the toast must not cover Send; Escape returns to "Ver pedido"
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`/m/${SLUG}?mesa=7&k=${await tableK(page, 7)}`);
  await page.locator('.dish:not(.soldout) .photo').first().click();
  await page.locator('#sheet-actions .btn:not([data-3d])').last().click();
  await page.waitForTimeout(450);
  await page.locator('#cart-btn').focus(); await page.keyboard.press('Enter'); await page.waitForTimeout(250);
  const ov = await page.evaluate(() => { const t = document.getElementById('toast'), s = document.getElementById('send');
    const a = t.getBoundingClientRect(), b = s.getBoundingClientRect(), shown = getComputedStyle(t).opacity !== '0';
    return { shown, overlap: shown && !(a.bottom <= b.top || a.top >= b.bottom || a.right <= b.left || a.left >= b.right), toast: Math.round(a.top), send: Math.round(b.top) }; });
  rec(dev, 'toast: add-to-order message does not cover the cart\'s Send button', !ov.overlap, JSON.stringify(ov));
  let cin = true;
  for (let i = 0; i < 8; i++) { await page.keyboard.press('Tab'); cin = cin && await page.evaluate(() => document.getElementById('cart').contains(document.activeElement)); }
  await page.keyboard.press('Escape'); await page.waitForTimeout(400);
  const cb = await page.evaluate(() => document.activeElement && document.activeElement.id);
  rec(dev, 'focus: cart traps Tab and Escape returns focus to "Ver pedido"', cin && cb === 'cart-btn', JSON.stringify({ cin, cb }));
  // empty the cart again (sessionStorage) so later checks start clean
  await page.evaluate(() => { for (const k of Object.keys(sessionStorage)) if (k.startsWith('mv_cart_')) sessionStorage.removeItem(k); });

  // touch targets (>= 44 px) on a 390 px phone
  const tt = async (path, sel, setup) => {
    await page.goto(path); if (setup) await setup();
    return page.$$eval(sel, es => es.filter(e => e.getClientRects().length).map(e => { const r = e.getBoundingClientRect(); return Math.round(Math.min(r.width, r.height)); }));
  };
  const targets = [
    [menu, '.chips a', 'category chips'], [menu, '.chip3d', 'card "Ver em 3D" chip'], [menu, '.title-row .linkish', 'dish-name buttons'],
    [`/staff/${SLUG}`, '#soldout .check', 'sold-out rows'], [`/staff/${SLUG}`, '.logout .chip', '"Sair"'],
    [`/admin/${SLUG}`, '.range .chip', 'admin range chips'], [`/admin/${SLUG}/qr?de=1&ate=2`, '.qc-dl', '"Baixar SVG"'],
  ];
  for (const [path, sel, label] of targets) {
    const sizes = await tt(path, sel);
    rec(dev, `touch: ${label} are at least 44 px`, sizes.length > 0 && Math.min(...sizes) >= 44, `min=${Math.min(...sizes)} n=${sizes.length}`);
  }
  // the whole sold-out row toggles (tap the dish name, not the box); put it back afterwards
  await page.goto(`/staff/${SLUG}`);
  const row = page.locator('#soldout .check').last();
  const was = await row.locator('input').isChecked();
  const posted = page.waitForResponse(r => r.url().includes('/soldout'));
  await row.locator('.so-name').click(); await posted;
  const now = await row.locator('input').isChecked(), cls = await row.getAttribute('class');
  const posted2 = page.waitForResponse(r => r.url().includes('/soldout'));
  await row.locator('.so-name').click(); await posted2;
  rec(dev, 'touch: tapping a dish row toggles sold out', now === !was && cls.includes('on') === now && (await row.locator('input').isChecked()) === was, JSON.stringify({ was, now, cls }));

  // 375 px menu header: a 16-character restaurant name shows in full next to the table pill
  await page.setViewportSize({ width: 375, height: 812 });
  await page.goto(menu);
  const hdr = await page.evaluate(() => {
    const s = document.querySelector('.top .brand span'); s.textContent = 'Cantina do Porto';
    const r = s.getBoundingClientRect(), pill = document.querySelector('.top .pill').getBoundingClientRect();
    return { full: s.scrollWidth <= s.clientWidth + 1, gap: Math.round(pill.left - r.right), overflow: document.documentElement.scrollWidth - innerWidth };
  });
  rec(dev, 'header: 16-character name fits at 375 px (signed in, with back link)', hdr.full && hdr.gap >= 0 && hdr.overflow <= 1, JSON.stringify(hdr));

  // one h1 per page; clock and dates ready in the HTML
  await page.setViewportSize({ width: 1280, height: 860 });
  for (const p of ['/', menu, '/creditos', `/staff/${SLUG}`, `/staff/${SLUG}/garcom`, `/staff/${SLUG}/cozinha`, `/admin/${SLUG}`, `/admin/${SLUG}/ao-vivo`, `/admin/${SLUG}/qr?de=1&ate=2`, `/admin/${SLUG}/whatsapp`]) {
    await page.goto(p);
    const h = await page.$$eval('h1', hs => hs.map(h => h.textContent.trim()));
    rec(dev, `headings: exactly one h1 on ${p}`, h.length === 1, JSON.stringify(h));
  }
  for (const p of [`/staff/${SLUG}`, `/staff/${SLUG}/garcom`, `/admin/${SLUG}/ao-vivo`]) {
    const html = await page.evaluate(async u => (await fetch(u)).text(), p);
    rec(dev, `clock: server renders the time on ${p}`, /id="clock">\d\d:\d\d</.test(html), (html.match(/id="clock">[^<]*</) || ['none'])[0]);
  }
  await page.goto(`/admin/${SLUG}`);
  const dates = await page.textContent('main .muted');
  rec(dev, 'copy: dashboard dates read DD/MM/AAAA', /^\d{2}\/\d{2}\/\d{4} a \d{2}\/\d{2}\/\d{4} · /.test(dates.trim()), dates.trim().slice(0, 40));
  await page.goto(`/admin/${SLUG}/qr?de=1&ate=2`);
  const qrCopy = await page.textContent('.qr-tools');
  rec(dev, 'copy: QR sheet does not ask to fold a one-sided card', !/dobre ao meio/.test(qrCopy) && /recorte/.test(qrCopy), qrCopy.trim().slice(0, 90));

  // staff screens: the first poll does not shift the page; unchanged rows keep their node and place
  await cleanTables(page, [45, 46]);
  for (const t of [45, 46]) { const k = await tableK(page, t); await page.evaluate(async ({ slug, t, k }) => fetch('/api/call', { method: 'POST', headers: { 'content-type': 'text/plain;charset=UTF-8' },
    body: JSON.stringify({ id: Math.random().toString(16).slice(2) + Date.now().toString(16), r: slug, t, k }) }), { slug: SLUG, t, k }); }
  for (const [path, sel] of [[`/staff/${SLUG}`, '#feed li[data-t="45"] button'], [`/staff/${SLUG}/garcom`, '.tcard[data-t="45"] button']]) {
    const sp = await ctx.newPage(); watchErrors(sp, errors);
    await sp.setViewportSize({ width: 820, height: 1180 });
    await sp.addInitScript(() => { window.__cls = 0; try { new PerformanceObserver(l => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__cls += e.value; }).observe({ type: 'layout-shift', buffered: true }); } catch { /* */ } });
    await sp.goto(path);
    await sp.waitForSelector(sel, { timeout: 8000 });
    const snap = () => sp.$$eval(sel.split(' button')[0] + ' button, ' + (path.endsWith('garcom') ? '.tcard button' : '#feed button'), bs => bs.map(b => { const r = b.getBoundingClientRect(); return `${b.textContent}@${Math.round(r.x)},${Math.round(r.y)}`; }).join(' '));
    await sp.evaluate(s => { document.querySelectorAll(s).forEach(b => { b.__mark = 1; }); }, path.endsWith('garcom') ? '.tcard button' : '#feed button');
    const a = await snap();
    await sp.waitForResponse(r => r.url().includes('/feed'), { timeout: 8000 }); await sp.waitForTimeout(300);
    await sp.waitForResponse(r => r.url().includes('/feed'), { timeout: 8000 }); await sp.waitForTimeout(300);
    const b = await snap();
    const kept = await sp.evaluate(s => [...document.querySelectorAll(s)].every(b => b.__mark === 1), path.endsWith('garcom') ? '.tcard button' : '#feed button');
    const cls = await sp.evaluate(() => Math.round(window.__cls * 1000) / 1000);
    rec(dev, `staff: buttons keep their node and position between polls on ${path}`, a === b && kept && a.length > 0, kept ? '' : 'nodes rebuilt');
    rec(dev, `staff: layout shift under 0.1 on ${path}`, cls < 0.1, `CLS=${cls}`);
    await sp.close();
  }
  await cleanTables(page, [45, 46]);
  rec(dev, 'no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
  await browser.close();
}

/* ---------- release QA: bugs found by using the product by hand, locked here ---------- */
async function qaChecks() {
  const dev = 'qa';
  const browser = await chromium.launch({ executablePath: exe, headless: true, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] });
  const errors = [];
  const ctx = await browser.newContext({ ...devices['iPhone 13'], locale: 'pt-BR', baseURL: BASE });
  const page = await ctx.newPage(); watchErrors(page, errors);
  await login(page);
  const k7 = await tableK(page, 7), k47 = await tableK(page, 47);

  // signed out (private mode): a table's QR link keeps its table and token through the login wall
  const out = await browser.newContext({ ...devices['iPhone 13'], locale: 'pt-BR', baseURL: BASE });
  const op = await out.newPage();
  await op.goto(`/m/${SLUG}?mesa=7&k=${k7}`);
  const wall = new URL(op.url());
  await op.fill('#username', USER); await op.fill('#password', PASS);
  await Promise.all([op.waitForURL(u => u.pathname.startsWith('/m/')), op.click('button[type=submit]')]);
  const back = new URL(op.url());
  const tbl = await op.evaluate(() => ({ pill: (document.querySelector('.top .pill') || {}).textContent, call: !!document.getElementById('call') }));
  rec(dev, 'login wall: a table QR link comes back with its table and token after signing in',
    wall.pathname === '/login' && back.searchParams.get('mesa') === '7' && back.searchParams.get('k') === k7 && tbl.pill === 'Mesa 7' && tbl.call,
    JSON.stringify({ wall: wall.pathname + wall.search, back: back.pathname + back.search.replace(k7, 'K'), ...tbl }));

  // a page that does not exist: an HTML page with a way out (API answers stay plain text)
  const nf = [];
  for (const [path, h1] of [['/m/nao-existe?mesa=3', 'Cardápio não encontrado'], ['/nada-por-aqui', 'Página não encontrada'], [`/admin/nao-existe`, 'Página não encontrada']]) {
    const r = await op.goto(path);
    nf.push({ path, st: r.status(), html: /text\/html/.test(r.headers()['content-type'] || ''), h1: await op.textContent('h1').catch(() => null), want: h1 });
  }
  const api404 = await op.evaluate(async () => { const r = await fetch('/api/nada'); return { st: r.status, type: r.headers.get('content-type') }; });
  rec(dev, 'not found: wrong links get an HTML page with a heading (API stays plain text)',
    nf.every(x => x.st === 404 && x.html && x.h1 === x.want) && api404.st === 404 && /text\/plain/.test(api404.type), JSON.stringify({ nf, api404 }));
  await out.close();

  // "Peça por aqui" only where this page can send an order (a signed table link)
  const foot = async path => { await page.goto(path); return page.textContent('.foot-note p'); };
  const fSigned = await foot(`/m/${SLUG}?mesa=7&k=${k7}`), fUnsigned = await foot(`/m/${SLUG}?mesa=5`);
  rec(dev, 'copy: "Peça por aqui" only on a signed table link (an unsigned one cannot order)',
    /Peça por aqui/.test(fSigned) && !/Peça por aqui/.test(fUnsigned) && /com o garçom/.test(fUnsigned), JSON.stringify({ fSigned, fUnsigned }));

  // cart: at most 20 of one dish (the order API refuses more, which used to read "Sem conexão");
  // the keyboard stays on "+" while the list is rebuilt
  await cleanTables(page, [47]);
  const menu47 = `/m/${SLUG}?mesa=47&k=${k47}`;
  await page.goto(menu47);
  await page.evaluate(() => sessionStorage.clear());
  await page.reload();
  const [x, y] = await page.$$eval('.dish:not(.soldout)', ls => ls.slice(0, 2).map(l => l.dataset.id));
  const add = async id => { await page.locator(`.dish[data-id="${id}"] .photo`).click(); await page.locator('#sheet-actions .btn:not([data-3d])').last().click(); await page.waitForTimeout(350); };
  await add(x);
  await page.click('#cart-btn');
  await page.locator('#cart-lines button[data-d="1"]').focus();
  await page.keyboard.press('Enter');
  const kbd = await page.evaluate(() => { const a = document.activeElement; return a && a.getAttribute('data-d') === '1' && a.closest('li') && a.closest('li').querySelector('b').textContent; });
  for (let i = 0; i < 24; i++) { await page.keyboard.press('Enter'); await page.waitForTimeout(40); }
  const cap = await page.evaluate(() => ({ q: document.querySelector('#cart-lines b').textContent, plusOff: document.querySelector('#cart-lines button[data-d="1"]').getAttribute('aria-disabled'),
    onPlus: document.activeElement && document.activeElement.getAttribute('data-d') }));
  rec(dev, 'cart: "+" stops at 20 of a dish and keeps the keyboard on "+"', kbd === '2' && cap.q === '20' && cap.plusOff === 'true' && cap.onPlus === '1', JSON.stringify({ kbd, ...cap }));
  const sent20 = page.waitForResponse(r => r.url().includes('/api/orders'));
  await page.click('#send');
  const s20 = (await sent20).status();
  await page.waitForTimeout(300);
  rec(dev, 'cart: an order of 20 of one dish goes through', s20 === 200, `status ${s20}`);
  await cleanTables(page, [47]);

  // a dish sold out between "Adicionar" and "Enviar": it leaves the cart and its card is marked,
  // so the next Send goes through with the rest; after a reload it is not in the cart either
  const so = (d, v) => page.evaluate(async ({ slug, d, v }) => (await fetch(`/api/staff/${slug}/soldout`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ d: +d, v }) })).status, { slug: SLUG, d, v });
  await page.goto(menu47);
  await add(x); await add(y);
  await so(x, true);
  await page.click('#cart-btn');
  const r409 = page.waitForResponse(r => r.url().includes('/api/orders'));
  await page.click('#send');
  const st409 = (await r409).status();
  await page.waitForTimeout(300);
  const after = await page.evaluate(id => ({ lines: [...document.querySelectorAll('#cart-lines li')].map(l => l.getAttribute('data-id')), toast: document.getElementById('toast').textContent,
    card: document.querySelector(`.dish[data-id="${id}"]`).className, tag: !!document.querySelector(`.dish[data-id="${id}"] .soldout-tag`) }), x);
  const okSend = page.waitForResponse(r => r.url().includes('/api/orders'));
  await page.click('#send');
  const st2 = (await okSend).status();
  await page.waitForTimeout(300);
  errors.splice(0, errors.length, ...errors.filter(e => !/409/.test(e))); // the 409 is the point of this check
  rec(dev, 'cart: a dish sold out before Send leaves the cart, its card says so, the rest is sent',
    st409 === 409 && /esgotar/.test(after.toast) && after.lines.join() === String(y) && /soldout/.test(after.card) && after.tag && st2 === 200, JSON.stringify({ st409, ...after, st2 }));
  await page.evaluate(({ k, x }) => sessionStorage.setItem(k, JSON.stringify({ [x]: 2 })), { k: `mv_cart_${SLUG}_47`, x });
  await page.reload();
  const kept = await page.evaluate(() => ({ hidden: document.getElementById('cart-btn').hidden, lines: document.querySelectorAll('#cart-lines li').length }));
  rec(dev, 'cart: after a reload a sold-out dish is not in the cart', kept.hidden && kept.lines === 0, JSON.stringify(kept));
  await so(x, false);
  await cleanTables(page, [47]);
  await page.evaluate(() => sessionStorage.clear());

  // staff hub (tablet): mode C reads "1 item", stops at 20 of a dish, shows sold-out dishes; tab title
  await page.setViewportSize({ width: 820, height: 1180 });
  await page.goto(`/staff/${SLUG}`);
  if (await page.locator('#tapgrid').count()) {
    await page.locator('#tables button').nth(4).click();
    const tb = page.locator('#tapgrid button').first();
    await tb.click();
    const one = await page.textContent('#tapsum');
    for (let i = 0; i < 24; i++) await tb.click();
    const capC = await tb.textContent();
    const lastId = await page.locator('#tapgrid button').last().getAttribute('id');
    await so(lastId.slice(4), true);
    const shows = await page.waitForFunction(id => /Esgotado/.test(document.getElementById(id).textContent), lastId, { timeout: 12000 }).then(() => true, () => false);
    await so(lastId.slice(4), false);
    rec(dev, 'staff: mode C says "1 item", stops at 20 of a dish and marks sold-out dishes', /· 1 item ·/.test(one) && /^20× /.test(capC) && shows, JSON.stringify({ one, capC, shows }));
  }
  await page.waitForFunction(() => /Equipe$/.test(document.title), null, { timeout: 8000 }).catch(() => {});
  rec(dev, 'staff: the hub tab is titled "Equipe" (not "Garçom", the waiter screen)', /Equipe$/.test(await page.title()), await page.title());

  // landing on a slow phone network: the coverflow's first layout is not a layout shift
  const lc = await browser.newContext({ ...devices['Pixel 7'], locale: 'pt-BR', baseURL: BASE, storageState: await ctx.storageState() }); // signed in (no extra login: 10/min)
  const lp = await lc.newPage();
  const cdp = await lc.newCDPSession(lp);
  await cdp.send('Network.enable');
  await cdp.send('Network.emulateNetworkConditions', { offline: false, latency: 562, downloadThroughput: 180000, uploadThroughput: 84000 }); // "Fast 3G"
  await cdp.send('Network.setCacheDisabled', { cacheDisabled: true });
  await lp.addInitScript(() => { window.__cls = 0; try { new PerformanceObserver(l => { for (const e of l.getEntries()) if (!e.hadRecentInput) window.__cls += e.value; }).observe({ type: 'layout-shift', buffered: true }); } catch { /* */ } });
  await lp.goto('/', { timeout: 60000 });
  await lp.waitForTimeout(3500);
  const lcls = await lp.evaluate(() => Math.round(window.__cls * 1000) / 1000);
  rec(dev, 'perf: landing layout shift under 0.1 on a phone on Fast 3G', lcls < 0.1, `CLS=${lcls}`);
  await lc.close();

  rec(dev, 'no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
  await browser.close();
}

function innerWidthFor(dev) { return dev === 'desktop' ? 3 : 1; }
const devs = { desktop: { viewport: { width: 1280, height: 800 } }, iphone: devices['iPhone 13'], android: devices['Pixel 7'] };
for (const [n, o] of Object.entries(devs)) {
  if (process.env.DEV && !process.env.DEV.split(',').includes(n)) continue;
  try { await run(n, o); } catch (e) { rec(n, 'run crashed', false, e.message.split('\n')[0]); }
}
if (!only || only.some(o => 'security'.includes(o))) {
  try { await security(); } catch (e) { rec('http', 'security crashed', false, e.message.split('\n')[0]); }
}
if (!only || only.some(o => 'polish'.includes(o))) {
  try { await polishChecks(); } catch (e) { rec('polish', 'run crashed', false, e.message.split('\n')[0]); }
}
if (!only || only.some(o => 'qa'.includes(o))) {
  try { await qaChecks(); } catch (e) { rec('qa', 'run crashed', false, e.message.split('\n')[0]); }
}
if (!only || only.some(o => 'a11y'.includes(o))) {
  try { await a11yChecks(); } catch (e) { rec('a11y', 'run crashed', false, e.message.split('\n')[0]); }
}
const fails = results.filter(r => !r.ok);
console.log(`\n${results.length - fails.length}/${results.length} passed`);
process.exit(fails.length ? 1 : 0);
