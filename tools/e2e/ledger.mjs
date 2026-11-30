// Sales ledger checks (Type D 4.1), run once by check.mjs in the desktop context. Needs MV_DEV=1
// (report.json?engine=raw / fresh=1 and the x-d1-rows-read header). Uses the casa-oliva-a/-b
// twins for imports so the demo restaurant keeps matching the raw-SQL report.

// Every number of the rollup report must equal the old SQL over raw rows (floats within 1e-6).
export function reportDiff(a, b) {
  const out = [];
  const near = (x, y) => typeof x === 'number' && typeof y === 'number' && Math.abs(x - y) <= 1e-6 * Math.max(1, Math.abs(x), Math.abs(y));
  const walk = (p, x, y) => {
    if (x === y || near(x, y)) return;
    if (x && y && typeof x === 'object' && typeof y === 'object') {
      if (Array.isArray(x) && x.length !== y.length) { out.push(`${p}.length ${x.length} vs ${y.length}`); return; }
      for (const k of new Set([...Object.keys(x), ...Object.keys(y)])) if (k !== 'generated_ms' && k !== 'tiers') walk(`${p}.${k}`, x[k], y[k]);
      return;
    }
    out.push(`${p}: ${JSON.stringify(x)} vs ${JSON.stringify(y)}`);
  };
  walk('', a, b);
  // device tiers with equal counts may come in any order
  const tm = r => Object.fromEntries((r.tiers || []).map(t => [t[0], [t[1], t[2]]]));
  walk('tiers', tm(a), tm(b));
  return out;
}

const brtNow = () => new Date(Date.now() - 3 * 3600e3); // Brasília is UTC-3: read with the UTC getters
const ddmmyyyy = d => `${String(d.getUTCDate()).padStart(2, '0')}/${String(d.getUTCMonth() + 1).padStart(2, '0')}/${d.getUTCFullYear()}`;
const isoDay = d => d.toISOString().slice(0, 10);
const brlParse = t => Number(t.replace(/[^\d,-]/g, '').replace(',', '.'));
const brlInput = v => v.toFixed(2).replace('.', ',');

