// Screenshots of the owner's Vendas page into docs/screens/ (local server only: it resets the
// casa-oliva-b twin, imports a till CSV and types two till closes).
//   BASE=http://127.0.0.1:8796 QA_USER=... QA_PASS=... node tools/e2e/vendas-shots.mjs
//   vendas-ipad.png / vendas-phone.png     the whole page (iPad 820x1180, phone 390)
//   vendas-fila-ipad.png / -phone.png      the unmapped-items queue ("Associar")
import { chromium } from 'playwright-core';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const BASE = process.env.BASE || 'http://127.0.0.1:8796';
const SLUG = process.env.SLUG || 'casa-oliva-b';
const OUT = process.env.OUT || path.join(path.dirname(fileURLToPath(import.meta.url)), '../../docs/screens');
const exe = process.env.CHROME ||
  `${os.homedir()}/Library/Caches/ms-playwright/chromium-1217/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing`;

const brt = new Date(Date.now() - 3 * 3600e3);
const day = n => { const d = new Date(brt.getTime() - n * 864e5); return d; };
const dmy = d => `${String(d.getUTCDate()).padStart(2, '0')}/${String(d.getUTCMonth() + 1).padStart(2, '0')}/${d.getUTCFullYear()}`;
// a small till export: a few days, dine-in, counter and iFood, and items the menu does not know
const items = [['Risoto de funghi', '89,90'], ['Picanha na chapa', '169,00'], ['Pudim de leite', '24,00'], ['Polvo grelhado', '139,00'],
  ['CERV HEINEK 600', '18,50'], ['PORC FRITAS', '32,00'], ['Café espresso', '8,00'], ['AGUA S/ GAS 500', '7,00'], ['Limonada siciliana', '16,00']];
let rows = [], n = 100;
for (let k = 1; k <= 6; k++) {
  const d = dmy(day(k));
  for (let t = 1; t <= 9; t++) {
    n++;
    const ch = t === 8 ? 'Balcão' : t === 9 ? 'iFood' : 'Salão';
    for (let i = 0; i < 3; i++) {
      const [name, price] = items[(t * 3 + i + k) % items.length];
      rows.push([n, d, t % 2 ? '12:30' : '20:15', ch === 'Salão' ? t : '', name, 1 + ((t + i) % 2), price, ch].join(';'));
    }
  }
}
const csv = 'Nº Comanda;Data;Hora;Mesa;Produto;Qtde;Vl. Unitário;Canal\n' + rows.join('\n') + '\n';

const b = await chromium.launch({ executablePath: exe });
for (const [name, vp] of [['ipad', { width: 820, height: 1180 }], ['phone', { width: 390, height: 844 }]]) {
  const ctx = await b.newContext({ viewport: vp, deviceScaleFactor: 2, locale: 'pt-BR', baseURL: BASE, isMobile: name === 'phone', hasTouch: name === 'phone' });
  const p = await ctx.newPage();
  await p.goto('/login'); await p.fill('#username', process.env.QA_USER); await p.fill('#password', process.env.QA_PASS);
  await Promise.all([p.waitForURL(u => !u.pathname.startsWith('/login')), p.click('button[type=submit]')]);
  if (name === 'ipad') {
    await p.evaluate(async ({ slug, csv }) => {
      await fetch(`/api/admin/${slug}/reset`, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: `confirm=${slug}` });
      await fetch(`/api/admin/${slug}/pos?src=B&name=vendas-novembro.csv`, { method: 'POST', headers: { 'content-type': 'text/csv' }, body: csv });
    }, { slug: SLUG, csv });
    await p.goto(`/admin/${SLUG}/vendas`);
    // two till closes: one that matches, one with a gap
    for (const [k, f] of [[1, 1], [2, 1.045]]) {
      const id = `d-${day(k).toISOString().slice(0, 10)}`;
      const row = p.locator(`#${id}`);
      if (!(await row.count())) continue;
      const mv = Number((await row.locator('td[data-l="Mesa Viva"]').innerText()).replace(/[^\d,]/g, '').replace(',', '.'));
      await row.locator('input[name=total]').fill((mv * f).toFixed(2).replace('.', ','));
      await Promise.all([p.waitForURL(/ok=fechamento/), row.locator('button').click()]);
    }
  }
  await p.goto(`/admin/${SLUG}/vendas`);
  await p.waitForTimeout(400);
  await p.screenshot({ path: path.join(OUT, `vendas-${name}.png`), fullPage: true });
  await p.locator('#fila').screenshot({ path: path.join(OUT, `vendas-fila-${name}.png`) });
  console.log('saved', `vendas-${name}.png`, `vendas-fila-${name}.png`);
  await ctx.close();
}
await b.close();
