/* Waiter tablet / kitchen screen. ES5, polling every 4 s, slower when idle (works on old tablets). */
(function () {
  var cfg = JSON.parse(document.getElementById('cfg').textContent);
  function $(id) { return document.getElementById(id); }
  function uid() { return (Date.now().toString(36) + Math.random().toString(36).slice(2, 10)); }
  function brl(c) { var s = (c / 100).toFixed(2).split('.'); return 'R$ ' + s[0].replace(/\B(?=(\d{3})+(?!\d))/g, '.') + ',' + s[1]; }
  function toast(msg) { var el = $('toast'); el.textContent = msg; el.className = 'toast show'; clearTimeout(toast.t); toast.t = setTimeout(function () { el.className = 'toast'; }, 2400); }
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
  function ago(ts, now) { var m = Math.max(0, Math.round((now - ts) / 60000)); return m < 1 ? 'agora' : 'há ' + m + ' min'; }
  var dishes = {}; for (var i = 0; i < cfg.dishes.length; i++) dishes[cfg.dishes[i].id] = cfg.dishes[i];

  /* feed: waiter calls + phone orders (mode A) */
  var seen = {}, firstRender = true, touched = false;
  // Browsers only allow vibration after the user has tapped the page; don't buzz for what was already pending.
  document.addEventListener('pointerdown', function () { touched = true; }, { once: true });
  /* Each call / phone order moves forward one step at a time; the diner's phone shows the step.
     next[status] = [action label, new status]; the last step is also offered as a shortcut.
     Buttons say what the tap does (verbs); the pill beside the table says where it is now. */
  var NEXT = {
    call: { novo: ['Marcar visto', 'visto'], visto: ['Estou indo', 'a_caminho'], a_caminho: ['Marcar atendido', 'feito'] },
    order: { novo: ['Confirmar', 'confirmado'], visto: ['Começar preparo', 'preparando'], confirmado: ['Começar preparo', 'preparando'],
      preparando: ['Marcar pronto', 'pronto'], pronto: ['Levar à mesa', 'a_caminho'], a_caminho: ['Marcar entregue', 'entregue'] }
  };
  var LAST = { call: ['Marcar atendido', 'feito'], order: ['Marcar entregue', 'entregue'] };
  var LABEL = { novo: 'Novo', visto: 'Visto', a_caminho: 'A caminho', confirmado: 'Confirmado', preparando: 'Preparando', pronto: 'Pronto' };
  var busy = {}; // id -> a status change is on its way (its buttons stay disabled)
  function setStatus(kind, id, s, btn) {
    btn.disabled = true; busy[id] = 1;
    req('POST', '/api/staff/' + cfg.r + '/status', { kind: kind, id: id, status: s }, function () { delete busy[id]; poll(); },
      function (st) { delete busy[id]; if (st !== 409) toast('Sem conexão. Tente de novo.'); poll(); });
  }
  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }
  /* Keyed, in-place list update: rows whose data did not change keep their DOM node (and focus);
     only the "há N min" text is refreshed, so buttons never jump under a finger between polls. */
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
  function feedRow(it) {
    var li = el('li', it.kind);
    li.setAttribute('data-kind', it.kind); li.setAttribute('data-id', it.o.id); li.setAttribute('data-t', it.o.t); li.setAttribute('data-s', it.o.s);
    var txt = el('div', 'info');
    txt.appendChild(el('strong', null, 'Mesa ' + it.o.t + (it.kind === 'call' ? ' chamou' : ' pediu pelo celular')));
    txt.appendChild(document.createTextNode(' '));
    txt.appendChild(el('span', 'st st-' + it.o.s, LABEL[it.o.s] || it.o.s));
    var small = el('div', 'small muted');
    if (it.o.items) small.appendChild(document.createTextNode(it.o.items.split('\n').join(' · ') + ' · '));
    small.appendChild(el('span', 'ago'));
    txt.appendChild(small);
    var acts = el('div', 'acts');
    var nx = NEXT[it.kind][it.o.s], last = LAST[it.kind];
    function add(lbl, s, ghost) {
      var b = el('button', 'btn' + (ghost ? ' ghost' : ''), lbl); b.type = 'button'; b.setAttribute('data-st', s);
      b.onclick = function () { setStatus(it.kind, it.o.id, s, b); };
      acts.appendChild(b);
    }
    if (nx) add(nx[0], nx[1], false);
    if (!nx || nx[1] !== last[1]) add(last[0], last[1], true);
    li.appendChild(txt); li.appendChild(acts);
    return li;
  }
  function render(data) {
    var ul = $('feed');
    var items = [], fresh = false, k;
    for (k = 0; k < data.calls.length; k++) items.push({ kind: 'call', o: data.calls[k] });
    // the hub lists phone orders; waiter-entered ones are on the kitchen screen
    for (k = 0; k < data.orders.length; k++) if (data.orders[k].src === 'A') items.push({ kind: 'order', o: data.orders[k] });
    items.sort(function (a, b) { return a.o.ts - b.o.ts; });
    for (k = 0; k < items.length; k++) if (!seen[items[k].o.id]) { seen[items[k].o.id] = 1; fresh = true; }
    sync(ul, items.length ? items : [{ empty: true }],
      function (it) { return it.empty ? 'empty' : it.kind + ':' + it.o.id; },
      function (it) { return it.empty ? '' : [it.o.s, it.o.t, it.o.items || ''].join('|'); },
      function (it) { return it.empty ? el('li', 'muted empty-row', 'Nada pendente.') : feedRow(it); },
      function (node, it) {
        if (it.empty) return;
        var a = node.querySelector('.ago'); if (a) a.textContent = ago(it.o.ts, data.now);
        if (!busy[it.o.id]) { var bs = node.querySelectorAll('button[disabled]'); for (var j = 0; j < bs.length; j++) bs[j].disabled = false; }
      });
    if (fresh && !firstRender && touched && navigator.vibrate) navigator.vibrate(200);
    firstRender = false;
    document.title = (items.length ? '(' + items.length + ') ' : '') + 'Equipe';
    if (data.sold_out) {
      var so = {}; for (k = 0; k < data.sold_out.length; k++) so[data.sold_out[k]] = 1;
      for (var id in dishes) dishes[id].soldOut = !!so[id];
      renderToggles();
      if (cfg.modeC) sum(); // the tap grid shows which dishes are sold out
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
  /* Polling (D1 free plan: every poll costs reads): every 4 s while something is pending or the
     screen was used in the last 30 s; 10 s after 30 s with nothing to do, 15 s after 2 min; snaps
     back to 4 s on a tap, a key or a new item; stops while the tab is hidden. */
  var timer = null, nextAt = 0, idleSince = 0, usedAt = Date.now(), inflight = false, again = false;
  function delay() {
    var now = Date.now(), quiet = idleSince ? now - Math.max(idleSince, usedAt) : 0;
    return quiet >= 120000 ? 15000 : quiet >= 30000 ? 10000 : 4000;
  }
  function schedule() {
    clearTimeout(timer); timer = null;
    if (document.visibilityState === 'hidden') return;
    var d = delay(); nextAt = Date.now() + d; timer = setTimeout(poll, d);
  }
  function settle(pending) { inflight = false; if (pending != null) idleSince = pending ? 0 : (idleSince || Date.now()); if (again) { again = false; poll(); } else schedule(); }
  function poll() {
    if (document.visibilityState === 'hidden') { clearTimeout(timer); timer = null; return; }
    if (inflight) { again = true; return; }
    inflight = true; clearTimeout(timer); timer = null;
    req('GET', '/api/staff/' + cfg.r + '/feed', null, function (d) { net(true); render(d); settle(d.calls.length + d.orders.length > 0); }, function () { net(false); settle(null); });
  }
  function used() { usedAt = Date.now(); if (timer && nextAt - usedAt > 4000) schedule(); }
  document.addEventListener('pointerdown', used); document.addEventListener('keydown', used);
  window.addEventListener('online', function () { usedAt = Date.now(); poll(); });
  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'hidden') { clearTimeout(timer); timer = null; } else { usedAt = Date.now(); poll(); }
  });
  poll();
  function tick() { var d = new Date(); $('clock').textContent = (d.getHours() < 10 ? '0' : '') + d.getHours() + ':' + (d.getMinutes() < 10 ? '0' : '') + d.getMinutes(); }
  tick(); setInterval(tick, 1000);

  /* sold out toggles: the server renders one big row per dish (pages.rs); the whole row is the
     tap target. Older pages without them get the rows built here. */
  var box = $('soldout');
  function markRow(c) {
    var l = c.parentNode, st = l.querySelector('.so-state');
    l.className = 'check so' + (c.checked ? ' on' : '');
    if (st) st.textContent = c.checked ? 'Esgotado' : 'Disponível';
  }
  function bindToggle(c, d) {
    c.onchange = function () {
      markRow(c);
      req('POST', '/api/staff/' + cfg.r + '/soldout', { d: d.id, v: c.checked }, function () { toast(d.name + (c.checked ? ' esgotado' : ' disponível')); },
        function () { c.checked = !c.checked; markRow(c); toast('Sem conexão. Tente de novo.'); });
    };
  }
  for (var sid in dishes) (function (d) {
    var c = $('so-' + d.id);
    if (!c) {
      var l = el('label', 'check so'); l.setAttribute('for', 'so-' + d.id);
      c = el('input'); c.type = 'checkbox'; c.id = 'so-' + d.id;
      l.appendChild(c); l.appendChild(el('span', 'so-name', d.name));
      var st = el('span', 'so-state'); st.setAttribute('aria-hidden', 'true'); l.appendChild(st);
      box.appendChild(l);
      c.checked = !!d.soldOut; markRow(c);
    }
    bindToggle(c, d);
  })(dishes[sid]);
  function renderToggles() {
    for (var id2 in dishes) {
      var c2 = $('so-' + id2);
      if (c2 && document.activeElement !== c2 && c2.checked !== dishes[id2].soldOut) { c2.checked = dishes[id2].soldOut; markRow(c2); }
    }
  }

  /* mode C: waiter taps what the table ordered */
  if (!cfg.modeC) return;
  var table = 0, lines = {}, pending = null, MAXQ = 20;
  var tb = $('tables');
  for (var t = 1; t <= 20; t++) (function (t) {
    var b = document.createElement('button'); b.type = 'button'; b.textContent = t;
    b.onclick = function () { table = t; var bs = tb.querySelectorAll('button'); for (var j = 0; j < bs.length; j++) bs[j].className = ''; b.className = 'on'; sum(); };
    tb.appendChild(b);
  })(t);
  var grid = $('tapgrid');
  for (var id in dishes) (function (d) {
    var b = document.createElement('button'); b.type = 'button'; b.id = 'tap-' + d.id;
    // at most MAXQ of one dish per order (the order API refuses more)
    b.onclick = function () { lines[d.id] = Math.min(MAXQ, (lines[d.id] || 0) + 1); sum(); };
    grid.appendChild(b);
  })(dishes[id]);
  function sum() {
    var n = 0, total = 0;
    for (var id in dishes) {
      var b = $('tap-' + id), q = lines[id] || 0;
      b.innerHTML = ''; b.appendChild(document.createTextNode((q ? q + '× ' : '') + dishes[id].name));
      var small = document.createElement('b'); small.textContent = dishes[id].cat + ' · ' + brl(dishes[id].price) + (dishes[id].soldOut ? ' · Esgotado' : ''); b.appendChild(small);
      b.className = (q ? 'n' : '') + (dishes[id].soldOut ? ' so' : '');
      n += q; total += q * dishes[id].price;
    }
    $('tapsum').textContent = n ? (table ? 'Mesa ' + table + ' · ' : 'Escolha a mesa · ') + n + (n === 1 ? ' item · ' : ' itens · ') + brl(total) + ' (toque longo zera)' : 'Nenhum item';
    $('tapsend').disabled = !(n && table);
  }
  grid.addEventListener('contextmenu', function (e) {
    var el = e.target; while (el && !el.id) el = el.parentNode;
    if (el && el.id.indexOf('tap-') === 0) { e.preventDefault(); delete lines[el.id.slice(4)]; sum(); }
  });
  $('tapsend').onclick = function () {
    var ls = []; for (var id in lines) ls.push({ d: +id, q: lines[id] });
    var b = this; b.disabled = true; pending = pending || uid();
    req('POST', '/api/staff/' + cfg.r + '/tap', { id: pending, r: cfg.r, t: table, lines: ls }, function () {
      toast('Pedido da mesa ' + table + ' lançado'); lines = {}; pending = null; sum();
    }, function () { b.disabled = false; toast('Sem conexão. Toque em Lançar de novo.'); });
  };
  sum();
})();
