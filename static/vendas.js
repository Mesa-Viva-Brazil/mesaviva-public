/* Vendas: send the till / iFood export as raw bytes (the server reads UTF-8 or Windows-1252) and,
   when its columns are not recognised (or on "Ajustar colunas"), ask which column is which.
   The mapping is saved per restaurant and source for the next import. */
(function () {
  var box = document.querySelector('.v-form');
  if (!box) return;
  var slug = box.getAttribute('data-slug');
  var out = document.getElementById('imp-out'), cols = document.getElementById('imp-cols');
  var fileIn = document.getElementById('imp-file'), srcIn = document.getElementById('imp-src');
  function say(t, cls) { out.textContent = t; out.className = 'small' + (cls ? ' ' + cls : ''); }
  function brl(c) { return 'R$ ' + (c / 100).toLocaleString('pt-BR', { minimumFractionDigits: 2, maximumFractionDigits: 2 }); }
  function dm(s) { var p = (s || '').split('-'); return p.length === 3 ? p[2] + '/' + p[1] : s; }
  function send(opts) {
    var f = fileIn.files[0];
    if (!f) { say('Escolha o arquivo exportado do caixa.', 'error'); fileIn.focus(); return; }
    if (!f.size) { say('Este arquivo está vazio. Exporte o relatório do caixa de novo e envie o arquivo novo.', 'error'); fileIn.focus(); return; }
    var url = '/api/admin/' + encodeURIComponent(slug) + '/pos?src=' + encodeURIComponent(srcIn.value) + '&name=' + encodeURIComponent(f.name);
    if (opts.map) url += '&map=' + encodeURIComponent(JSON.stringify(opts.map));
    if (opts.preview) url += '&preview=1';
    say(opts.preview ? 'Lendo as colunas…' : 'Importando…');
    f.arrayBuffer().then(function (buf) {
      return fetch(url, { method: 'POST', headers: { 'content-type': 'text/csv' }, body: buf });
    }).then(function (r) {
      if (r.status === 422) return r.json().then(showMap);
      if (!r.ok) return r.text().then(function (t) { say('Não foi possível importar: ' + t, 'error'); });
      return r.json().then(done);
    }).catch(function () { say('Sem conexão com o servidor. Tente de novo.', 'error'); });
  }
  function done(r) {
    cols.hidden = true;
    if (r.duplicate) { say('Este arquivo já tinha sido importado: nada mudou (' + r.lines + ' itens).', 'ok'); return; }
    say('Importado: ' + r.checks + ' contas, ' + r.lines + ' itens de ' + dm(r.from) + ' a ' + dm(r.to) + ', ' + brl(r.revenue_cents) +
      (r.unmatched ? ' · ' + r.unmatched + ' itens sem cadastro' : '') + (r.skipped ? ' · ' + r.skipped + ' linhas ignoradas' : '') + '. Atualizando a página…', 'ok');
    setTimeout(function () { location.reload(); }, 1600);
  }
  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }
  function showMap(m) {
    cols.textContent = '';
    var labels = {};
    m.fields.forEach(function (f) { labels[f.key] = f.label; });
    cols.appendChild(el('p', 'small', m.missing.length
      ? 'Não reconheci todas as colunas deste arquivo. Diga qual coluna traz cada informação (fica salvo para a próxima vez):'
      : 'Colunas deste arquivo (fica salvo para a próxima vez):'));
    var grid = el('div', 'v-colgrid');
    m.fields.forEach(function (f) {
      var lab = el('label', m.missing.indexOf(f.key) >= 0 ? 'miss' : '', f.label + (f.required ? ' *' : ''));
      var sel = el('select');
      sel.name = f.key;
      sel.appendChild(el('option', '', '— não tem —')).value = '';
      m.headers.forEach(function (h) { var o = el('option', '', h); o.value = h; if (m.guess[f.key] === h) o.selected = true; sel.appendChild(o); });
      lab.appendChild(sel);
      grid.appendChild(lab);
    });
    cols.appendChild(grid);
    cols.appendChild(el('p', 'muted small', '* Precisa de comanda, item e data (ou data e hora). Sem mesa, a venda conta como balcão.'));
    var b = el('button', 'btn', 'Importar com estas colunas');
    b.type = 'button';
    b.onclick = function () {
      var map = {};
      cols.querySelectorAll('select').forEach(function (s) { if (s.value) map[s.name] = s.value; });
      send({ map: map });
    };
    cols.appendChild(b);
    cols.hidden = false;
    if (m.missing.length) say('Faltam colunas: ' + m.missing.map(function (k) { return labels[k] || k; }).join(', ') + '. Escolha abaixo.', 'error');
    else say('');
    grid.querySelector('select').focus();
  }
  document.getElementById('imp-send').onclick = function () { send({}); };
  document.getElementById('imp-map').onclick = function () { send({ preview: true }); };
})();
