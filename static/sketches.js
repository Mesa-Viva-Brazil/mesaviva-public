/* Falling line sketches (olive branch, cutlery, wine glass, plate, leaf, coffee cup): one faint
   fixed layer behind the page content, on the guest-facing pages (landing, diner menu, credits,
   login). Off for reduced motion; fewer and fainter on phones; on wide screens they stay in the
   margins beside the text column. ES5 for old Android, like menu.js. */
(function () {
  var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  var SKETCH = {
    olive: '<path d="M8 41C16 31 26 20 40 8"/><path d="M16 32c-6-1-9-5-9-10 6 0 9 4 9 10Z"/><path d="M16 32c1-6 5-9 10-9 0 6-4 9-10 9Z"/><path d="M26 21c-5-2-7-6-6-11 5 1 7 6 6 11Z"/><path d="M26 21c2-5 6-7 11-6-1 5-6 7-11 6Z"/><ellipse cx="11.5" cy="35" rx="3" ry="4" transform="rotate(-35 11.5 35)"/>',
    cutlery: '<path d="M13 6v11a4 4 0 0 0 8 0V6M17 6v9M17 21v21"/><path d="M33 42V6c5 3 7 10 7 18h-7"/>',
    wine: '<path d="M15 6h18c0 10-3 17-9 17S15 16 15 6Z"/><path d="M15.5 12h17M24 23v15M16 42h16"/>',
    plate: '<circle cx="24" cy="24" r="17"/><circle cx="24" cy="24" r="11"/><path d="M19 17.5a8 8 0 0 1 5-1.5"/>',
    leaf: '<path d="M10 38c0-16 10-28 28-28 0 18-12 28-28 28Z"/><path d="M10 38 26 22M18 30h6M22 26v-6"/>',
    cup: '<path d="M9 19h24v9a10 10 0 0 1-10 10h-4A10 10 0 0 1 9 28Z"/><path d="M33 22h3a5 5 0 0 1 0 10h-4M7 42h30M17 7c-2 3 2 5 0 8M25 7c-2 3 2 5 0 8"/>'
  };
  function sketches() {
    if (reduced) return;
    var keys = ['olive', 'cutlery', 'wine', 'plate', 'leaf', 'cup'];
    var w = window.innerWidth || 1000, phone = w < 700, count = phone ? 7 : 14;
    var gutter = (w - 980) / 2, wide = gutter >= 90; // wide screens: keep them in the margins beside the text column
    var out = '', i;
    for (i = 0; i < count; i++) {
      var size = (phone ? 34 : 44) + ((i * 7) % 4) * 9, left;
      if (wide) {
        var room = Math.max(1, gutter - size - 12), px = (i * 53) % room + 6;
        left = ((i % 2 ? w - gutter + px : px) / w) * 100;
      } else {
        left = (3 + ((i * 7) % count) * (90 / count) + ((i * 13) % 5)) % 92;
      }
      var dur = 26 + ((i * 5) % 6) * 4, delay = -(i * (dur / count) + (i % 3) * 2.3);
      out += '<svg viewBox="0 0 48 48" focusable="false"' + (i % 3 === 1 ? ' class="alt"' : '') +
        ' style="left:' + left.toFixed(1) + '%;width:' + size + 'px;height:' + size + 'px;animation-duration:' + dur + 's,' + (dur / 3.4).toFixed(1) +
        's;animation-delay:' + delay.toFixed(1) + 's,' + (delay / 2).toFixed(1) + 's;--r:' + (i % 2 ? '' : '-') + (18 + i * 7) + 'deg">' +
        SKETCH[keys[(i * 5) % keys.length]] + '</svg>';
    }
    var box = document.createElement('div');
    box.className = 'sketches'; box.setAttribute('aria-hidden', 'true'); box.innerHTML = out;
    document.body.insertBefore(box, document.body.firstChild);
  }

  sketches();
})();
