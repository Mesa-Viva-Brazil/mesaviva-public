// Recipe costing checks (Type D 4.2: fichas técnicas, ingredient prices, stock variance), run once by
// check.mjs in the desktop context after the ledger checks. Needs MV_DEV=1 (x-d1-rows-read header,
// report.json?fresh=1, POST /api/admin/<slug>/custos/limpar). Mutations happen on the casa-oliva-c
// twin (wiped before and after); the demo restaurant is only read.

const brtNow = () => new Date(Date.now() - 3 * 3600e3); // Brasília is UTC-3: read with the UTC getters
const ddmmyyyy = d => `${String(d.getUTCDate()).padStart(2, '0')}/${String(d.getUTCMonth() + 1).padStart(2, '0')}/${d.getUTCFullYear()}`;
const isoDay = d => d.toISOString().slice(0, 10);
const ago = n => new Date(brtNow().getTime() - n * 864e5);
const near = (a, b, eps = 0.01) => typeof a === 'number' && Math.abs(a - b) <= eps;

// Menu-engineering quadrants as analytics.rs computes them (within category; popularity line at 70%
// of the average; contribution margin = price − real cost for complete fichas, else price × margin_pct).
export function quadrants(report, costs, useCost = true) {
  const byId = Object.fromEntries(costs.dishes.map(d => [d.id, d]));
  const out = {};
  const cats = [...new Set(report.dishes.map(d => d.category))];
  for (const cat of cats) {
    const ds = report.dishes.filter(d => d.category === cat);
    const cm = ds.map(d => { const c = byId[d.id]; return useCost && c.complete ? c.price_cents - c.cost_cents : c.price_cents * c.margin_pct / 100; });
    const qAvg = ds.reduce((a, d) => a + d.qty_sold, 0) / ds.length, cmAvg = cm.reduce((a, x) => a + x, 0) / ds.length;
    ds.forEach((d, i) => {
      const pop = d.qty_sold >= 0.7 * qAvg, prof = cm[i] >= cmAvg;
      out[d.id] = pop && prof ? 'Estrela' : pop ? 'Burro de carga' : prof ? 'Quebra-cabeça' : 'Cão';
    });
  }
  return out;
}

