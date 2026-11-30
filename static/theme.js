/* Light / dark / auto theme. Loaded in <head> without defer so the theme is set before first
   paint (no inline script: the CSP allows only 'self'). Choice kept in localStorage; "auto"
   follows the device (prefers-color-scheme). The "Idioma e tema" popover (static/settings.js)
   changes it through window.mvTheme. ES5. */
(function () {
  var KEY = 'mv:theme', root = document.documentElement;
  var PREFS = { auto: 1, light: 1, dark: 1 };
  var mq = window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null;
  var pref = read();

  function read() {
    var v = null;
    try { v = localStorage.getItem(KEY); } catch (e) { /* storage blocked */ }
    return PREFS[v] ? v : 'auto';
  }
  function apply() {
    var dark = pref === 'dark' || (pref === 'auto' && !!(mq && mq.matches));
    root.setAttribute('data-theme', dark ? 'dark' : 'light');
    root.setAttribute('data-theme-pref', pref);
    var meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.setAttribute('content', dark ? '#14180f' : '#f4efe4');
  }
  apply();

  window.mvTheme = {
    get: function () { return pref; },
    set: function (v) {
      if (!PREFS[v]) return;
      pref = v;
      try { if (v === 'auto') localStorage.removeItem(KEY); else localStorage.setItem(KEY, v); } catch (err) { /* storage blocked: this page only */ }
      apply();
    }
  };

  if (mq) {
    var onChange = function () { if (pref === 'auto') apply(); };
    if (mq.addEventListener) mq.addEventListener('change', onChange); else if (mq.addListener) mq.addListener(onChange);
  }
  // another tab changed it
  window.addEventListener('storage', function (e) { if (e.key === KEY) { pref = read(); apply(); } });
})();
