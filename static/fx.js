/* Mesa Viva: pointer tilt with a soft glare on dish cards (menu) and KPI cards (dashboard).
   Ported from the Pôr do Sol site (fx.js, .tilt). ES5 on purpose, like menu.js.
   Desktop mouse only: off for touch, coarse pointers and prefers-reduced-motion.
   It only sets two CSS variables and a class; it never cancels or captures events,
   so taps, scrolling and the photo / 3D buttons behave exactly as without it. */
(function () {
  'use strict';
  var mm = window.matchMedia;
  if (!mm || !document.addEventListener) return;
  var fine = mm('(hover: hover) and (pointer: fine)');
  var reduced = mm('(prefers-reduced-motion: reduce)');
  var raf = window.requestAnimationFrame || function (f) { return setTimeout(f, 16); };

  var cur = null, pending = null, queued = false;

  function enabled() { return fine.matches && !reduced.matches; }

  // Nearest ancestor that is a tilt card (.dish or .kpi), without Element.closest.
  function cardOf(el) {
    while (el && el.nodeType === 1) {
      var c = ' ' + el.className + ' ';
      if (c.indexOf(' dish ') > -1 || c.indexOf(' kpi ') > -1) return el;
      el = el.parentNode;
    }
    return null;
  }

  function drop() {
    if (!cur) return;
    // Keep --px/--py so the glare fades out where it was; the transform eases back to flat.
    cur.className = cur.className.replace(/(^|\s)live(?=\s|$)/g, '');
    cur = null;
  }

  function paint() {
    queued = false;
    var p = pending; pending = null;
    if (!p) return;
    var el = cardOf(p.t);
    if (cur && cur !== el) drop();
    if (!el || !enabled()) return;
    var r = el.getBoundingClientRect();
    if (!r.width || !r.height) return;
    var x = Math.max(-1, Math.min(1, ((p.x - r.left) / r.width - 0.5) * 2));
    var y = Math.max(-1, Math.min(1, ((p.y - r.top) / r.height - 0.5) * 2));
    el.style.setProperty('--px', x.toFixed(3));
    el.style.setProperty('--py', y.toFixed(3));
    if (cur !== el) { cur = el; if ((' ' + el.className + ' ').indexOf(' live ') < 0) el.className += ' live'; }
  }

  function move(e) {
    if (e.pointerType && e.pointerType !== 'mouse') { drop(); return; }
    pending = { t: e.target, x: e.clientX, y: e.clientY };
    if (!queued) { queued = true; raf(paint); }
  }

  var evt = window.PointerEvent ? 'pointermove' : 'mousemove';
  document.addEventListener(evt, move, { passive: true });
  document.addEventListener(window.PointerEvent ? 'pointerdown' : 'mousedown', function (e) {
    if (e.pointerType && e.pointerType !== 'mouse') drop();
  }, { passive: true });
  document.documentElement.addEventListener('mouseleave', function () { pending = null; drop(); });
  window.addEventListener('blur', drop);
  window.addEventListener('scroll', function () { if (cur) { pending = null; drop(); } }, { passive: true });
})();
