/* Mesa Viva diner page. ES5 only so it runs on old Android browsers; the 3D viewer
   (model-viewer) is loaded on the first 3D tap and only on browsers with ES modules. */
(function () {
  var cfg = JSON.parse(document.getElementById('cfg').textContent);
  /* UI text in the page's language (worker/src/i18n.rs); {name} and {n} are filled in here. */
  var T = cfg.tx;
  function tx(s, name, n) { return s.replace('{name}', name == null ? '' : name).replace('{n}', n == null ? '' : n); }
  var dishes = {};
  for (var i = 0; i < cfg.dishes.length; i++) dishes[cfg.dishes[i].id] = cfg.dishes[i];
  var t0 = window.performance && performance.timing ? performance.timing.navigationStart : Date.now();
  var isIOS = /iP(hone|ad|od)/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
  var isAndroid = /Android/.test(navigator.userAgent);
  var modules = 'noModule' in document.createElement('script');

  function $(id) { return document.getElementById(id); }
  function uid() {
    var a = new Uint8Array(12), s = '';
    if (window.crypto && crypto.getRandomValues) crypto.getRandomValues(a);
    else for (var i = 0; i < 12; i++) a[i] = Math.floor(Math.random() * 256);
    for (var j = 0; j < 12; j++) s += (a[j] < 16 ? '0' : '') + a[j].toString(16);
    return s;
  }
  function brl(c) {
    var s = (c / 100).toFixed(2).split('.');
    return 'R$ ' + s[0].replace(/\B(?=(\d{3})+(?!\d))/g, '.') + ',' + s[1];
  }
  function toast(msg) {
    var el = $('toast'); el.textContent = msg; el.className = 'toast show';
    placeToast();
    clearTimeout(toast.t); toast.t = setTimeout(function () { el.className = 'toast'; }, 2600);
  }
  /* The toast sits just above the bottom bar (whose height grows with the live tracker); while a
     sheet is open it moves to the top of the screen so it never covers the cart's Send button. */
  function placeToast() {
    var el = $('toast'), bar = $('bar');
    if (!el) return;
    var sheetUp = openSheetEl && openSheetEl !== closingEl;
    el.style.top = sheetUp ? 'calc(12px + env(safe-area-inset-top, 0px))' : '';
    el.style.bottom = sheetUp ? 'auto' : (bar && bar.offsetHeight ? (bar.offsetHeight + 12) + 'px' : '');
  }
  function post(url, body, ok, fail) {
    var x = new XMLHttpRequest();
    x.open('POST', url, true);
    x.setRequestHeader('Content-Type', 'text/plain;charset=UTF-8');
    x.onreadystatechange = function () {
      if (x.readyState !== 4) return;
      if (x.status >= 200 && x.status < 300) { if (ok) ok(x.responseText); } else if (fail) fail(x.status, x.responseText);
    };
    x.send(JSON.stringify(body));
  }

  /* ---------- analytics: anonymous session, queued, survives bad networks ----------
     localStorage mv_q_<sid> = { s: session, e: events (each with `at`, ms) } until all is sent,
     then removed. On load, queues earlier visits left behind (closed before sending) go out
     under their own session: newest first, OLD_MAX events in all, nothing older than 24 h. */
  var QP = 'mv_q_', QK = QP + cfg.sid, queue = [], OLD_MAX = 300, OLD_KEYS = 20, DAY = 864e5;
  var meta = { id: cfg.sid, r: cfg.r, t: cfg.t, f: !!cfg.force };
  try { var saved = JSON.parse(localStorage.getItem(QK) || 'null'); if (saved && saved.e) queue = saved.e; } catch (e) {}
  var tierRank = { 'photo': 1, '3d': 2, 'webxr': 3, 'scene-viewer': 3, 'quick-look': 3 };
  function save() {
    try { if (queue.length) localStorage.setItem(QK, JSON.stringify({ s: meta, e: queue })); else localStorage.removeItem(QK); } catch (e) {}
  }
  function track(kind, d, v) { queue.push({ id: uid(), kind: kind, d: d || null, v: v == null ? null : v, at: Date.now() }); save(); }
  function sendOld() {
    var keys = [], olds = [], now = Date.now(), left = OLD_MAX, i, k;
    try { for (i = 0; i < localStorage.length; i++) { k = localStorage.key(i); if (k && k.indexOf(QP) === 0 && k !== QK) keys.push(k); } } catch (e) { return; }
    for (i = 0; i < keys.length; i++) {
      var q = null, ev = [];
      try { q = JSON.parse(localStorage.getItem(keys[i])); } catch (e) {}
      // older format (a bare array: no session, no times) or nothing recent: drop it
      if (q && q.s && q.s.id && q.s.r && q.e && q.e.length) for (var j = 0; j < q.e.length; j++) if (q.e[j] && q.e[j].at > now - DAY) ev.push(q.e[j]);
      if (ev.length) olds.push({ k: keys[i], s: q.s, e: ev, at: ev[ev.length - 1].at });
      else try { localStorage.removeItem(keys[i]); } catch (e) {}
    }
    olds.sort(function (a, b) { return b.at - a.at; });
    for (i = 0; i < olds.length; i++) {
      sendQueue(olds[i], i < OLD_KEYS ? left : 0);
      left -= olds[i].e.length;
    }
  }
  function sendQueue(o, n) {
    function drop() { try { localStorage.removeItem(o.k); } catch (e) {} }
    if (n <= 0) { drop(); return; }
    // kept when the network fails (sent next time, until 24 h old), dropped when refused (4xx
    // other than 429: it never will be accepted); the server ignores events it already has
    post('/api/events', { s: o.s, e: o.e.slice(-n) }, drop, function (st) { if (st >= 400 && st < 500 && st !== 429) drop(); });
  }
  setTimeout(sendOld, 1500);
  function setTier(t) { if (!meta.tier || tierRank[t] > tierRank[meta.tier]) { meta.tier = t; } }
  var sending = false;
  function flush(beacon) {
    if (!queue.length || sending) return;
    var batch = queue.slice(0, 50), body = JSON.stringify({ s: meta, e: batch });
    if (beacon && navigator.sendBeacon) {
      if (navigator.sendBeacon('/api/events', body)) { queue = queue.slice(batch.length); save(); }
      return;
    }
    sending = true;
    post('/api/events', { s: meta, e: batch }, function () {
      sending = false; queue = queue.slice(batch.length); save(); if (queue.length) flush();
    }, function (st) {
      sending = false;
      // refused for good (stale page, unsigned session, too big): drop it instead of retrying forever
      if (st === 400 || st === 403 || st === 413) { queue = []; save(); }
    });
  }
  setInterval(flush, 5000);
  document.addEventListener('visibilitychange', function () { if (document.visibilityState === 'hidden') flush(true); });
  window.addEventListener('pagehide', function () { flush(true); });
  meta.load_ms = Date.now() - t0;
  track('menu_open');
  flush();

  /* ---------- dish sheet ---------- */
  var sheet = $('sheet'), current = null, openedAt = 0, arLeftAt = 0, viewerLoaded = false;
  /* Sheets (dish, cart) sit on top of the page. Each open sheet owns one history entry, so the
     phone's back button / back gesture closes the sheet instead of leaving the menu. */
  var openSheetEl = null, closingEl = null, opener = null;
  function lock(on) { document.documentElement.className = on ? 'locked' : ''; }
  function focusEl(el) { if (el && el.focus) try { el.focus({ preventScroll: true }); } catch (e) { el.focus(); } }
  function visible(el) { return !!(el && (el.offsetWidth || el.offsetHeight || el.getClientRects().length)); }
  // What Tab can reach inside an open sheet (model-viewer counts: it takes focus for keyboard rotation).
  function focusables(el) {
    var all = el.querySelectorAll('button,[href],input,select,textarea,model-viewer,[tabindex]'), out = [];
    for (var i = 0; i < all.length; i++) {
      var f = all[i];
      if (f.disabled || f.getAttribute('tabindex') === '-1' || !visible(f)) continue;
      out.push(f);
    }
    return out;
  }
  function showSheet(el) {
    if (openSheetEl && openSheetEl !== el) hideSheet(openSheetEl);
    // remember who opened it (a dish button, the 3D chip, "Ver pedido") to return focus there
    var a = document.activeElement;
    if (!openSheetEl && a && a !== document.body && !(a.closest && a.closest('.sheet'))) opener = a;
    el.hidden = false; openSheetEl = el; closingEl = null; lock(true); placeToast();
    if (window.history && history.pushState && !(history.state && history.state.mvSheet)) {
      history.pushState({ mvSheet: 1 }, '');
    }
    focusEl(el.querySelector('.close'));
  }
  function hideSheet(el) {
    if (el === sheet) {
      if (current) track('dish_close', current.id, Math.round((Date.now() - openedAt) / 100) / 10);
      current = null; $('viewer').innerHTML = ''; flush();
    }
    el.hidden = true;
    if (closingEl === el) closingEl = null;
    if (openSheetEl === el) {
      openSheetEl = null; lock(false); placeToast();
      // focus goes back to what opened the sheet (or the bar, if that is gone now, e.g. an emptied cart)
      var back = opener; opener = null;
      if (!visible(back)) back = $('cart-btn') && visible($('cart-btn')) ? $('cart-btn') : $('call');
      if (visible(back)) focusEl(back);
    }
  }
  // Keyboard or finger? The 3D viewer's focus ring (app.css) shows only for keyboard users.
  var root = document.documentElement;
  document.addEventListener('keydown', function (e) { if (e.key === 'Tab' || e.keyCode === 9) root.setAttribute('data-kbd', ''); }, true);
  document.addEventListener('pointerdown', function () { root.removeAttribute('data-kbd'); }, true);
  // Keep Tab inside the open sheet (aria-modal): wrap from the last control to the first and back.
  document.addEventListener('keydown', function (e) {
    if (!openSheetEl || (e.key !== 'Tab' && e.keyCode !== 9)) return;
    var f = focusables(openSheetEl);
    if (!f.length) { e.preventDefault(); return; }
    var a = document.activeElement, first = f[0], last = f[f.length - 1];
    var inside = openSheetEl.contains(a);
    if (e.shiftKey && (a === first || !inside)) { e.preventDefault(); focusEl(last); }
    else if (!e.shiftKey && (a === last || !inside)) { e.preventDefault(); focusEl(first); }
  });
  // Focus that escapes anyway (screen reader cursor, a click on the backdrop) is brought back in.
  document.addEventListener('focusin', function (e) {
    if (openSheetEl && !openSheetEl.contains(e.target) && !(e.target.closest && e.target.closest('[data-set]'))) {
      var f = focusables(openSheetEl); if (f.length) focusEl(f[0]);
    }
  });
  // Every UI close (x, backdrop, Esc, after adding to the order) goes through history, so the
  // entry we pushed is consumed and the next back press leaves the page as expected.
  function closeTop() {
    if (!openSheetEl) return;
    closingEl = openSheetEl;
    if (window.history && history.state && history.state.mvSheet) history.back();
    else hideSheet(openSheetEl);
  }
  window.addEventListener('popstate', function () { if (openSheetEl && !(history.state && history.state.mvSheet)) hideSheet(openSheetEl); });
  // A reload while a sheet was open leaves our marker on the current entry; drop it.
  if (window.history && history.state && history.state.mvSheet && history.replaceState) history.replaceState(null, '');
  function catOf(id) {
    var li = document.querySelector('[data-id="' + id + '"]');
    var sec = li; while (sec && sec.className !== 'cat') sec = sec.parentNode;
    return sec ? sec.querySelector('h2').textContent : '';
  }
  function openDish(id) {
    var d = dishes[id]; if (!d) return;
    if (current) track('dish_close', current.id, Math.round((Date.now() - openedAt) / 100) / 10);
    current = d; openedAt = Date.now();
    track('dish_open', d.id);
    var li = document.querySelector('[data-id="' + id + '"]');
    $('sheet-cat').textContent = catOf(id);
    $('sheet-title').textContent = d.name;
    $('sheet-desc').textContent = li.querySelector('.desc').textContent;
    var por = li.querySelector('.portion'); $('sheet-portion').textContent = por ? por.textContent : '';
    $('sheet-price').textContent = brl(d.price);
    var v = $('viewer'); v.innerHTML = '';
    if (d.img) {
      var img = document.createElement('img');
      img.src = d.img; img.alt = d.name; v.appendChild(img);
      if (d.size) { var s = document.createElement('span'); s.className = 'size'; s.textContent = tx(T.size, null, d.size); v.appendChild(s); }
      v.style.display = '';
    } else { v.style.display = 'none'; }
    var acts = $('sheet-actions'); acts.innerHTML = '';
    if (d.model && cfg.arm) {
      var b = document.createElement('button');
      b.className = 'btn'; b.type = 'button'; b.setAttribute('data-3d', '');
      b.innerHTML = '<svg class="ico" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3 4 7.5v9L12 21l8-4.5v-9L12 3Zm0 0v18M4 7.5l8 4.5 8-4.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/></svg> ';
      b.appendChild(document.createTextNode(T.view3d));
      b.onclick = function () { show3d(d, b); };
      acts.appendChild(b);
    }
    if (d.soldOut) {
      var so = document.createElement('p'); so.className = 'soldout-tag'; so.textContent = T.soldOut; acts.appendChild(so);
    } else if (cfg.modeA) {
      var a = document.createElement('button');
      a.className = d.model && cfg.arm ? 'btn ghost' : 'btn'; a.type = 'button'; a.textContent = T.add;
      a.onclick = function () { addToCart(d.id); };
      acts.appendChild(a);
    }
    showSheet(sheet);
  }

  function loadViewer(cb) {
    if (viewerLoaded) return cb();
    // model-viewer reads these from self.ModelViewerElement when its module runs (default: www.gstatic.com)
    window.ModelViewerElement = window.ModelViewerElement || {};
    window.ModelViewerElement.dracoDecoderLocation = '/static/vendor/draco/1.5.6/';
    window.ModelViewerElement.ktx2TranscoderLocation = '/static/vendor/basis/';
    var s = document.createElement('script');
    s.type = 'module';
    s.src = '/static/vendor/model-viewer/4.0.0/model-viewer.min.js'; // npm @google/model-viewer@4.0.0, byte-identical
    s.onload = function () { viewerLoaded = true; cb(); };
    s.onerror = function () { cb(new Error('load')); };
    document.head.appendChild(s);
  }

  // Phones without 3D (old browsers, no WebGL): a 24-frame turntable rendered in Blender.
  function showSpin(d) {
    setTier('photo');
    var img = $('viewer').querySelector('img');
    if (img) { img.src = '/static/spins/' + d.model + '.webp'; img.alt = tx(T.spinning, d.name); }
    track('view3d', d.id, 0);
  }

  function show3d(d, btn) {
    if (!modules) { showSpin(d); return; }
    btn.disabled = true;
    var v = $('viewer'), started = Date.now();
    var msg = document.createElement('p'); msg.className = 'loading'; msg.textContent = T.loading; v.appendChild(msg);
    loadViewer(function (err) {
      if (err) { msg.parentNode && msg.parentNode.removeChild(msg); showSpin(d); btn.disabled = false; return; }
      var mv = document.createElement('model-viewer');
      mv.setAttribute('src', '/static/models/' + d.model + '.glb');
      mv.setAttribute('poster', '/static/posters/' + d.model + '.webp');
      mv.setAttribute('ios-src', '/static/models/' + d.model + '.usdz'); // own USDZ: Blender export, ARKit-validated
      mv.setAttribute('alt', tx(T.in3d, d.name));
      mv.setAttribute('ar', '');
      mv.setAttribute('ar-modes', 'webxr scene-viewer quick-look');
      mv.setAttribute('ar-scale', 'fixed'); // real size, never enlarged
      mv.setAttribute('ar-placement', 'floor');
      mv.setAttribute('camera-controls', '');
      mv.setAttribute('touch-action', 'pan-y');
      mv.setAttribute('auto-rotate', '');
      mv.setAttribute('shadow-intensity', '1');
      mv.setAttribute('environment-image', 'neutral');
      var arBtn = document.createElement('button');
      arBtn.setAttribute('slot', 'ar-button'); arBtn.className = 'btn'; arBtn.type = 'button';
      arBtn.style.cssText = 'position:absolute;right:12px;bottom:12px';
      arBtn.textContent = T.ar;
      arBtn.onclick = function () { track('ar_launch', d.id); arLeftAt = Date.now(); flush(true); };
      mv.appendChild(arBtn);
      mv.addEventListener('load', function () {
        if (msg.parentNode) msg.parentNode.removeChild(msg);
        track('view3d', d.id, Date.now() - started);
        var tier = mv.canActivateAR ? (isAndroid ? 'scene-viewer' : isIOS ? 'quick-look' : 'webxr') : '3d';
        setTier(tier);
        if (!mv.canActivateAR) arBtn.style.display = 'none';
        var help = document.createElement('p'); help.className = 'helper';
        help.innerHTML = '<svg class="ico" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 12a8 8 0 1 1-2.3-5.6M20 4v4.5h-4.5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg> ';
        help.appendChild(document.createTextNode(T.rotate));
        var hadFocus = document.activeElement === btn || document.activeElement === document.body;
        if (btn.parentNode) btn.parentNode.replaceChild(help, btn);
        if (hadFocus && openSheetEl === sheet) focusEl(mv);
      });
      mv.addEventListener('error', function () { v.innerHTML = '<img alt="">'; showSpin(d); });
      var size = v.querySelector('.size');
      v.innerHTML = ''; v.appendChild(mv); if (size) v.appendChild(size); v.appendChild(msg);
    });
  }

  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'visible' && arLeftAt && current) {
      track('ar_return', current.id, Math.round((Date.now() - arLeftAt) / 1000)); arLeftAt = 0;
    }
  });

  document.addEventListener('click', function (e) {
    var el = e.target;
    while (el && el !== document) {
      if (el.getAttribute && el.getAttribute('data-open')) { openDish(+el.getAttribute('data-open')); return; }
      if (el.getAttribute && el.getAttribute('data-open3d')) {
        // The card's 3D chip: open the dish and go straight to 3D.
        openDish(+el.getAttribute('data-open3d'));
        var b3 = $('sheet-actions').querySelector('[data-3d]'); if (b3) b3.click();
        return;
      }
      if (el.hasAttribute && el.hasAttribute('data-close')) { closeTop(); return; }
      el = el.parentNode;
    }
  });
  // Tap on the dark backdrop (outside the card) closes the open sheet.
  var sheets = document.querySelectorAll('.sheet');
  for (var si = 0; si < sheets.length; si++) sheets[si].addEventListener('click', function (e) { if (e.target === this) closeTop(); });
  document.addEventListener('keydown', function (e) { if (e.keyCode === 27) closeTop(); });

  // Category chips scroll to the section below the sticky bars, without adding history entries.
  var chips = document.querySelectorAll('.chips a');
  for (var ci = 0; ci < chips.length; ci++) chips[ci].addEventListener('click', function (e) {
    var target = document.getElementById(decodeURIComponent(this.getAttribute('href').slice(1)));
    if (!target) return;
    e.preventDefault();
    var bars = 0, fixed = document.querySelectorAll('.top,.chips');
    for (var k = 0; k < fixed.length; k++) bars = Math.max(bars, fixed[k].getBoundingClientRect().bottom);
    var y = target.getBoundingClientRect().top + (window.pageYOffset || document.documentElement.scrollTop) - bars - 8;
    try { window.scrollTo({ top: y, behavior: 'smooth' }); } catch (x) { window.scrollTo(0, y); }
  });

  /* ---------- mode A: cart ---------- */
  // MAXQ: the most of one dish per order (the order API refuses more, worker/src/lib.rs)
  var CK = 'mv_cart_' + cfg.r + '_' + cfg.t, cart = {}, pendingOid = null, MAXQ = 20;
  try { cart = JSON.parse(sessionStorage.getItem(CK) || '{}'); } catch (e) {}
  // A cart kept from before a reload: dishes that sold out since (or left the menu) are dropped.
  for (var cid in cart) if (!dishes[cid] || dishes[cid].soldOut || !(cart[cid] > 0)) delete cart[cid]; else if (cart[cid] > MAXQ) cart[cid] = MAXQ;
  function saveCart() { try { sessionStorage.setItem(CK, JSON.stringify(cart)); } catch (e) {} renderCart(); }
  function addToCart(id) { cart[id] = Math.min(MAXQ, (cart[id] || 0) + 1); track('add_cart', id); saveCart(); closeTop(); toast(tx(T.added, dishes[id].name)); }
  function renderCart() {
    var btn = $('cart-btn'); if (!btn) return;
    var n = 0, total = 0, ul = $('cart-lines'); ul.innerHTML = '';
    for (var id in cart) {
      if (!cart[id] || !dishes[id]) continue;
      n += cart[id]; total += cart[id] * dishes[id].price;
      var li = document.createElement('li');
      li.innerHTML = '<span></span><span class="qty"><button type="button" data-d="-1">−</button><b></b><button type="button" data-d="1">+</button></span>';
      li.firstChild.textContent = dishes[id].name;
      li.querySelector('b').textContent = cart[id];
      var qb = li.querySelectorAll('button'); qb[0].setAttribute('aria-label', T.less); qb[1].setAttribute('aria-label', T.more);
      // at the limit "+" says so but stays focusable (a disabled button would drop the keyboard
      // onto "−", and the next Enter would take one away)
      qb[1].setAttribute('aria-disabled', cart[id] >= MAXQ ? 'true' : 'false');
      (function (id) {
        var bs = li.querySelectorAll('button');
        for (var k = 0; k < bs.length; k++) bs[k].onclick = function () {
          var dd = this.getAttribute('data-d');
          if (dd === '1' && cart[id] >= MAXQ) return;
          cart[id] = Math.min(MAXQ, cart[id] + +dd); if (cart[id] <= 0) delete cart[id]; saveCart();
          // the list is rebuilt: keep the keyboard on the same control (Send if the line is gone)
          var row = $('cart-lines').querySelector('li[data-id="' + id + '"]');
          focusEl(row ? row.querySelector('button[data-d="' + dd + '"]') : $('send'));
        };
      })(id);
      li.setAttribute('data-id', id);
      ul.appendChild(li);
    }
    btn.hidden = n === 0; btn.textContent = tx(T.viewOrder, null, n);
    $('cart-total').textContent = brl(total);
  }
  // The order API names a sold-out dish in Portuguese ("esgotado:<name>"): show it in the page's language.
  function soldName(txt) {
    var pt = (txt || '').replace('esgotado:', '');
    for (var k in dishes) if ((dishes[k].pt || dishes[k].name) === pt) return dishes[k].name;
    return pt;
  }
  // The card of a dish that sold out while the page was open looks like the server renders it.
  function markSoldOut(id) {
    var li = document.querySelector('.dish[data-id="' + id + '"]');
    if (!li || /\bsoldout\b/.test(li.className)) return;
    li.className += ' soldout';
    var desc = li.querySelector('.desc'), tag = document.createElement('p');
    tag.className = 'soldout-tag'; tag.textContent = T.soldOut;
    if (desc && desc.parentNode) desc.parentNode.insertBefore(tag, desc.nextSibling);
  }
  if ($('cart-btn')) {
    $('cart-btn').onclick = function () { showSheet($('cart')); };
    $('send').onclick = function () {
      var lines = [];
      for (var id in cart) if (cart[id] > 0) lines.push({ d: +id, q: cart[id] });
      if (!lines.length) return;
      var b = this; b.disabled = true;
      var oid = pendingOid || (pendingOid = uid()); // same id on retry: no duplicate orders
      post('/api/orders', { id: oid, r: cfg.r, s: cfg.sid, t: cfg.t, k: cfg.k, lines: lines }, function () {
        track('order'); pendingOid = null; cart = {}; saveCart(); closeTop(); b.disabled = false; flush();
        toast(T.sent); follow('order', oid, 'novo');
      }, function (st, txt) {
        b.disabled = false;
        if (st === 409) {
          // that dish sold out a moment ago: take it out of the order (and mark it on the menu),
          // so the next tap on Send goes through with the rest
          var pt = (txt || '').replace('esgotado:', '');
          for (var sk in dishes) if ((dishes[sk].pt || dishes[sk].name) === pt) { dishes[sk].soldOut = true; delete cart[sk]; markSoldOut(sk); }
          pendingOid = null; saveCart();
          toast(tx(T.soldOutNow, soldName(txt)));
        } else toast(T.offline);
      });
    };
    renderCart();
  }

  /* ---------- live status of this phone's call and order ----------
     Polls /api/status (one row read per item) every 5 s, only while something is open, never
     while the tab is hidden, and gives up after 30 min. Ids live in sessionStorage, so a reload
     keeps the tracker. */
  var TK = 'mv_track_' + cfg.r + '_' + cfg.t, followed = {}, timer = null;
  var POLL_MS = 5000, MAX_MS = 30 * 60000;
  var CALL = ['novo', 'visto', 'a_caminho', 'feito'];
  var ORDER = ['novo', 'confirmado', 'preparando', 'pronto', 'a_caminho', 'entregue'];
  // order status -> dot (Recebido · Confirmado · Preparando · Pronto · Entregue)
  var ORDER_DOT = { novo: 0, confirmado: 1, visto: 1, preparando: 2, pronto: 3, a_caminho: 3, entregue: 4 };
  try { followed = JSON.parse(sessionStorage.getItem(TK) || '{}') || {}; } catch (e) {}
  function saveTrack() { try { sessionStorage.setItem(TK, JSON.stringify(followed)); } catch (e) {} }
  function isFinal(k, s) { return k === 'call' ? s === 'feito' : s === 'entregue'; }
  function isOpen(k) { var it = followed[k]; return !!(it && !isFinal(k, it.s) && !it.stale); }
  function anyOpen() { return isOpen('call') || isOpen('order'); }
  function get(url, ok, fail) {
    var x = new XMLHttpRequest();
    x.open('GET', url, true);
    x.onreadystatechange = function () {
      if (x.readyState !== 4) return;
      if (x.status >= 200 && x.status < 300) ok(x.responseText); else fail();
    };
    x.send(null);
  }
  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }
  var callLabel = $('call') ? $('call').textContent : '';
  function renderTrack() {
    var box = $('track');
    if (!box) return;
    box.innerHTML = '';
    var kinds = ['call', 'order'], shown = 0;
    for (var i = 0; i < kinds.length; i++) {
      var k = kinds[i], it = followed[k];
      if (!it) continue;
      shown++;
      var steps = k === 'call' ? T.callSteps : T.orderSteps;
      var dot = k === 'call' ? CALL.indexOf(it.s) : ORDER_DOT[it.s];
      if (dot == null || dot < 0) dot = 0;
      var msgs = k === 'call' ? T.callMsg : T.orderMsg;
      var mi = k === 'call' ? CALL.indexOf(it.s) : ORDER.indexOf(it.s === 'visto' ? 'confirmado' : it.s);
      var done = isFinal(k, it.s);
      var card = el('div', 'trk' + (done ? ' done' : '') + (it.stale ? ' stale' : ''));
      card.setAttribute('data-kind', k); card.setAttribute('data-s', it.s);
      var head = el('div', 'trk-top');
      head.appendChild(el('b', 'trk-t', k === 'call' ? T.yourCall : T.yourOrder));
      head.appendChild(el('span', 'trk-msg', it.stale && !done ? T.stale : tx(msgs[mi < 0 ? 0 : mi], null, cfg.t)));
      if (done || it.stale) {
        var x = el('button', 'trk-x');
        x.type = 'button'; x.setAttribute('aria-label', T.close); x.setAttribute('data-k', k);
        x.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>';
        x.onclick = function () { delete followed[this.getAttribute('data-k')]; saveTrack(); renderTrack(); };
        head.appendChild(x);
      }
      card.appendChild(head);
      var ol = el('ol', 'steps');
      for (var j = 0; j < steps.length; j++) {
        var li = el('li', j < dot || done ? 'past' : j === dot ? 'cur' : '');
        li.appendChild(el('i'));
        li.appendChild(el('span', null, steps[j]));
        if (j === dot && !done) li.setAttribute('aria-current', 'step');
        ol.appendChild(li);
      }
      card.appendChild(ol);
      box.appendChild(card);
    }
    box.hidden = !shown;
    var cb = $('call');
    if (cb) {
      var busy = isOpen('call');
      cb.disabled = busy; cb.textContent = busy ? T.callSent : callLabel;
      cb.className = busy ? 'btn ghost sent' : 'btn ghost';
    }
    // keep the end of the menu reachable above the taller bar
    var wrap = document.querySelector('.wrap');
    if (wrap) wrap.style.paddingBottom = shown ? ($('bar').offsetHeight + 24) + 'px' : '';
  }
  function schedule(ms) {
    clearTimeout(timer); timer = null;
    if (anyOpen() && document.visibilityState !== 'hidden') timer = setTimeout(pollStatus, ms == null ? POLL_MS : ms);
  }
  function pollStatus() {
    timer = null;
    var now = Date.now(), changed = false, k;
    for (k in followed) if (isOpen(k) && now - followed[k].at > MAX_MS) { followed[k].stale = true; changed = true; }
    if (changed) { saveTrack(); renderTrack(); }
    if (!anyOpen()) return;
    var qs = [];
    if (isOpen('call')) qs.push('call=' + encodeURIComponent(followed.call.id));
    if (isOpen('order')) qs.push('order=' + encodeURIComponent(followed.order.id));
    get('/api/status?' + qs.join('&'), function (txt) {
      var r = {}, moved = false;
      try { r = JSON.parse(txt); } catch (e) {}
      for (var k in { call: 1, order: 1 }) {
        if (!isOpen(k) || !(k in r)) continue;
        if (r[k] == null) { delete followed[k]; moved = true; continue; } // gone (e.g. demo reset)
        if (r[k] !== followed[k].s) { followed[k].s = r[k]; moved = true; }
      }
      if (moved) {
        saveTrack(); renderTrack();
        // browsers refuse (and log an error) until the page was tapped, e.g. after a reload
        try { if (tapped && navigator.vibrate) navigator.vibrate(120); } catch (e) {}
      }
      schedule();
    }, function () { schedule(); });
  }
  var tapped = false;
  document.addEventListener('pointerdown', function () { tapped = true; }, true);
  document.addEventListener('keydown', function () { tapped = true; }, true);
  function follow(k, id, s) {
    followed[k] = { id: id, s: s || 'novo', at: Date.now() };
    saveTrack(); renderTrack(); schedule();
  }
  document.addEventListener('visibilitychange', function () {
    if (document.visibilityState === 'hidden') { clearTimeout(timer); timer = null; }
    else if (anyOpen()) schedule(0);
  });
  renderTrack();
  if (anyOpen()) schedule(0); // after a reload: refresh right away

  /* ---------- call the waiter ---------- */
  if ($('call')) $('call').onclick = function () {
    var b = this; b.disabled = true; track('call_waiter');
    post('/api/call', { id: uid(), r: cfg.r, t: cfg.t, k: cfg.k }, function (txt) {
      var r = {}; try { r = JSON.parse(txt); } catch (e) {}
      toast(tx(T.called, null, cfg.t));
      if (r.id) follow('call', r.id, r.s); else b.disabled = false;
    }, function () { b.disabled = false; toast(T.offline); });
  };
})();
