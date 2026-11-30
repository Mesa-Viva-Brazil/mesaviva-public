// Taxes and fees estimate checks (Type D 4.3), run once by check.mjs in the desktop context. Needs
// MV_DEV=1 (x-d1-rows-read header). Uses the casa-oliva-a twin: resets it, imports three months of
// till sales, and compares the page and estimate.json with a month worked out by hand below.
// Leaves -a empty with default tax settings.

const brtNow = () => new Date(Date.now() - 3 * 3600e3); // Brasília is UTC-3: read with the UTC getters
const ym = (y, m) => `${y}-${String(m).padStart(2, '0')}`;
const addMonths = (y, m, k) => { const t = y * 12 + (m - 1) + k; return [Math.floor(t / 12), (t % 12 + 12) % 12 + 1]; };

// Default settings (the same as migrations/0012_taxes.sql column defaults), as the form sends them.
const DEFAULTS = { regime: 'simples_anexo1', manual_rate: '', rbt12: '', service: '10', service_retain: '0', credit: '3,49', debit: '1,39', pix: '0',
  mix_credit: '45', mix_debit: '25', mix_pix: '20', ifood_commission: '12', ifood_payment: '3,2', ifood_monthly: '0,00', other_monthly: '0,00' };

// The month worked out by hand (cents). Sales: M-2 salão R$ 45.000, M-1 salão R$ 50.000, and in
// the checked month M: salão R$ 48.000, balcão R$ 1.000, iFood R$ 1.500 (gross R$ 50.500).
//  RBT12: only 2 months of activity before M -> (45 000 + 50 000) ÷ 2 × 12 = R$ 570.000 -> 3ª faixa
//         (9,50%, parcela R$ 13.860); effective = (570 000 × 9,5% − 13 860) ÷ 570 000 = 7,0684%
//  DAS:   50 500 × 7,0684% = R$ 3.569,55 (exact: 5 050 000 × 40 290 ÷ 570 000 = 356 955,26 cents)
//  Service charge 10% of salão = R$ 4.800 (out of revenue). Till base = 48 000 + 1 000 + 4 800 = R$ 53.800
//  Credit 45% × 3,49% = 24 210 × 3,49% = R$ 844,93 · debit 25% × 1,39% = 13 450 × 1,39% = R$ 186,96 (186,955 rounds up)
//  Pix 0% · iFood 12% = R$ 180,00 + 3,2% = R$ 48,00 · fees = R$ 1.259,89
//  Net = 50 500 − 3 569,55 − 1 259,89 = R$ 45.670,56
const HAND = { gross: 5_050_000, rbt12: 57_000_000, faixa: 3, das: 356_955, service: 480_000, till: 5_380_000, credit: 84_493, debit: 18_696,
  pix: 0, ifood: 22_800, fees: 125_989, net: 4_567_056 };
// Settings changed: RBT12 typed as R$ 1.200.000,00 (4ª faixa, 8,825%) and credit 4%:
//  DAS = 50 500 × 8,825% = R$ 4.456,625 -> R$ 4.456,63; credit = 24 210 × 4% = R$ 968,40
const HAND2 = { das: 445_663, credit: 96_840, faixa: 4 };
// Manual rate 11,33%: 50 500 × 11,33% = R$ 5.721,65
const HAND3 = { das: 572_165 };