export async function custosChecks(dev, ctx, errors, { rec, watchErrors, SLUG }) {
  const p = await ctx.newPage(); watchErrors(p, errors);
  await p.goto(`/admin/${SLUG}`);
  errors.length = 0;
  const api = (url, opts = {}) => p.evaluate(async ({ url, opts }) => {
    const r = await fetch(url, opts);
    let body = await r.text(); try { body = JSON.parse(body); } catch {}
    return { status: r.status, rows: Number(r.headers.get('x-d1-rows-read')), body };
  }, { url, opts });
  const R = `${SLUG}-c`, base = `/admin/${R}/custos`;
  const wipe = async () => {
    await api(`/api/admin/${R}/custos/limpar`, { method: 'POST' });
    await api(`/api/admin/${R}/reset`, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: `confirm=${R}` });
  };
  const costs = slug => api(`/api/admin/${slug}/custos`).then(r => r.body);
  const report = (slug, days = 28) => api(`/api/admin/${slug}/report.json?fresh=1&days=${days}`).then(r => r.body);
  const dishOf = (c, name) => c.dishes.find(d => d.name === name);
  await wipe();

  // 1. bulk paste of a price list: packs become prices per kg / l / un; bad lines are reported
  const list = 'Nome;Unidade;Preço\nPicanha teste;kg;80,00\nAzeite teste;garrafa 500 ml;30,00\nOvo teste;dúzia;12,00\nSal teste;1 kg;4,00\nlinha ruim\n';
  const pv = await api(`/api/admin/${R}/custos/precos?preview=1`, { method: 'POST', headers: { 'content-type': 'text/plain' }, body: list });
  const st = (pv.body.rows || []).map(r => `${r.status}:${r.price_cents}`);
  rec(dev, 'custos: price list preview reads packs (500 ml, dúzia) and flags bad lines, saves nothing',
    pv.status === 200 && st.join() === 'cabecalho:0,novo:8000,novo:6000,novo:100,novo:400,erro:0' && pv.body.salvos === 0 && (await costs(R)).dishes.every(d => !d.has_recipe),
    JSON.stringify(st));
  await p.goto(`${base}?aba=ingredientes`);
  await p.fill('#lista-txt', list);
  await p.click('#lista-conferir');
  await p.waitForSelector('.c-prev li');
  const prevN = await p.locator('.c-prev li').count();
  await Promise.all([p.waitForURL(/erro=/), p.locator('#lista-form button[type=submit]').click()]);
  const msg = await p.locator('p.c-err').innerText();
  const price = async name => (await p.locator('tr', { has: p.locator(`a:text-is("${name}")`) }).locator('td[data-l="Preço atual"]').innerText()).split('\n')[0];
  const prices = [await price('Picanha teste'), await price('Azeite teste'), await price('Ovo teste'), await price('Sal teste')];
  rec(dev, 'custos: bulk paste saves the good lines and says which did not enter',
    prevN === 6 && /4 preço\(s\) salvos/.test(msg) && /linha 6/.test(msg) && prices.join('|') === 'R$ 80,00/kg|R$ 60,00/l|R$ 1,00/un|R$ 4,00/kg',
    JSON.stringify({ prevN, msg, prices }));
  errors.length = 0;
  const jump = await api(`/api/admin/${R}/custos/precos?preview=1`, { method: 'POST', headers: { 'content-type': 'text/plain' }, body: 'Picanha teste;kg;120,00' });
  rec(dev, 'custos: a price 50% above the current one is flagged to check the unit', jump.body.rows?.[0]?.status === 'atualiza' && /subiu 50,0%: confira/.test(jump.body.rows[0].msg), JSON.stringify(jump.body.rows));

  // 2. ficha editor: "Sem ficha" -> Montar ficha; a unit mismatch is refused; live and saved cost agree
  await p.goto(`${base}?aba=pratos`);
  const row = p.locator('tr', { has: p.locator('strong:text-is("Picanha na chapa")') });
  const noneBefore = await row.locator('.c-none').innerText();
  await Promise.all([p.waitForURL(/\/prato\/\d+$/), row.locator('a.btn').click()]);
  const dishUrl = p.url();
  const fill = async (i, ing, qty, un, w = '') => {
    const l = p.locator('#c-lines [data-line]').nth(i);
    await l.locator('[name=ing]').fill(ing); await l.locator('[name=qty]').fill(qty);
    await l.locator('[name=un]').selectOption(un); await l.locator('[name=w]').fill(w);
  };
  await p.fill('[name=porcoes]', '2'); await p.fill('[name=perda]', '10');
  await fill(0, 'Picanha teste', '400', 'g'); await fill(1, 'Azeite teste', '20', 'kg'); await fill(2, 'Ovo teste', '2', 'un', '10'); await fill(3, 'Farofa teste', '50', 'g');
  await Promise.all([p.waitForLoadState('load'), p.locator('button[value=lista]').click()]);
  const refused = await p.locator('div.c-err').innerText().catch(() => '');
  const after1 = await costs(R);
  await fill(1, 'Azeite teste', '20', 'ml');
  const live = await p.locator('[data-sum=portion]').innerText();
  await Promise.all([p.waitForURL(/ok=ficha/), p.locator('button[value=lista]').click()]);
  const c2 = dishOf(await costs(R), 'Picanha na chapa');
  const listed = await p.locator('tr', { has: p.locator('strong:text-is("Picanha na chapa")') }).locator('td[data-l="Custo da porção"]').innerText();
  // (400 g × R$ 80/kg + 20 ml × R$ 60/l + 2 ovos ÷ 0,9 × R$ 1 + farofa sem preço) ÷ (2 porções × 0,9) = R$ 19,68
  rec(dev, 'custos: ficha editor flow (sem ficha -> montar, unit mismatch refused, live = saved cost)',
    /Sem ficha/.test(noneBefore) && /Azeite teste está cadastrado em litros/.test(refused) && !dishOf(after1, 'Picanha na chapa').has_recipe &&
    live === 'R$ 19,68' && near(c2.cost_cents, (3200 + 120 + 200 / 0.9) / 1.8) && c2.has_recipe && !c2.complete && listed === 'R$ 19,68',
    JSON.stringify({ noneBefore, refused: refused.slice(0, 80), live, cost: c2.cost_cents, listed }));

  // 3. hand-computed dish: price the new ingredient, Picanha teste aproveitamento 80%
  const editIng = async (name, field, value) => {
    await p.goto(`${base}?aba=ingredientes`);
    await Promise.all([p.waitForURL(/editar=/), p.locator(`a:text-is("${name}")`).click()]);
    await p.fill(`#editar [name=${field}]`, value);
    await Promise.all([p.waitForURL(/ok=ingrediente/), p.locator('#editar button[type=submit]').first().click()]);
  };
  await editIng('Farofa teste', 'preco', '20,00');
  await editIng('Picanha teste', 'aproveitamento', '80');
  const c3 = dishOf(await costs(R), 'Picanha na chapa');
  await p.goto(dishUrl);
  const ed3 = await p.locator('[data-sum=portion]').innerText(), pct3 = await p.locator('[data-sum=pct]').innerText();
  // 0,4 ÷ 0,8 × 8000 + 0,02 × 6000 + 2 ÷ 0,9 × 100 + 0,05 × 2000 = 4442,22 ¢; ÷ 1,8 = R$ 24,68; ÷ R$ 118 = 20,9%
  const want3 = (4000 + 120 + 200 / 0.9 + 100) / 1.8;
  rec(dev, 'custos: costing math matches a hand-computed dish (yield, waste, portions, prep loss)',
    c3.complete && near(c3.cost_cents, want3) && near(c3.food_cost_pct, want3 / 118, 1e-6) && ed3 === 'R$ 24,68' && /20,9%/.test(pct3),
    JSON.stringify({ cost: c3.cost_cents, want: want3, ed3, pct3 }));

  // 4. a price change updates the CMV (inline price form)
  await p.goto(`${base}?aba=ingredientes`);
  const prow = p.locator('tr', { has: p.locator('a:text-is("Picanha teste")') });
  await prow.locator('input[name=preco]').fill('100,00');
  await Promise.all([p.waitForURL(/ok=preco/), prow.locator('button').click()]);
  const c4 = dishOf(await costs(R), 'Picanha na chapa');
  await p.goto(`${base}?aba=pratos`);
  const r4 = p.locator('tr', { has: p.locator('strong:text-is("Picanha na chapa")') });
  const cmv4 = await r4.locator('td[data-l="CMV"]').innerText(), cost4 = await r4.locator('td[data-l="Custo da porção"]').innerText();
  const want4 = (5000 + 120 + 200 / 0.9 + 100) / 1.8;
  rec(dev, 'custos: a new ingredient price updates the dish cost and CMV at once',
    near(c4.cost_cents, want4) && cost4 === 'R$ 30,23' && /25,6%/.test(cmv4), JSON.stringify({ cost: c4.cost_cents, cost4, cmv4 }));

  // 5. theoretical vs actual between two counts (sales from the ledger, one purchase in between)
  const imp = await api(`/api/admin/${R}/pos?src=B&name=caixa-c.csv`, { method: 'POST', headers: { 'content-type': 'text/csv' },
    body: `comanda;data;hora;mesa;item;qtd;preco\n5001;${ddmmyyyy(ago(2))};12:30;3;Picanha na chapa;10;118,00\n5002;${ddmmyyyy(ago(1))};20:00;4;Picanha na chapa;6;118,00\n` });
  const count = async (day, vals) => {
    await p.goto(`${base}?aba=estoque`);
    await p.fill('#contagem [name=dia]', day);
    for (const [name, v] of vals) await p.locator('.c-counts li', { hasText: name }).first().locator('input').fill(v);
    await Promise.all([p.waitForURL(/ok=contagem/), p.locator('#contagem button[type=submit]').click()]);
  };
  await count(isoDay(ago(3)), [['Picanha teste', '10'], ['Azeite teste', '1']]);
  await p.goto(`${base}?aba=estoque`);
  await p.locator('#compra select[name=id]').selectOption({ label: 'Picanha teste (kg)' });
  await p.fill('#compra [name=qtd]', '5'); await p.fill('#compra [name=total]', '500,00'); await p.fill('#compra [name=dia]', isoDay(ago(2)));
  await Promise.all([p.waitForURL(/ok=compra/), p.locator('#compra button[type=submit]').click()]);
  await count(isoDay(ago(1)), [['Picanha teste', '9,667'], ['Azeite teste', '0,82']]);
  const vrow = name => p.evaluate(n => {
    const tr = [...document.querySelectorAll('.c-vtable tbody tr')].find(t => t.querySelector('strong')?.textContent === n);
    if (!tr) return null;
    const s = tr.querySelector('.c-flag .c-st');
    const probe = document.createElement('i'); probe.style.color = 'var(--err)'; document.body.append(probe);
    const err = getComputedStyle(probe).color; probe.remove();
    return { flag: tr.dataset.flag, text: s.textContent, icon: !!s.querySelector('svg.v-ico'), color: getComputedStyle(s).color, err,
      actual: tr.querySelector('[data-v=actual]').firstChild.textContent.trim(), theo: tr.querySelector('[data-v=theo]').textContent.trim() };
  }, name);
  const vp = await vrow('Picanha teste'), va = await vrow('Azeite teste');
  // Picanha: 16 sold × 0,4 kg ÷ 0,8 ÷ (2 × 0,9) = 4,444 kg by the ficha; 10 + 5 − 9,667 = 5,333 kg used: +20,0%
  rec(dev, 'custos: variance flagged in words and colour (+20% desvio alto), a close match is "dentro do esperado"',
    imp.status === 200 && vp && vp.flag === 'err' && /Desvio alto: 20,0% a mais que a ficha/.test(vp.text) && vp.icon && vp.color === vp.err &&
    vp.actual === '5,333 kg' && vp.theo === '4,444 kg' && va && va.flag === 'ok' && /Dentro do esperado/.test(va.text),
    JSON.stringify({ imp: imp.status, vp, va }));

  // 6. the dashboard's menu-engineering matrix uses the real cost (fallback: margin_pct)
  const [repD, cD] = [await report(SLUG), await costs(SLUG)];
  const qReal = quadrants(repD, cD), qOld = quadrants(repD, cD, false);
  const got = Object.fromEntries(repD.dishes.map(d => [d.id, d.quadrant]));
  const flips = repD.dishes.filter(d => qReal[d.id] !== qOld[d.id]).map(d => `${d.name}: ${qOld[d.id]} -> ${qReal[d.id]}`);
  const [repC, cC] = [await report(R, 7), await costs(R)];
  const [repA, cA] = [await report(`${SLUG}-a`), await costs(`${SLUG}-a`)];
  const eq = (rep, q) => rep.dishes.every(d => d.quadrant === q[d.id]);
  rec(dev, 'custos: matrix uses the real cost when a ficha exists, margin_pct otherwise (report shape unchanged)',
    eq(repD, qReal) && flips.length > 0 && eq(repC, quadrants(repC, cC)) && cA.dishes.every(d => !d.has_recipe) && eq(repA, quadrants(repA, cA, false)) &&
    repD.dishes.every(d => Object.keys(d).join() === Object.keys(repA.dishes[0]).join()),
    JSON.stringify({ flips, demo: got[cD.dishes.find(d => d.name === 'Picanha na chapa').id] }));

  // 7. D1 rows read per Custos view on the demo restaurant (seeded fichas, prices and counts)
  const rowsOf = async path => { await p.goto(path); return Number((await p.goto(path)).headers()['x-d1-rows-read']); };
  const views = [['Pratos', `/admin/${SLUG}/custos`], ['Ingredientes', `/admin/${SLUG}/custos?aba=ingredientes`], ['Estoque', `/admin/${SLUG}/custos?aba=estoque`], ['ficha', `/admin/${SLUG}/custos/prato/5`]];
  const rows = [];
  for (const [n, path] of views) rows.push([n, await rowsOf(path)]);
  rec(dev, 'custos: every Custos view reads < 20k D1 rows', rows.every(([, r]) => r > 0 && r < 20000), rows.map(([n, r]) => `${n} ${r}`).join(' · '));
  const spark = await p.goto(`/admin/${SLUG}/custos?aba=ingredientes`).then(() => p.$$eval('.c-spark', s => s.filter(x => x.querySelector('polyline')).length));
  const demoNote = await p.locator('.c-note').innerText().catch(() => '');
  rec(dev, 'custos: demo prices labelled as estimates, price history drawn as inline SVG', /estimativas/.test(demoNote) && spark >= 40, `sparklines=${spark}`);

  // 8. phone and iPad: no sideways scroll; touch targets >= 44 px at 390
  const shots = [...views.map(v => v[1]), `${base}?aba=estoque`, `${base}?aba=ingredientes`];
  const bad = [];
  for (const [w, h] of [[375, 812], [390, 844], [820, 1180]]) {
    await p.setViewportSize({ width: w, height: h });
    for (const path of shots) {
      await p.goto(path);
      const m = await p.evaluate(() => {
        const sel = 'main a, main button, main input:not([type=hidden]), main select, main summary, main textarea, header a, header button';
        const small = [...document.querySelectorAll(sel)].filter(e => e.getClientRects().length && !e.closest('details:not([open]) > :not(summary)'))
          .map(e => { const r = e.getBoundingClientRect(); return { e: (e.textContent || e.name || e.tagName).trim().slice(0, 24), s: Math.round(Math.min(r.width, r.height)) }; })
          .filter(x => x.s < 44);
        return { ov: document.documentElement.scrollWidth - innerWidth, small: small.slice(0, 3), n: small.length };
      });
      if (m.ov > 1) bad.push(`${w}px ${path} overflow ${m.ov}`);
      if (w === 390 && m.n) bad.push(`${path} small targets ${JSON.stringify(m.small)}`);
    }
  }
  await p.setViewportSize({ width: 1280, height: 800 });
  rec(dev, 'custos: no sideways scroll at 375/390/820 and 44 px targets at 390', bad.length === 0, bad.slice(0, 3).join(' | '));

  await wipe();
  rec(dev, 'custos: no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
  await p.close();
}
