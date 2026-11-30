/* Mesa Viva landing page (/): motion clip that dissolves into the table QR, "Pratos da casa" coverflow,
   falling line sketches. ES5 for old Android, like menu.js.
   Ported from Pôr do Sol (motionqr.js, fx.js coverflow, treats.js). The QR itself is the server-rendered
   SVG from worker/src/qr.rs; the canvas only animates from the video frame into that same bitmap. */
(function () {
  'use strict';
  var reduced = !!(window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches);
  var raf = window.requestAnimationFrame || function (f) { return setTimeout(f, 16); };
  var caf = window.cancelAnimationFrame || clearTimeout;
  function now() { return window.performance && performance.now ? performance.now() : Date.now(); }
  function clamp(v) { return v < 0 ? 0 : v > 1 ? 1 : v; }
  function ease(t) { return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2; }
  function list(nl) { return Array.prototype.slice.call(nl); }
  function closest(el, sel) {
    for (; el && el.nodeType === 1; el = el.parentNode) {
      var m = el.matches || el.webkitMatchesSelector || el.msMatchesSelector;
      if (m && m.call(el, sel)) return el;
    }
    return null;
  }

  // ---------- Motion QR ----------
  function motionQR(el) {
    var video = el.querySelector('.mq-v'), cv = el.querySelector('.mq-c'), qrBox = el.querySelector('.mq-qr');
    var ctx = cv && cv.getContext ? cv.getContext('2d') : null;
    var n = +el.getAttribute('data-qr-n'), bits = el.getAttribute('data-qr-bits') || '';
    var QUIET = 4, N = n + QUIET * 2, DARK = [38, 48, 27], LIGHT = [255, 253, 249];
    var labelMotion = el.getAttribute('aria-label');
    var labelQR = el.getAttribute('data-label-qr') || 'QR code do cardápio. Aponte a câmera do celular. Ative para voltar ao vídeo';
    var poster = new Image(); poster.src = video.getAttribute('poster');
    var snap = document.createElement('canvas'), tiny = document.createElement('canvas');
    var t = 0, target = 0, frame = 0, last = 0, geo = null, samp = null, visible = true, r, c;

    // what each cell ends as: the QR bitmap, with the light disc for the mark (same maths as qr.rs)
    var dark = [], mid = N / 2, hole = N * 0.118 * 1.16;
    for (r = 0; r < N; r++) for (c = 0; c < N; c++) {
      var qr = r - QUIET, qc = c - QUIET;
      var on = qr >= 0 && qc >= 0 && qr < n && qc < n && bits.charAt(qr * n + qc) === '1';
      if (Math.sqrt(Math.pow(c + 0.5 - mid, 2) + Math.pow(r + 0.5 - mid, 2)) < hole) on = false;
      dark.push(on);
    }

    function play() {
      if (reduced || target || !visible || document.hidden) return;
      var p = video.play(); if (p && p.catch) p.catch(function () {});
    }
    function capture() {
      var dpr = Math.max(1.5, Math.min(window.devicePixelRatio || 1, 2.5));
      var W = Math.round(el.clientWidth * dpr), H = Math.round(el.clientHeight * dpr);
      cv.width = snap.width = W; cv.height = snap.height = H;
      var src = video, mw = video.videoWidth, mh = video.videoHeight;
      if (!mw || video.readyState < 2) { src = poster; mw = poster.naturalWidth; mh = poster.naturalHeight; }
      var sx = snap.getContext('2d');
      sx.fillStyle = 'rgb(' + LIGHT + ')'; sx.fillRect(0, 0, W, H);
      if (mw) { var k = Math.max(W / mw, H / mh); try { sx.drawImage(src, (W - mw * k) / 2, (H - mh * k) / 2, mw * k, mh * k); } catch (e) {} }
      // where the SVG code sits inside the tile, in canvas pixels
      var er = el.getBoundingClientRect(), qb = qrBox.getBoundingClientRect(), s = W / er.width;
      geo = { W: W, H: H, ox: (qb.left - er.left) * s, oy: (qb.top - er.top) * s, side: qb.width * s };
      geo.cell = geo.side / N;
      tiny.width = tiny.height = N;
      var tx = tiny.getContext('2d');
      try { tx.drawImage(snap, geo.ox, geo.oy, geo.side, geo.side, 0, 0, N, N); samp = tx.getImageData(0, 0, N, N).data; } catch (e) { samp = null; }
    }
    function draw() {
      var g = geo, a = ease(clamp(t / 0.3)), half = N / 2, i, k, d, s, tg;
      ctx.globalAlpha = 1; ctx.drawImage(snap, 0, 0);
      ctx.fillStyle = 'rgba(' + LIGHT + ',' + ease(clamp(t / 0.55)).toFixed(3) + ')'; ctx.fillRect(0, 0, g.W, g.H); // wash the frame out
      ctx.globalAlpha = a;                                                                                 // mosaic fades in...
      for (r = 0; r < N; r++) for (c = 0; c < N; c++) {
        d = Math.sqrt((r - half) * (r - half) + (c - half) * (c - half)) / (half * 1.42);
        k = ease(clamp((t - 0.28 - d * 0.3) / 0.36));                                                    // ...then each tile settles
        i = (r * N + c) * 4; tg = dark[r * N + c] ? DARK : LIGHT;
        s = samp ? [samp[i], samp[i + 1], samp[i + 2]] : LIGHT;
        ctx.fillStyle = 'rgb(' + ((s[0] + (tg[0] - s[0]) * k) | 0) + ',' + ((s[1] + (tg[1] - s[1]) * k) | 0) + ',' + ((s[2] + (tg[2] - s[2]) * k) | 0) + ')';
        ctx.fillRect(g.ox + c * g.cell - 0.3, g.oy + r * g.cell - 0.3, g.cell + 0.6, g.cell + 0.6);
      }
      ctx.globalAlpha = 1;
      qrBox.style.opacity = ease(clamp((t - 0.82) / 0.18)).toFixed(3);                                  // the real SVG (rounded finders, mark) lands on top
    }
    function finish() {
      caf(frame); cv.hidden = true; qrBox.style.opacity = '';
      if (target) el.classList.add('qr-on'); else { el.classList.remove('qr-on'); play(); }
    }
    function step() {
      var tm = now(), dt = Math.min(0.1, (tm - last) / 1000); last = tm;
      t = clamp(t + (target > t ? 1 : -1) * dt / 1.2);
      draw();
      if (t !== target) frame = raf(step); else finish();
    }
    function setMode(qrMode, instant) {
      var want = qrMode ? 1 : 0;
      if (want === target) return;
      target = want;
      el.classList[target ? 'add' : 'remove']('is-qr');
      el.setAttribute('aria-pressed', target ? 'true' : 'false');
      el.setAttribute('aria-label', target ? labelQR : labelMotion);
      if (target) video.pause();
      if (instant || reduced || !ctx || !n) { t = target; finish(); return; }
      if ((target && t === 0) || (!target && t === 1)) capture();
      if (!geo) capture();
      el.classList.remove('qr-on'); cv.hidden = false;
      caf(frame); last = now(); frame = raf(step);
    }
    function toggle() { setMode(!target); }

    el.addEventListener('click', toggle);
    el.addEventListener('keydown', function (e) {
      if (e.key === 'Enter' || e.key === ' ' || e.key === 'Spacebar' || e.keyCode === 13 || e.keyCode === 32) { e.preventDefault(); toggle(); }
    });
    if (window.IntersectionObserver) {
      new IntersectionObserver(function (es) {
        visible = es[es.length - 1].isIntersecting;
        if (visible) play(); else video.pause();
      }).observe(el);
    }
    document.addEventListener('visibilitychange', function () { if (document.hidden) video.pause(); else play(); });

    if (reduced) setMode(true, true); // reduced motion: the QR, still
    else play();
    el.mq = { setMode: setMode, mode: function () { return target ? 'qr' : 'motion'; } };
  }

  // ---------- "Pratos da casa" coverflow ----------
  function coverflow(root) {
    var stage = root.querySelector('.cf-stage'), items = list(root.querySelectorAll('.cf-item'));
    var dots = list(root.querySelectorAll('.cf-dots i')), live = root.querySelector('.cf-live'), n = items.length;
    if (n < 2) return;
    root.classList.add('on');
    var idx = 0, timer = null, downX = null, downY = 0, swiped = false;

    function lay(announce) {
      var sw = stage.clientWidth, iw = items[0].offsetWidth;
      var step = Math.max(sw < 520 ? 46 : 90, Math.min(iw * 0.62, (sw - iw) / 2 / 1.45));
      items.forEach(function (el, i) {
        var o = i - idx; if (o > n / 2) o -= n; if (o < -n / 2) o += n;
        var a = Math.abs(o), tr = 'translateX(' + (o * step).toFixed(1) + 'px) translateZ(' + (-a * 150) + 'px) rotateY(' + (o * -30) + 'deg)';
        el.style.webkitTransform = tr; el.style.transform = tr;
        el.style.zIndex = 10 - a; el.style.opacity = a > 2 ? 0 : 1; el.style.pointerEvents = a > 2 ? 'none' : '';
        el.style.filter = a ? 'brightness(' + (1 - a * 0.1) + ')' : '';
        el.classList[o ? 'remove' : 'add']('cur');
        el.tabIndex = o ? -1 : 0;
        if (dots[i]) dots[i].classList[o ? 'remove' : 'add']('on');
      });
      root.setAttribute('data-index', idx);
      if (announce && live) live.textContent = (idx + 1) + (root.getAttribute('data-of') || ' de ') + n + ': ' + items[idx].querySelector('b').textContent;
    }
    function go(i) { idx = ((i % n) + n) % n; lay(true); }
    function stop() { if (timer) { clearInterval(timer); timer = null; } }

    root.addEventListener('click', function (e) {
      var g = closest(e.target, '[data-go]');
      if (g) { stop(); go(idx + (+g.getAttribute('data-go'))); return; }
      var it = closest(e.target, '.cf-item');
      if (!it) return;
      var i = +it.getAttribute('data-i');
      if (swiped || i !== idx) { e.preventDefault(); stop(); if (!swiped) go(i); }
    });
    root.addEventListener('dragstart', function (e) { e.preventDefault(); });
    function down(x, y) { downX = x; downY = y; swiped = false; }
    function up(x, y) {
      if (downX === null) return;
      var dx = x - downX, dy = y - downY; downX = null;
      if (Math.abs(dx) > 40 && Math.abs(dx) > Math.abs(dy)) {
        swiped = true; stop(); go(idx + (dx < 0 ? 1 : -1));
        setTimeout(function () { swiped = false; }, 80);
      }
    }
    if (window.PointerEvent) {
      stage.addEventListener('pointerdown', function (e) { down(e.clientX, e.clientY); });
      stage.addEventListener('pointerup', function (e) { up(e.clientX, e.clientY); });
      stage.addEventListener('pointercancel', function () { downX = null; });
    } else {
      stage.addEventListener('touchstart', function (e) { down(e.touches[0].clientX, e.touches[0].clientY); });
      stage.addEventListener('touchend', function (e) { var p = e.changedTouches[0]; up(p.clientX, p.clientY); });
    }
    root.addEventListener('keydown', function (e) {
      var k = e.key || '', kc = e.keyCode;
      if (k === 'ArrowRight' || k === 'Right' || kc === 39) { e.preventDefault(); stop(); go(idx + 1); }
      else if (k === 'ArrowLeft' || k === 'Left' || kc === 37) { e.preventDefault(); stop(); go(idx - 1); }
      else if (k === 'Home') { e.preventDefault(); stop(); go(0); }
      else if (k === 'End') { e.preventDefault(); stop(); go(n - 1); }
    });
    root.addEventListener('focusin', stop);
    var hover = false;
    root.addEventListener('mouseenter', function () { hover = true; });
    root.addEventListener('mouseleave', function () { hover = false; });
    if (!reduced) timer = setInterval(function () { if (!document.hidden && !hover) { idx = (idx + 1) % n; lay(false); } }, 4500);
    var rt; window.addEventListener('resize', function () { clearTimeout(rt); rt = setTimeout(function () { lay(false); }, 120); });
    lay(false);
    // from now on moves animate (the first layout above is instant: no fan-out on load)
    raf(function () { raf(function () { root.classList.add('ready'); }); });
  }

  var mq = document.getElementById('mq'); if (mq) motionQR(mq);
  var cf = document.getElementById('cf'); if (cf) coverflow(cf);
})();