export async function impostosChecks(dev, ctx, errors, { rec, watchErrors, SLUG }) {
  const p = await ctx.newPage(); watchErrors(p, errors);
  await p.goto(`/admin/${SLUG}`);
  errors.length = 0;
  const api = (url, opts = {}) => p.evaluate(async ({ url, opts }) => {
    const r = await fetch(url, opts);
    let body = await r.text(); try { body = JSON.parse(body); } catch {}
    return { status: r.status, rows: Number(r.headers.get('x-d1-rows-read')), url: r.url, body };
  }, { url, opts });
  const A = `${SLUG}-a`;
  const save = (slug, mes, fields) => api(`/admin/${slug}/impostos/config`, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ mes, ...fields }).toString() });
  const est = (slug, mes) => api(`/api/admin/${slug}/impostos/estimate.json?mes=${mes}`).then(r => r.body);

  // 1. three months of till sales in the twin, then the hand-computed month
  const now = brtNow();
  const [y, m] = [now.getUTCFullYear(), now.getUTCMonth() + 1];
  const [y2, m2] = addMonths(y, m, -1), [y1, m1] = addMonths(y, m, -2), [y0, m0] = addMonths(y, m, -3);
  const d = (yy, mm, dd) => `${String(dd).padStart(2, '0')}/${String(mm).padStart(2, '0')}/${yy}`;
  const lines = [
    ['1', d(y0, m0, 10), '12:30', '1', 'Prato teste', '100', '450,00', 'Salão'],
    ['2', d(y1, m1, 10), '12:30', '1', 'Prato teste', '100', '500,00', 'Salão'],
    ['3', d(y2, m2, 10), '12:30', '2', 'Prato teste', '100', '480,00', 'Salão'],
    ['4', d(y2, m2, 11), '13:00', '', 'Café teste', '50', '20,00', 'Balcão'],
    ['IF5', d(y2, m2, 12), '20:00', '', 'Prato teste', '30', '50,00', 'iFood'],
  ];
  const csv = 'Nº Comanda;Data;Hora;Mesa;Produto;Qtde;Vl. Unitário;Canal\n' + lines.map(l => l.join(';')).join('\n') + '\n';
  const mes = ym(y2, m2);
  await api(`/api/admin/${A}/reset`, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: `confirm=${A}` });
  const imp = await api(`/api/admin/${A}/pos?src=B&name=impostos.csv`, { method: 'POST', headers: { 'content-type': 'text/csv' }, body: csv });
  const s0 = await save(A, mes, DEFAULTS);
  const e = await est(A, mes);
  const got = { gross: e.gross_cents, rbt12: e.rbt12_cents, faixa: e.faixa, das: e.das_cents, service: e.service_collected_cents, till: e.till_base_cents,
    credit: e.credit_cents, debit: e.debit_cents, pix: e.pix_cents, ifood: e.ifood_fees_cents, fees: e.fees_cents, net: e.net_cents };
  rec(dev, 'impostos: estimate equals the hand-computed month (RBT12 from 2 months × 12, 3ª faixa, DAS, fees, net)',
    imp.status === 200 && s0.status === 200 && JSON.stringify(got) === JSON.stringify(HAND) && e.rbt12_basis === 'proportional' && e.rbt12_months === 2 && !e.partial,
    JSON.stringify({ imp: imp.status, got, want: HAND, basis: e.rbt12_basis }));

  // 2. the page shows the same numbers in plain words, one h1, the disclaimer
  await p.goto(`/admin/${A}/impostos?mes=${mes}`);
  const page = await p.evaluate(() => ({
    h1: document.querySelectorAll('h1').length,
    note: document.getElementById('aviso')?.innerText || '',
    foot: document.querySelector('.tx-foot')?.innerText || '',
    fat: document.querySelector('#k-fat strong')?.innerText, das: document.querySelector('#k-das')?.innerText.replace(/\s+/g, ' '),
    taxas: document.querySelector('#k-taxas strong')?.innerText, liq: document.querySelector('#k-liq strong')?.innerText,
    serv: document.querySelector('#k-servico')?.innerText.replace(/\s+/g, ' '), how: document.getElementById('como')?.innerText.replace(/\s+/g, ' ') || '',
    emoji: /[\u{1F300}-\u{1FAFF}☀-➿]/u.test(document.body.innerText),
  }));
  rec(dev, 'impostos: page shows faturamento, DAS with bracket and effective rate, fees, service charge and net',
    page.h1 === 1 && page.fat === 'R$ 50.500,00' && page.das.includes('R$ 3.569,55') && page.das.includes('3ª faixa') && page.das.includes('7,07%') &&
    page.taxas === 'R$ 1.259,89' && page.liq === 'R$ 45.670,56' && page.serv.includes('R$ 4.800,00') && page.serv.includes('fora do faturamento') &&
    page.how.includes('menos de 12 meses') && page.how.includes('alíquota nominal 9,50%, parcela a deduzir R$ 13.860') && !page.emoji,
    JSON.stringify({ ...page, how: page.how.slice(0, 160), note: undefined, foot: undefined }));
  rec(dev, 'impostos: disclaimer at the top and in the footnote, with the legal sources',
    /Estimativa\. Confirme com seu contador\./.test(page.note) && /Não é orientação tributária/.test(page.foot) &&
    (await p.locator('.tx-foot a[href="https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp155.htm"]').count()) === 1,
    page.note.slice(0, 80));

  // 3. settings save through the form and change the result
  await p.fill('input[name=rbt12]', '1.200.000,00');
  await p.fill('input[name=credit]', '4');
  await Promise.all([p.waitForURL(/ok=salvo/), p.click('.tx-form button[type=submit]')]);
  const e2 = await est(A, mes);
  const das2 = await p.locator('#k-das').innerText();
  rec(dev, 'impostos: settings save and change the result (typed RBT12 -> 4ª faixa, credit fee 4%)',
    e2.das_cents === HAND2.das && e2.credit_cents === HAND2.credit && e2.faixa === HAND2.faixa && e2.rbt12_basis === 'override' &&
    das2.includes('R$ 4.456,63') && (await p.inputValue('input[name=credit]')) === '4' && (await p.locator('p.ok[role=status]').count()) === 1,
    JSON.stringify({ das: e2.das_cents, credit: e2.credit_cents, faixa: e2.faixa, basis: e2.rbt12_basis }));

  // 4. manual effective rate (MEI, Lucro Presumido...): required when chosen, then used as is
  await p.check('input[name=regime][value=manual]');
  await p.fill('input[name=manual_rate]', '');
  await Promise.all([p.waitForURL(/erro=/), p.click('.tx-form button[type=submit]')]);
  const err = await p.locator('[role=alert]').innerText().catch(() => '');
  const still = await est(A, mes);
  await p.check('input[name=regime][value=manual]');
  await p.fill('input[name=manual_rate]', '11,33');
  await Promise.all([p.waitForURL(/ok=salvo/), p.click('.tx-form button[type=submit]')]);
  const e3 = await est(A, mes);
  const k3 = (await p.locator('#k-das').innerText()).replace(/\s+/g, ' ');
  rec(dev, 'impostos: manual rate override works (and is required when chosen)',
    /alíquota efetiva/.test(err) && still.regime === 'simples_anexo1' && e3.regime === 'manual' && e3.das_cents === HAND3.das && e3.faixa === null &&
    k3.startsWith('Imposto estimado') && k3.includes('R$ 5.721,65') && k3.includes('11,33%'),
    JSON.stringify({ err, das: e3.das_cents, k3 }));
  // a payment mix over 100% is refused and nothing changes
  const bad = await save(A, mes, { ...DEFAULTS, mix_credit: '60', mix_debit: '30', mix_pix: '20' });
  const e4 = await est(A, mes);
  rec(dev, 'impostos: invalid settings are refused with the reason (payment mix over 100%)',
    /erro=/.test(bad.url) && /100%/.test(decodeURIComponent(bad.url)) && e4.das_cents === HAND3.das, bad.url.slice(-90));
  errors.length = 0; // nothing above is an error response (303 + page), but keep the slate clean

  // 5. phone and iPad: no sideways scroll, every control at least 44 px
  await save(A, mes, DEFAULTS);
  await p.goto(`/admin/${A}/impostos?mes=${mes}`);
  for (const [w, h] of [[375, 812], [390, 844], [820, 1180]]) {
    await p.setViewportSize({ width: w, height: h });
    const r = await p.evaluate(() => {
      const els = [...document.querySelectorAll('header .chip, header .back, header .set-btn, .tx-form input:not([type=hidden]):not([type=radio]), .tx-form .check, .tx-form button')];
      const small = els.map(e => [e, e.getBoundingClientRect()]).filter(([, b]) => b.width > 0 && b.height < 44).map(([e, b]) => `${e.name || e.className}:${Math.round(b.height)}`);
      return { ov: document.documentElement.scrollWidth - innerWidth, n: els.length, small };
    });
    rec(dev, `impostos: ${w}px fits (no sideways scroll) and controls are >= 44 px`, r.ov <= 1 && r.n > 15 && r.small.length === 0, JSON.stringify(r));
  }
  await p.setViewportSize({ width: 1280, height: 800 });

  // 6. demo restaurant: seeded demo values are labelled, the DAS follows the formula, rows read per view
  const rowsOf = async path => Number((await p.goto(path)).headers()['x-d1-rows-read']);
  const pageRows = await rowsOf(`/admin/${SLUG}/impostos`);
  const demoNote = await p.locator('.tx-demo').count();
  const de = await api(`/api/admin/${SLUG}/impostos/estimate.json`);
  const b = de.body;
  // independent formula: (RBT12 × nominal − deduction) ÷ RBT12 applied to the month's gross
  const want = b.nominal_bp ? Math.round(b.gross_cents * (b.rbt12_cents * b.nominal_bp / 1e4 - b.deduction_cents) / b.rbt12_cents) : null;
  rec(dev, 'impostos: demo restaurant shows labelled demo values and a DAS that follows the formula',
    de.status === 200 && b.demo === true && demoNote === 1 && b.gross_cents > 0 && b.das_cents === want && b.net_cents === b.gross_cents - b.das_cents - b.fees_cents,
    JSON.stringify({ gross: b.gross_cents, rbt12: b.rbt12_cents, faixa: b.faixa, das: b.das_cents, want }));
  rec(dev, 'impostos: page and estimate read < 20k D1 rows per view', pageRows > 0 && pageRows < 20000 && de.rows < 20000, `page ${pageRows} · json ${de.rows}`);
  // 7. linked from the dashboard and from Vendas
  await p.goto(`/admin/${SLUG}`);
  const fromDash = await p.locator(`header a[href="/admin/${SLUG}/impostos"]`).count();
  await p.goto(`/admin/${SLUG}/vendas`);
  const fromVendas = await p.locator(`header a[href^="/admin/${SLUG}/impostos"]`).count();
  rec(dev, 'impostos: linked from the dashboard and from Vendas', fromDash === 1 && fromVendas === 1, JSON.stringify({ fromDash, fromVendas }));

  await api(`/api/admin/${A}/reset`, { method: 'POST', headers: { 'content-type': 'application/x-www-form-urlencoded' }, body: `confirm=${A}` });
  rec(dev, 'impostos: no console errors', errors.length === 0, errors.slice(0, 3).join(' | '));
  await p.close();
}
