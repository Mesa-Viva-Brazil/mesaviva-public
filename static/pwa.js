/* Staff tablet as an installed app: registers the service worker (/sw.js), shows "Instalar no
   tablet" when the browser offers installation, and a short tip on iPad/iPhone (Safari has no
   install prompt). On the offline page it reloads as soon as the connection is back. ES5. */
(function () {
  if (/\bpage-offline\b/.test(document.body.className)) {
    window.addEventListener('online', function () { location.reload(); });
    setInterval(function () { if (navigator.onLine !== false) location.reload(); }, 20000);
    return;
  }

  if ('serviceWorker' in navigator) {
    window.addEventListener('load', function () {
      navigator.serviceWorker.register('/sw.js', { scope: '/' })['catch'](function () { /* app still works online */ });
    });
  }

  var standalone = (window.matchMedia && window.matchMedia('(display-mode: standalone)').matches) || navigator.standalone === true;
  var btn = document.getElementById('install'), tip = document.getElementById('ios-tip'), deferred = null;

  window.addEventListener('beforeinstallprompt', function (e) {
    e.preventDefault();
    deferred = e;
    if (btn && !standalone) btn.hidden = false;
  });
  if (btn) btn.onclick = function () {
    if (!deferred) return;
    btn.hidden = true;
    deferred.prompt();
    deferred.userChoice.then(function (c) { if (c && c.outcome !== 'accepted') btn.hidden = false; }, function () {});
    deferred = null;
  };
  window.addEventListener('appinstalled', function () { if (btn) btn.hidden = true; deferred = null; });

  // iPadOS reports itself as a Mac; touch points tell them apart.
  var ua = navigator.userAgent;
  var ios = /iPad|iPhone|iPod/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1);
  var dismissed = false;
  try { dismissed = localStorage.getItem('mv:ios-tip') === '1'; } catch (e) { /* storage blocked */ }
  if (tip && ios && !standalone && !dismissed) {
    tip.hidden = false;
    var ok = tip.querySelector('[data-dismiss]');
    if (ok) ok.onclick = function () {
      tip.hidden = true;
      try { localStorage.setItem('mv:ios-tip', '1'); } catch (e) { /* this visit only */ }
    };
  }
})();
