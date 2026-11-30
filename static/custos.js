/* Custos (owner pages): check a pasted price list before saving it, and the ficha técnica editor
   (add and remove lines, live cost of each line and of a portion). Everything also works without
   this script: the forms post to the server, which does the same sums. */
(function () {
  'use strict';
  var nf2 = new Intl.NumberFormat('pt-BR', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  var nf1 = new Intl.NumberFormat('pt-BR', { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  function brl(c) { return 'R$ ' + nf2.format(Math.round(c) / 100); }
  function num(s) {
    s = String(s || '').trim().replace(/^R\$/, '').replace(/\s/g, '').replace(/%$/, '');
    if (!s) return NaN;
    var c = s.lastIndexOf(','), d = s.lastIndexOf('.');
    if (c > d) s = s.replace(/\./g, '').replace(',', '.');
    else if (c >= 0 && d >= 0) s = s.replace(/,/g, '');
    return Number(s);
  }
  function norm(s) { return String(s || '').trim().toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/[^a-z0-9]/g, ''); }
  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }

  // ---- price list: "Conferir antes de salvar" ----
  var lf = document.getElementById('lista-form');
  if (lf) {
    var out = document.getElementById('lista-out');
    var LABEL = { novo: 'Novo', atualiza: 'Atualiza', igual: 'Sem mudança', erro: 'Não entra', repetido: 'Repetido', cabecalho: 'Cabeçalho' };
    document.getElementById('lista-conferir').addEventListener('click', function () {
      var txt = document.getElementById('lista-txt').value;
      out.textContent = '';
      if (!txt.trim()) { out.appendChild(el('p', 'c-err', 'Cole a lista primeiro.')); return; }
      out.appendChild(el('p', 'muted small', 'Conferindo…'));
      fetch(lf.getAttribute('data-api') + '?preview=1', { method: 'POST', headers: { 'content-type': 'text/plain; charset=utf-8' }, body: txt })
        .then(function (r) { return r.ok ? r.json() : r.text().then(function (t) { throw new Error(t); }); })
        .then(function (j) {
          out.textContent = '';
          out.appendChild(el('p', null, j.novos + ' novo' + (j.novos === 1 ? '' : 's') + ' · ' + j.atualizados + ' com preço novo · ' +
            j.iguais + ' sem mudança · ' + j.erros + ' com problema. Confira e toque em “Salvar preços”.'));
          var ul = el('ul', 'c-prev');
          j.rows.forEach(function (r) {
            var li = el('li'); li.setAttribute('data-status', r.status);
            li.appendChild(el('b', null, 'Linha ' + r.line + ': ' + r.name));
            li.appendChild(el('span', null, r.price_cents > 0 ? brl(r.price_cents) + '/' + r.unit : ''));
            var bad = r.status === 'erro', jump = /confira/.test(r.msg);
            li.appendChild(el('span', 'c-st ' + (bad ? 'err' : jump || r.status === 'repetido' ? 'warn' : 'ok'), (LABEL[r.status] || r.status) + (r.msg ? ' · ' + r.msg : '')));
            ul.appendChild(li);
          });
          out.appendChild(ul);
        })
        .catch(function (e) { out.textContent = ''; out.appendChild(el('p', 'c-err', 'Não foi possível conferir: ' + (e.message || 'sem conexão'))); });
    });
  }

  // ---- ficha técnica editor ----
  var ed = document.getElementById('c-editor');
  if (!ed) return;
  var cfg = JSON.parse(document.getElementById('c-cfg').textContent);
  var ings = {};
  cfg.ings.forEach(function (i) { ings[i.k] = i; });
  var lines = document.getElementById('c-lines'), tpl = document.getElementById('c-line-tpl');
  var ICON = { ok: 'M5 12.5 10 17 19 7', warn: 'M12 4 2.8 20h18.4L12 4Zm0 6v4.5m0 3v.01', err: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm0 5v5m0 3v.01' };
  var DEF = { kg: 'g', l: 'ml', un: 'un' };
  function factor(u, iu) { return (u === 'g' && iu === 'kg') || (u === 'ml' && iu === 'l') ? 0.001 : u === iu ? 1 : null; }
  function field(row, n) { return row.querySelector('[name="' + n + '"]'); }
  function lineCost(row) {
    var name = field(row, 'ing').value, ing = ings[norm(name)];
    var qty = num(field(row, 'qty').value), w = num(field(row, 'w').value);
    if (!name.trim() || !(qty > 0)) return null;
    if (!ing) return 0; // new ingredient: created without a price
    var u = field(row, 'un').value || DEF[ing.unit];
    var k = factor(u, ing.unit);
    if (k == null) return null;
    w = w >= 0 && w < 95 ? w : 0;
    return qty * k / (1 - w / 100) * ing.price / (ing.yield / 100);
  }
  function recalc() {
    var total = 0;
    lines.querySelectorAll('[data-line]').forEach(function (row) {
      var c = lineCost(row);
      row.querySelector('[data-cost]').textContent = c == null ? '' : brl(c);
      if (c) total += c;
    });
    var p = num(ed.querySelector('[name=porcoes]').value), loss = num(ed.querySelector('[name=perda]').value);
    p = p > 0 ? p : 1; loss = loss >= 0 && loss < 95 ? loss : 0;
    var portion = total / (p * (1 - loss / 100)), pct = portion * 100 / cfg.price;
    var cls = pct <= 32 ? 'ok' : pct <= 40 ? 'warn' : 'err', word = cls === 'ok' ? 'saudável' : cls === 'warn' ? 'atenção' : 'alto';
    var sum = document.getElementById('c-sum');
    sum.querySelector('[data-sum=total]').textContent = brl(total);
    sum.querySelector('[data-sum=portion]').textContent = brl(portion);
    sum.querySelector('[data-sum=cm]').textContent = brl(cfg.price - portion);
    var st = sum.querySelector('[data-sum=pct] .c-st');
    st.className = 'c-st ' + cls;
    st.querySelector('path').setAttribute('d', ICON[cls]);
    while (st.lastChild && st.lastChild.nodeName.toLowerCase() !== 'svg') st.removeChild(st.lastChild);
    st.appendChild(document.createTextNode(nf1.format(pct) + '% · ' + word));
  }
  function renumber() {
    lines.querySelectorAll('[data-line]').forEach(function (row, i) {
      row.querySelectorAll('.sr').forEach(function (s) { s.textContent = ' da linha ' + (i + 1); });
      var rm = row.querySelector('[data-rm]'); if (rm) rm.setAttribute('aria-label', 'Tirar a linha ' + (i + 1));
    });
  }
  lines.addEventListener('input', recalc);
  lines.addEventListener('change', function (e) {
    var row = e.target.closest('[data-line]');
    if (row && e.target.name === 'ing') {
      var ing = ings[norm(e.target.value)], un = field(row, 'un');
      if (ing && !un.value) un.value = DEF[ing.unit];
    }
    recalc();
  });
  lines.addEventListener('click', function (e) {
    var b = e.target.closest('[data-rm]');
    if (!b) return;
    var row = b.closest('[data-line]'), next = row.nextElementSibling || row.previousElementSibling;
    row.remove();
    renumber(); recalc();
    var f = next && next.querySelector && next.querySelector('input');
    (f || document.getElementById('c-add')).focus();
  });
  document.getElementById('c-add').addEventListener('click', function () {
    var row = tpl.content.firstElementChild.cloneNode(true);
    lines.appendChild(row);
    renumber();
    field(row, 'ing').focus();
  });
  ed.querySelector('[name=porcoes]').addEventListener('input', recalc);
  ed.querySelector('[name=perda]').addEventListener('input', recalc);
  recalc();
})();
