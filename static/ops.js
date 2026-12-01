/* Live operations screens. ES5 (old tablets).
   cfg.view: 'garcom'  waiter calls + orders ready to take, grouped by table (polls every 4 s)
             'cozinha' kitchen tickets: new and preparing orders (polls every 4 s)
             'live'    owner's read-only board (polls every 10 s; today's averages once a minute)
   Polling pauses while the tab is hidden and slows to 10-15 s while nothing is open. */
(function () {
  var cfg = JSON.parse(document.getElementById('cfg').textContent);
  var view = cfg.view, live = view === 'live';
  function $(id) { return document.getElementById(id); }
  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }
  function toast(msg) { var t = $('toast'); if (!t) return; t.textContent = msg; t.className = 'toast show'; clearTimeout(toast.t); toast.t = setTimeout(function () { t.className = 'toast'; }, 2400); }
  function req(method, url, body, ok, fail) {
    var x = new XMLHttpRequest(); x.open(method, url, true); x.timeout = 15000;
    if (body) x.setRequestHeader('Content-Type', 'application/json');
    x.onreadystatechange = function () {
      if (x.readyState !== 4) return;
      if (x.status === 401) { location.href = '/login?next=' + encodeURIComponent(location.pathname); return; }
      if (x.status >= 200 && x.status < 300) { if (ok) ok(x.responseText ? JSON.parse(x.responseText) : null); } else if (fail) fail(x.status);
    };
    x.send(body ? JSON.stringify(body) : null);
  }
  function mins(ms) { return Math.max(0, Math.floor(ms / 60000)); }
  function hhmm(ts) { var d = new Date(ts); return (d.getHours() < 10 ? '0' : '') + d.getHours() + ':' + (d.getMinutes() < 10 ? '0' : '') + d.getMinutes(); }
  function dur(ms) {
    if (ms == null || !isFinite(ms)) return '—';
    var s = Math.round(ms / 1000); if (s < 60) return s + ' s';
    var m = Math.floor(s / 60); return m < 60 ? m + ' min' + (s % 60 ? ' ' + (s % 60) + ' s' : '') : Math.floor(m / 60) + ' h ' + (m % 60) + ' min';
  }
  /* Waiting time, with words as well as colour: Atenção after `warn` min, Atrasado after `late`. */
  function wait(ms, warn, late) {
    var m = mins(ms), e = el('span', 'wait');
    if (m >= late) { e.className += ' late'; e.textContent = 'Atrasado · ' + m + ' min'; }
    else if (m >= warn) { e.className += ' warn'; e.textContent = 'Atenção · ' + m + ' min'; }
    else e.textContent = m < 1 ? 'agora' : 'há ' + m + ' min';
    return e;
  }
  var LABEL = { novo: 'Novo', visto: 'Visto', a_caminho: 'A caminho', feito: 'Atendido', confirmado: 'Confirmado',
    preparando: 'Preparando', pronto: 'Pronto', entregue: 'Entregue' };
  function pill(s) { return el('span', 'st st-' + s, LABEL[s] || s); }
  function lines(items) { return (items || '').split('\n'); }

  function tick() { var c = $('clock'); if (c) c.textContent = hhmm(Date.now()); }
  tick(); setInterval(tick, 1000);

  var busy = {}; // id -> a status change is on its way (its buttons stay disabled)
  function setStatus(kind, id, s, btn) {
    btn.disabled = true; busy[id] = 1;
    req('POST', '/api/staff/' + cfg.r + '/status', { kind: kind, id: id, status: s }, function () { delete busy[id]; poll(); },
      function (st) { delete busy[id]; if (st !== 409) toast('Sem conexão. Tente de novo.'); poll(); });
  }
  /* Keyed, in-place list update: cards and rows whose data did not change keep their DOM node
     (and focus); only the waiting time is refreshed, so buttons never jump between polls. */
  function sync(box, list, keyOf, sigOf, build, update) {
    var old = {}, keep = {}, i, k, node, sg;
    for (i = 0; i < box.children.length; i++) { k = box.children[i].getAttribute('data-key'); if (k) old[k] = box.children[i]; }
    for (i = 0; i < list.length; i++) {
      k = keyOf(list[i]); node = old[k]; sg = sigOf(list[i]);
      if (!node || node.getAttribute('data-sig') !== sg) {
        var nn = build(list[i]); nn.setAttribute('data-key', k); nn.setAttribute('data-sig', sg);
        if (node) box.replaceChild(nn, node);
        node = nn;
      }
      if (update) update(node, list[i]);
      keep[k] = 1;
      if (box.children[i] !== node) box.insertBefore(node, box.children[i] || null);
    }
    for (i = box.children.length - 1; i >= 0; i--) if (!keep[box.children[i].getAttribute('data-key')]) box.removeChild(box.children[i]);
  }
  function setWait(node, w) { var e = node.querySelector('.wait'); if (e && (e.className !== w.className || e.textContent !== w.textContent)) { e.className = w.className; e.textContent = w.textContent; } }
  function unlock(node, id) { if (busy[id]) return; var bs = node.querySelectorAll('button[disabled]'); for (var j = 0; j < bs.length; j++) bs[j].disabled = false; }
  function action(kind, id, label, s, ghost) {
    var b = el('button', 'btn big' + (ghost ? ' ghost' : ''), label);
    b.type = 'button'; b.setAttribute('data-st', s);
    b.onclick = function () { setStatus(kind, id, s, b); };
    return b;
  }

  var seen = {}, first = true, touched = false;
  document.addEventListener('pointerdown', function () { touched = true; });
  function buzz(fresh) { if (fresh && !first && touched && navigator.vibrate) try { navigator.vibrate(200); } catch (e) {} first = false; }

  /* ---------- Garçom: by table ---------- */
  // Buttons say what the tap does (verbs); the pill says where the call / order is now.
  var CALL_ACTS = { novo: [['Marcar visto', 'visto'], ['Estou indo', 'a_caminho'], ['Marcar atendido', 'feito']],
    visto: [['Estou indo', 'a_caminho'], ['Marcar atendido', 'feito']], a_caminho: [['Marcar atendido', 'feito']] };
  var READY_ACTS = { pronto: [['Levar à mesa', 'a_caminho'], ['Marcar entregue', 'entregue']], a_caminho: [['Marcar entregue', 'entregue']] };
  function waiterRow(r) {
    var o = r.o, row = el('div', 'trow ' + r.kind);
    row.setAttribute('data-kind', r.kind); row.setAttribute('data-id', o.id); row.setAttribute('data-s', o.s);
    var info = el('div', 'tinfo');
    info.appendChild(el('strong', null, r.kind === 'call' ? 'Chamou o garçom' : 'Pedido pronto para levar'));
    info.appendChild(document.createTextNode(' ')); info.appendChild(pill(o.s));
    if (r.kind === 'order') { var ul = el('ul', 'items'), ls = lines(o.items); for (var q = 0; q < ls.length; q++) ul.appendChild(el('li', null, ls[q])); info.appendChild(ul); }
    info.appendChild(el('span', 'wait'));
    row.appendChild(info);
    var acts = el('div', 'acts'), list = r.kind === 'call' ? CALL_ACTS[o.s] : READY_ACTS[o.s];
    for (var a = 0; a < list.length; a++) acts.appendChild(action(r.kind, o.id, list[a][0], list[a][1], a > 0));
    row.appendChild(acts);
    return row;
  }
  function renderWaiter(d, skew) {
    var now = Date.now() + skew, tables = {}, order = [], fresh = false, k, it;
    function add(t, row, since) {
      if (!tables[t]) { tables[t] = { t: t, rows: [], oldest: since }; order.push(tables[t]); }
      tables[t].rows.push(row); if (since < tables[t].oldest) tables[t].oldest = since;
    }
    for (k = 0; k < d.calls.length; k++) { it = d.calls[k]; add(it.t, { kind: 'call', o: it, since: it.ts }, it.ts); }
    for (k = 0; k < d.orders.length; k++) {
      it = d.orders[k];
      if (READY_ACTS[it.s]) add(it.t, { kind: 'order', o: it, since: it.ready_at || it.ts }, it.ready_at || it.ts);
    }
    order.sort(function (a, b) { return a.oldest - b.oldest; });
    var n = 0;
    for (k = 0; k < order.length; k++) for (var j = 0; j < order[k].rows.length; j++) {
      var o = order[k].rows[j].o; n++;
      if (!seen[o.id + o.s]) { seen[o.id + o.s] = 1; fresh = true; }
    }
    sync($('board'), order.length ? order : [{ empty: true }],
      function (tb) { return tb.empty ? 'empty' : 't' + tb.t; },
      function () { return ''; },
      function (tb) {
        if (tb.empty) return el('p', 'muted empty', 'Nenhuma mesa esperando.');
        var card = el('section', 'tcard'); card.setAttribute('data-t', tb.t);
        card.appendChild(el('h2', null, 'Mesa ' + tb.t)); card.appendChild(el('div', 'trows'));
        return card;
      },
      function (card, tb) {
        if (tb.empty) return;
        sync(card.querySelector('.trows'), tb.rows,
          function (r) { return r.kind + ':' + r.o.id; },
          function (r) { return [r.o.s, r.o.items || ''].join('|'); },
          waiterRow,
          function (row, r) { setWait(row, wait(now - r.since, 5, 10)); unlock(row, r.o.id); });
      });
    $('count').textContent = order.length + (order.length === 1 ? ' mesa' : ' mesas');
    document.title = (n ? '(' + n + ') ' : '') + 'Garçom';
    buzz(fresh);
  }

  /* ---------- Cozinha: tickets ---------- */
  var KITCHEN = { novo: 1, visto: 1, confirmado: 1, preparando: 1 };
  function ticket(o, isNew) {
    var cooking = o.s === 'preparando';
    var card = el('article', 'ticket' + (cooking ? ' cooking' : '') + (isNew && !first ? ' fresh' : ''));
    card.setAttribute('data-id', o.id); card.setAttribute('data-t', o.t); card.setAttribute('data-s', o.s);
    var head = el('header', 'thead');
    head.appendChild(el('h2', null, 'Mesa ' + o.t));
    head.appendChild(pill(cooking ? 'preparando' : 'novo'));
    card.appendChild(head);
    var ul = el('ul', 'items'), ls = lines(o.items);
    for (var q = 0; q < ls.length; q++) {
      var m = /^(\d+)× (.*)$/.exec(ls[q]), li = el('li');
      if (m) { li.appendChild(el('b', 'qty', m[1] + '×')); li.appendChild(document.createTextNode(' ' + m[2])); } else li.textContent = ls[q];
      ul.appendChild(li);
    }
    card.appendChild(ul);
    var foot = el('footer', 'tfoot');
    foot.appendChild(el('span', 'wait'));
    var acts = el('div', 'acts');
    if (!cooking) acts.appendChild(action('order', o.id, 'Começar preparo', 'preparando', false));
    acts.appendChild(action('order', o.id, 'Marcar pronto', 'pronto', !cooking));
    foot.appendChild(acts); card.appendChild(foot);
    return card;
  }
  function renderKitchen(d, skew) {
    var now = Date.now() + skew, list = [], fresh = false, isNew = {}, k;
    for (k = 0; k < d.orders.length; k++) if (KITCHEN[d.orders[k].s]) list.push(d.orders[k]);
    for (k = 0; k < list.length; k++) if (!seen[list[k].id]) { seen[list[k].id] = 1; isNew[list[k].id] = fresh = true; }
    sync($('board'), list.length ? list : [{ empty: true }],
      function (o) { return o.empty ? 'empty' : 'o' + o.id; },
      function (o) { return o.empty ? '' : [o.s === 'preparando' ? 'p' : 'n', o.t, o.items || ''].join('|'); },
      function (o) { return o.empty ? el('p', 'muted empty', 'Nenhum pedido na cozinha.') : ticket(o, isNew[o.id]); },
      function (card, o) {
        if (o.empty) return;
        // kitchen time runs longer: Atenção after 10 min, Atrasado after 20
        var age = mins(now - o.ts), w = el('span', 'wait' + (age >= 20 ? ' late' : age >= 10 ? ' warn' : ''));
        w.textContent = 'Recebido ' + (age < 1 ? 'agora' : 'há ' + age + ' min') + (age >= 20 ? ' · Atrasado' : age >= 10 ? ' · Atenção' : '');
        setWait(card, w); unlock(card, o.id);
      });
    $('count').textContent = list.length + (list.length === 1 ? ' pedido' : ' pedidos');
    document.title = (list.length ? '(' + list.length + ') ' : '') + 'Cozinha';
    buzz(fresh);
  }

  /* ---------- Ao vivo (owner, read-only) ---------- */
  var today = null;
  var COUNTS = [['call', 'Chamados abertos'], ['novo', 'Pedidos novos'], ['confirmado', 'Confirmados'], ['preparando', 'Em preparo'],
    ['pronto', 'Prontos'], ['a_caminho', 'A caminho'], ['entregue', 'Entregues hoje']];
  function kpi(k, label, value, sub) {
    var d = el('div', 'kpi'); d.setAttribute('data-k', k);
    d.appendChild(el('span', 'k', label)); d.appendChild(el('strong', null, value)); if (sub) d.appendChild(el('span', 's', sub));
    return d;
  }
  function renderLive(d, skew) {
    var now = Date.now() + skew, c = { call: d.calls.length, novo: 0, confirmado: 0, preparando: 0, pronto: 0, a_caminho: 0 }, k;
    for (k = 0; k < d.orders.length; k++) { var s = d.orders[k].s === 'visto' ? 'confirmado' : d.orders[k].s; c[s] = (c[s] || 0) + 1; }
    if (d.today) today = d.today;
    c.entregue = today ? (today.delivered || 0) : '—';
    var box = $('counts'); box.innerHTML = '';
    for (k = 0; k < COUNTS.length; k++) box.appendChild(kpi(COUNTS[k][0], COUNTS[k][1], String(c[COUNTS[k][0]])));
    if (d.today) {
      var a = $('avgs'); a.innerHTML = '';
      a.appendChild(kpi('to_confirm', 'Recebido → confirmado', dur(today.to_confirm), 'pedidos de hoje: ' + (today.orders || 0)));
      a.appendChild(kpi('to_ready', 'Confirmado → pronto', dur(today.to_ready), 'tempo de cozinha'));
      a.appendChild(kpi('to_deliver', 'Pronto → entregue', dur(today.to_deliver), 'até a mesa'));
      a.appendChild(kpi('to_answer', 'Chamado → atendido', dur(today.to_answer), 'chamados de hoje: ' + (today.calls || 0)));
    }
    // tables at a glance
    var tables = {}, list = [];
    function row(t) { if (!tables[t]) { tables[t] = { t: t, rows: [] }; list.push(tables[t]); } return tables[t]; }
    for (k = 0; k < d.calls.length; k++) row(d.calls[k].t).rows.push({ kind: 'call', o: d.calls[k] });
    for (k = 0; k < d.orders.length; k++) row(d.orders[k].t).rows.push({ kind: 'order', o: d.orders[k] });
    list.sort(function (x, y) { return x.t - y.t; });
    var tl = $('tables-live'); tl.innerHTML = '';
    if (!list.length) tl.appendChild(el('p', 'muted', 'Nenhuma mesa com chamado ou pedido aberto.'));
    for (k = 0; k < list.length; k++) {
      var card = el('div', 'lt'); card.setAttribute('data-t', list[k].t);
      card.appendChild(el('h3', null, 'Mesa ' + list[k].t));
      for (var j = 0; j < list[k].rows.length; j++) {
        var r = list[k].rows[j], line = el('p', 'ltrow');
        line.setAttribute('data-kind', r.kind); line.setAttribute('data-s', r.o.s);
        line.appendChild(el('span', 'lk', r.kind === 'call' ? 'Chamado' : (r.o.src === 'C' ? 'Pedido (garçom)' : 'Pedido (celular)')));
        line.appendChild(pill(r.o.s));
        line.appendChild(wait(now - r.o.ts, 5, 10));
        card.appendChild(line);
      }
      tl.appendChild(card);
    }
    var ev = $('events'); ev.innerHTML = '';
    if (!d.events.length) ev.appendChild(el('li', 'muted', 'Nada ainda hoje.'));
    for (k = 0; k < d.events.length; k++) {
      var e = d.events[k], li = el('li');
      li.appendChild(el('time', null, hhmm(e.ts)));
      li.appendChild(el('span', null, 'Mesa ' + e.t + ' · ' + (e.kind === 'call' ? 'chamado' : 'pedido') + ' '));
      li.appendChild(pill(e.s));
      ev.appendChild(li);
    }
  }


  /* Connection (restaurant Wi-Fi drops): a request gives up after 15 s so polling never stalls;
     after 2 failed polls in a row a red bar says the screen may be out of date; it clears on the
     next good poll, and polling resumes at once when the device is back online. */
  var netFails = 0, netOkAt = Date.now();
  function hhmm(t) { var d = new Date(t); return (d.getHours() < 10 ? '0' : '') + d.getHours() + ':' + (d.getMinutes() < 10 ? '0' : '') + d.getMinutes(); }
  function net(ok) {
    if (ok) { netFails = 0; netOkAt = Date.now(); } else netFails++;
    var b = document.getElementById('netbar');
    if (netFails >= 2) {
      if (!b) {
        b = document.createElement('div'); b.id = 'netbar'; b.setAttribute('role', 'alert');
        b.style.cssText = 'position:fixed;left:0;right:0;top:0;z-index:999;padding:10px 14px;background:#b42318;color:#fff;font:600 15px/1.35 system-ui,sans-serif;text-align:center';
        document.body.appendChild(b);
      }
      b.textContent = 'Sem conexão: esta tela pode estar desatualizada (última atualização às ' + hhmm(netOkAt) + '). Tentando de novo…';
    } else if (b) b.parentNode.removeChild(b);
  }
  /* ---------- polling ----------
     D1 free plan: every poll costs reads. Every `every` ms while something is open or the screen
     was used in the last 30 s; 10 s after 30 s with nothing open, 15 s after 2 min; back to
     `every` on a tap, a key or a new item; nothing while the tab is hidden. */
  var every = live ? 10000 : 4000, n = 0, timer = null, nextAt = 0, idleSince = 0, usedAt = Date.now(), inflight = false, again = false;
  function delay() {
    var now = Date.now(), quiet = idleSince ? now - Math.max(idleSince, usedAt) : 0;
    return Math.max(every, quiet >= 120000 ? 15000 : quiet >= 30000 ? 10000 : every);
  }
  function schedule() {
    clearTimeout(timer); timer = null;
    if (document.visibilityState === 'hidden') return;
    var d = delay(); nextAt = Date.now() + d; timer = setTimeout(poll, d);
  }
  function done(pending) {
    inflight = false;
    if (pending != null) idleSince = pending ? 0 : (idleSince || Date.now());
    if (again) { again = false; poll(); } else schedule();
  }
  function poll() {
    if (document.visibilityState === 'hidden') { clearTimeout(timer); timer = null; return; }
    if (inflight) { again = true; return; } // a button was pressed mid-poll: refresh right after
    inflight = true; clearTimeout(timer); timer = null;
    var url = live ? '/api/admin/' + cfg.r + '/live' + (n % 6 === 0 ? '?avg=1' : '') : '/api/staff/' + cfg.r + '/feed?lite=1';
    n++;
    req('GET', url, null, function (d) {
      net(true);
      var skew = d.now - Date.now();
      if (live) renderLive(d, skew); else if (view === 'cozinha') renderKitchen(d, skew); else renderWaiter(d, skew);
      done(d.calls.length + d.orders.length > 0);
    }, function () { net(false); done(null); });
  }
  function used() { usedAt = Date.now(); if (timer && nextAt - usedAt > every) schedule(); }
  document.addEventListener('pointerdown', used); document.addEventListener('keydown', used);
  window.addEventListener('online', function () { usedAt = Date.now(); poll(); });
  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'hidden') { clearTimeout(timer); timer = null; }
    else { usedAt = Date.now(); poll(); }
  });
  poll();
})();
