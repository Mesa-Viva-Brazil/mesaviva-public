/* "Idioma e tema": the header button on every page opens a small popover with the language
   (PT, EN, ES) and the appearance (auto, light, dark). Markup: `settings` in worker/src/pages.rs.
   - Language: saved in the `mv_lang` cookie (the same one the server sets for `?lang=`), then
     the page reloads without `?lang=` so the cookie decides.
   - Appearance: applied at once through window.mvTheme (static/theme.js), kept in localStorage.
   Escape or a click/focus outside closes it; Escape returns focus to the button. ES5, no deps. */
(function () {
  var root = document.querySelector('[data-set]');
  if (!root) return;
  var btn = root.querySelector('.set-btn'), pop = root.querySelector('.set-pop');
  var CODES = { pt: 1, en: 1, es: 1 };

  function cookieLang() {
    var m = /(?:^|;\s*)mv_lang=([A-Za-z]{2})/.exec(document.cookie || '');
    var v = m && m[1].toLowerCase();
    return v && CODES[v] ? v : null;
  }
  // Same order as the server (cookie > Accept-Language > pt); the browser's languages stand in
  // for Accept-Language on pages that don't say which language the visitor uses.
  function browserLang() {
    var ls = navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language || ''];
    for (var i = 0; i < ls.length; i++) {
      var p = String(ls[i]).split(/[-_]/)[0].toLowerCase();
      if (CODES[p]) return p;
    }
    return 'pt';
  }
  var cur = root.getAttribute('data-lang') || cookieLang() || browserLang();

  function themePref() {
    return window.mvTheme ? window.mvTheme.get() : (document.documentElement.getAttribute('data-theme-pref') || 'auto');
  }
  function mark(attr, val) {
    var bs = pop.querySelectorAll('[' + attr + ']');
    for (var i = 0; i < bs.length; i++) bs[i].setAttribute('aria-checked', bs[i].getAttribute(attr) === val ? 'true' : 'false');
  }
  function sync() {
    mark('data-set-lang', cur);
    mark('data-set-theme', themePref());
    var code = root.querySelector('.set-code');
    if (code && !code.textContent) code.textContent = cur.toUpperCase();
  }
  sync();

  function isOpen() { return !pop.hidden; }
  // keep the popover inside the viewport (the button is not always at the right edge)
  function place() {
    pop.style.right = '';
    var r = pop.getBoundingClientRect(), vw = document.documentElement.clientWidth || window.innerWidth;
    if (r.left < 8) pop.style.right = (r.left - 8) + 'px';
    else if (r.right > vw - 8) pop.style.right = (r.right - vw + 8) + 'px';
  }
  function open() {
    sync();
    pop.hidden = false;
    btn.setAttribute('aria-expanded', 'true');
    place();
    var f = pop.querySelector('[aria-checked="true"]') || pop.querySelector('button');
    if (f) f.focus();
  }
  function close(focusBtn) {
    if (!isOpen()) return;
    pop.hidden = true;
    btn.setAttribute('aria-expanded', 'false');
    if (focusBtn) btn.focus();
  }

  function setLang(l) {
    document.cookie = 'mv_lang=' + l + '; Path=/; Max-Age=31536000; SameSite=Lax' + (location.protocol === 'https:' ? '; Secure' : '');
    if (l === cur) { close(true); return; }
    var q = location.search.replace(/^\?/, '').split('&'), keep = [];
    for (var i = 0; i < q.length; i++) if (q[i] && !/^lang=/.test(q[i])) keep.push(q[i]);
    var url = location.pathname + (keep.length ? '?' + keep.join('&') : '');
    if (url === location.pathname + location.search) location.reload();
    else location.replace(url + location.hash);
  }

  function closest(el, attr) {
    while (el && el !== pop) { if (el.hasAttribute && el.hasAttribute(attr)) return el; el = el.parentNode; }
    return null;
  }

  btn.addEventListener('click', function () { if (isOpen()) close(false); else open(); });
  pop.addEventListener('click', function (e) {
    var t = closest(e.target, 'data-set-theme');
    if (t) {
      if (window.mvTheme) window.mvTheme.set(t.getAttribute('data-set-theme'));
      sync();
      return;
    }
    var l = closest(e.target, 'data-set-lang');
    if (l) setLang(l.getAttribute('data-set-lang'));
  });
  document.addEventListener('click', function (e) { if (isOpen() && !root.contains(e.target)) close(false); });
  document.addEventListener('focusin', function (e) { if (isOpen() && !root.contains(e.target)) close(false); });
  window.addEventListener('resize', function () { if (isOpen()) place(); });
  // Capture phase on window: Escape closes only the popover (the menu's own Escape handler,
  // which closes dish sheets, must not also run).
  window.addEventListener('keydown', function (e) {
    if (!isOpen()) return;
    var k = e.key, kc = e.keyCode;
    if (k === 'Escape' || k === 'Esc' || kc === 27) {
      e.preventDefault(); e.stopPropagation();
      close(true);
      return;
    }
    // arrow keys move between the options of a group (Enter / Space picks)
    var group = e.target && e.target.parentNode;
    if (!group || !pop.contains(group) || group.getAttribute('role') !== 'radiogroup') return;
    var step = (k === 'ArrowRight' || k === 'Right' || k === 'ArrowDown' || k === 'Down' || kc === 39 || kc === 40) ? 1
      : (k === 'ArrowLeft' || k === 'Left' || k === 'ArrowUp' || k === 'Up' || kc === 37 || kc === 38) ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    var bs = group.querySelectorAll('button'), i = 0;
    for (; i < bs.length; i++) if (bs[i] === e.target) break;
    bs[(i + step + bs.length) % bs.length].focus();
  }, true);
  // theme changed in another tab
  window.addEventListener('storage', function (e) { if (e.key === 'mv:theme') sync(); });
})();