export async function ledgerChecks(dev, ctx, errors, { rec, watchErrors, SLUG }) {
  const p = await ctx.newPage(); watchErrors(p, errors);
  await p.goto(`/admin/${SLUG}`);
  errors.length = 0;
  // fetch from the signed-in page (same origin); body as text, or `bytes` as an array of numbers
  const api = (url, opts = {}) => p.evaluate(async ({ url, opts }) => {
    if (opts.bytes) { opts = { ...opts, body: new Uint8Array(opts.bytes) }; delete opts.bytes; }
    const r = await fetch(url, opts);
    let body = await r.text(); try { body = JSON.parse(body); } catch {}
    return { status: r.status, rows: Number(r.headers.get('x-d1-rows-read')), body };
  }, { url, opts });
  const report = slug => api(`/api/admin/${slug}/report.json?fresh=1&days=7`).then(r => r.body);
  const post = (url, body, type = 'text/plain') => api(url, { method: 'POST', headers: { 'content-type': type }, body });
  // tills export Windows-1252: send Latin-1 bytes
  const latin1 = s => [...s].map(c => c.charCodeAt(0) & 255);
  const reset = slug => api(`/api/admin/${slug}/reset`, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: `confirm=${slug}` });
  // signed table token (`k`) from the restaurant's printed QR sheet: phone orders need it
  const tableK = async (slug, t) => {
    const html = (await api(`/admin/${slug}/qr?de=${t}&ate=${t}`)).body;
    return (String(html).match(new RegExp(`mesa=${t}&(?:amp;)?k=([\\w-]{16})`)) || [])[1];
  };
  const imp = (slug, csv, name) => api(`/api/admin/${slug}/pos?src=B&name=${name}`, { method: 'POST', headers: { 'content-type': 'text/csv' }, bytes: latin1(csv) });

  // 1. the rollups give the same report as the old SQL over raw orders/sessions/events
  for (const d of [7, 28, 56]) {
    const raw = await api(`/api/admin/${SLUG}/report.json?engine=raw&days=${d}`);
    const neu = await api(`/api/admin/${SLUG}/report.json?fresh=1&days=${d}`);
    const diffs = raw.status === 200 && neu.status === 200 ? reportDiff(raw.body, neu.body) : [`http ${raw.status}/${neu.status}`];
    rec(dev, `ledger: rollup report equals the raw-SQL report (${d} days)`, diffs.length === 0 && neu.body.checks > 0,
      diffs.length ? diffs.slice(0, 3).join(' | ') : `checks=${neu.body.checks} revenue=${neu.body.revenue_cents} sessions=${neu.body.sessions}`);
  }

  // 2. D1 rows read per view (dirty days were just recomputed)
  const raw28 = await api(`/api/admin/${SLUG}/report.json?engine=raw&days=28`);
  const new28 = await api(`/api/admin/${SLUG}/report.json?fresh=1&days=28`);
  const rowsOf = async path => Number((await p.goto(path)).headers()['x-d1-rows-read']);
  const dash = Math.max(await rowsOf(`/admin/${SLUG}?days=56`), await rowsOf(`/admin/${SLUG}`));
  rec(dev, 'ledger: dashboard reads < 20k D1 rows per view', new28.rows > 0 && new28.rows < 20000 && dash < 20000,
    `report ${new28.rows} rows (old raw SQL ${raw28.rows}) · dashboard page ${dash}`);
  const vend = await rowsOf(`/admin/${SLUG}/vendas`);
  rec(dev, 'ledger: Vendas page reads < 20k D1 rows', vend > 0 && vend < 20000, `${vend} rows`);

  // 3. import: BR CSV (;, comma decimals, separate date and time, Windows-1252); the same file twice changes nothing
  const B = `${SLUG}-b`, now = brtNow();
  const d1 = new Date(now.getTime() - 2 * 864e5), d2 = new Date(now.getTime() - 864e5);
  const D1 = ddmmyyyy(d1), D2 = ddmmyyyy(d2);
  const lines = [
    ['101', D1, '12:40', '5', 'Risoto de funghi', '1', '89,90', '0', '', 'Salão'],
    ['101', D1, '12:41', '5', 'CERV HEINEK 600', '2', '18,50', '0', '', 'Salão'],
    ['101', D1, '12:55', '5', 'Pudim de leite', '1', '24,00', '0', '', 'Salão'],
    ['102', D1, '20:10', '9', 'Picanha na chapa', '1', '169,00', '10,00', '', 'Salão'],
    ['102', D1, '20:11', '9', 'PORC FRITAS', '1', '32,00', '0', '', 'Salão'],
    ['102', D1, '20:12', '9', 'PORC FRITAS', '1', '32,00', '0', 'Sim', 'Salão'],
    ['IF77', D1, '21:00', '', 'Filé de frango à parmegiana', '2', '62,90', '0', '', 'iFood'],
    ['103', D2, '13:05', '', 'Café espresso', '3', '8,00', '0', '', 'Balcão'],
    ['104', D2, '19:30', '12', 'Polvo grelhado', '1', '139,00', '0', '', 'Salão'],
    ['104', D2, '19:31', '12', 'CERV HEINEK 600', '1', '18,50', '0', '', 'Salão'],
    ['104', D2, '19:32', '12', 'AGUA S/ GAS 500', '2', '7,00', '0', '', 'Salão'],
  ];
  const csv = 'Nº Comanda;Data;Hora;Mesa;Descrição do Produto;Qtde;Vl. Unitário;Desconto;Cancelado;Canal\n' + lines.map(l => l.join(';')).join('\n') + '\n';
  const want = 8990 + 3700 + 2400 + 16900 - 1000 + 3200 + 12580 + 2400 + 13900 + 1850 + 1400; // the cancelled line is left out
  await reset(B);
  const r1 = await imp(B, csv, 'caixa.csv');
  const rep1 = await report(B);
  const r2 = await imp(B, csv, 'caixa.csv');
  const r3 = await imp(B, csv.replace(/\n/g, '\r\n'), 'caixa-crlf.csv'); // other bytes, same lines: the full replace path
  const rep3 = await report(B);
  rec(dev, 'ledger: import reads a BR till CSV (Windows-1252, ;, comma decimals, date + time, channels)',
    r1.status === 200 && r1.body.lines === 11 && r1.body.unmatched === 5 && r1.body.checks === 5 && rep1.revenue_cents === want,
    JSON.stringify({ r1: r1.body, revenue: rep1.revenue_cents, want }));
  rec(dev, 'ledger: re-importing the same file changes nothing',
    r2.body.duplicate === true && r3.status === 200 && r3.body.duplicate === false && r3.body.lines === 11 &&
    rep3.revenue_cents === rep1.revenue_cents && rep3.checks === rep1.checks && JSON.stringify(rep3.sources) === JSON.stringify(rep1.sources),
    JSON.stringify({ dup: r2.body.duplicate, r3: r3.body.lines, rev: [rep1.revenue_cents, rep3.revenue_cents], checks: [rep1.checks, rep3.checks] }));
  const big = await api(`/api/admin/${B}/pos?src=B&name=big.csv`, { method: 'POST', headers: { 'content-type': 'text/csv' }, body: 'x'.repeat(2 * 1024 * 1024 + 10) });
  rec(dev, 'ledger: imports over 2 MB are refused with a clear message', big.status === 400 && /2 MB/.test(big.body), `${big.status} ${String(big.body).slice(0, 80)}`);
  errors.length = 0; // that 400 was expected

  // 4. the till (POS) beats the phone inside the same check; a phone-only check still counts
  const A = `${SLUG}-a`;
  await reset(A);
  const menuA = (await report(A)).dishes;
  const dish = n => menuA.find(d => d.name === n);
  const phone = async (t, d, q) => (await post('/api/orders', JSON.stringify({ id: 'e2e' + Math.random().toString(16).slice(2), r: A, t, k: await tableK(A, t), lines: [{ d: d.id, q }] }))).status;
  const st = [await phone(21, dish('Picanha na chapa'), 2), await phone(23, dish('Café espresso'), 1)];
  const pre = await report(A);
  const t = brtNow(), hhmm = `${String(t.getUTCHours()).padStart(2, '0')}:${String(t.getUTCMinutes()).padStart(2, '0')}`;
  const ri = await imp(A, 'comanda;data;hora;mesa;item;qtd;preco\n' + `9001;${ddmmyyyy(t)};${hhmm};21;Pudim de leite;2;24,00\n`, 'caixa-a.csv');
  const post2 = await report(A);
  const picanha = dish('Picanha na chapa').price_cents, cafe = dish('Café espresso').price_cents;
  rec(dev, 'ledger: till (POS) beats phone in the same check, phone-only checks still count',
    st.every(s => s === 200) && pre.sources.A === 3 && pre.revenue_cents === 2 * picanha + cafe && ri.status === 200 &&
    post2.sources.A === 1 && post2.sources.B === 2 && post2.revenue_cents === 4800 + cafe && post2.checks === 2,
    JSON.stringify({ st, pre: [pre.sources, pre.revenue_cents], post: [post2.sources, post2.revenue_cents, post2.checks] }));
  await reset(A); // leave no open phone orders behind

  // 5. unmapped queue + Associar (and "não é prato"); the page fits phone and iPad widths
  const mes = isoDay(d1).slice(0, 7);
  await p.goto(`/admin/${B}/vendas?mes=${mes}`);
  const queue = () => p.$$eval('.v-items li strong', s => s.map(x => x.textContent));
  const q0 = await queue();
  for (const [w, h] of [[390, 844], [820, 1180]]) {
    await p.setViewportSize({ width: w, height: h });
    const ov = await p.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    rec(dev, `ledger: Vendas with the queue fits ${w}px (no sideways scroll)`, ov <= 1, `overflow=${ov}px`);
  }
  await p.setViewportSize({ width: 1280, height: 800 });
  const pudim = r => r.dishes.find(d => d.name === 'Pudim de leite').qty_sold;
  const before = await report(B);
  let li = p.locator('.v-items li', { hasText: 'PORC FRITAS' });
  await li.locator('select').selectOption({ label: 'Pudim de leite' });
  await Promise.all([p.waitForURL(/ok=associado/), li.locator('button').click()]);
  const q1 = await queue(), after = await report(B);
  rec(dev, 'ledger: unmapped queue lists till items and Associar maps them (past sales recounted)',
    q0.includes('“PORC FRITAS”') && q0.includes('“CERV HEINEK 600”') && !q1.includes('“PORC FRITAS”') && q1.includes('“CERV HEINEK 600”') &&
    after.unmatched_lines === before.unmatched_lines - 1 && pudim(after) === pudim(before) + 1 && after.revenue_cents === before.revenue_cents,
    JSON.stringify({ q0, q1, unmatched: [before.unmatched_lines, after.unmatched_lines], pudim: [pudim(before), pudim(after)] }));
  li = p.locator('.v-items li', { hasText: 'CERV HEINEK 600' });
  await li.locator('select').selectOption('ignorar');
  await Promise.all([p.waitForURL(/ok=ignorado/), li.locator('button').click()]);
  const q2 = await queue();
  rec(dev, 'ledger: "Não é prato" takes an item out of the queue', !q2.includes('“CERV HEINEK 600”') && q2.includes('“AGUA S/ GAS 500”') && (await report(B)).unmatched_lines === after.unmatched_lines,
    JSON.stringify(q2)); // AGUA stays queued (the a11y pass checks the page with a queue)

  // 6. fechamento do caixa: a gap over 1% is shown in words and colour; an exact close says "Bate"
  const day = isoDay(d1);
  const row = () => p.locator(`#d-${day}`);
  const mv = brlParse(await row().locator('td[data-l="Mesa Viva"]').innerText());
  const close = async v => {
    await row().locator('input[name=total]').fill(brlInput(v));
    await Promise.all([p.waitForURL(/ok=fechamento/), row().locator('button').click()]);
    return p.evaluate(id => {
      const r = document.getElementById(id), g = r.querySelector('.v-gap span');
      const probe = document.createElement('i'); probe.style.color = 'var(--err)'; document.body.append(probe);
      const err = getComputedStyle(probe).color; probe.remove();
      return { cls: r.className, text: g.textContent, icon: !!g.querySelector('svg.v-ico'), color: getComputedStyle(g).color, err, kpi: document.getElementById('bate').innerText.replace(/\s+/g, ' ') };
    }, `d-${day}`);
  };
  const g1 = await close(mv * 1.05), g2 = await close(mv);
  rec(dev, 'ledger: fechamento gap shown in words and colour, an exact close says "Bate"',
    mv > 0 && g1.cls === 'gap' && /−4,8%/.test(g1.text) && !!g1.icon && g1.color === g1.err && /0\/1 dias/.test(g1.kpi) &&
    g2.cls === 'match' && g2.text.trim().startsWith("Bate") && !!g2.icon && /1\/1 dias/.test(g2.kpi),
    JSON.stringify({ mv, g1, g2 }));
  // typed the Brazilian way: "1.500" is fifteen hundred reais (it used to be saved as R$ 1,50)
  const dotted = '1.500';
  await row().locator('input[name=total]').fill(dotted);
  await Promise.all([p.waitForURL(/ok=fechamento/), row().locator('button').click()]);
  const kept = await row().locator('input[name=total]').inputValue();
  rec(dev, 'ledger: fechamento "1.500" (dot for thousands) is saved as R$ 1.500,00', kept === '1.500,00', JSON.stringify({ dotted, kept }));
  // not a number: back on the page with a message, nothing saved (no bare error page)
  const e0 = errors.length;
  await row().locator('input[name=total]').fill('mil e cem');
  await Promise.all([p.waitForURL(/erro=valor/), row().locator('button').click()]);
  const bad = await p.evaluate(() => ({ alert: (document.querySelector('main [role=alert]') || {}).textContent || '', h1: (document.querySelector('h1') || {}).textContent || '' }));
  const still = await row().locator('input[name=total]').inputValue();
  rec(dev, 'ledger: a fechamento that is not a number shows a message on the Vendas page and saves nothing',
    /não foi salvo/.test(bad.alert) && /Vendas/.test(bad.h1) && still === `${dotted},00` && errors.length === e0, JSON.stringify({ ...bad, still, errors: errors.slice(e0, e0 + 2) }));
  await close(mv); // leave the exact close behind
  // an empty export file: said plainly, before any upload
  await p.setInputFiles('#imp-file', { name: 'vazio.csv', mimeType: 'text/csv', buffer: Buffer.alloc(0) });
  await p.click('#imp-send');
  rec(dev, 'ledger: an empty export file gets a plain message', /vazio/.test(await p.textContent('#imp-out')), await p.textContent('#imp-out'));
  rec(dev, 'ledger: no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
  await p.close();
}
