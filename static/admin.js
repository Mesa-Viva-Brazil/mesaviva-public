/* Owner dashboard: chart hover tooltip, QR sheet printing. (POS import: static/vendas.js) */
(function () {
  var pr = document.querySelector('[data-print]');
  if (pr) pr.onclick = function () { window.print(); };
  var box = document.querySelector('.chart-box');
  if (box) {
    var tip = box.querySelector('.tip'), svg = box.querySelector('svg');
    var hits = box.querySelectorAll('.hit');
    for (var i = 0; i < hits.length; i++) (function (h) {
      function show() {
        tip.textContent = h.getAttribute('data-tip'); tip.hidden = false;
        var r = h.getBoundingClientRect(), b = box.getBoundingClientRect();
        var x = r.left - b.left + r.width / 2;
        tip.style.left = Math.max(0, Math.min(b.width - 260, x - 130)) + 'px';
      }
      h.addEventListener('mouseenter', show); h.addEventListener('touchstart', show, { passive: true });
      h.addEventListener('mouseleave', function () { tip.hidden = true; });
    })(hits[i]);
    if (svg) svg.addEventListener('mouseleave', function () { tip.hidden = true; });
  }
})();
