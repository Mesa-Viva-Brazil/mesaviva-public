/* Mesa Viva staff app service worker, served by the Worker at /sw.js (scope /).
   Caches ONLY /static/* files: cache-first, one cache per asset version (the VERSION placeholder is
   replaced with ASSET_V, so bumping it drops the old cache). Pages and /api/* are private
   (no-store): they always go to the network and are never stored here. When the network is
   down, a page request gets the small offline page instead of the browser's error. */
var VERSION = '__ASSET_V__';
var CACHE = 'mv-static-v' + VERSION;
var OFFLINE = '/static/offline'; // offline.html (Cloudflare assets serve it without .html)
// Offline page and what it needs (unversioned URLs: offline.html is a plain static file).
var PRECACHE = [OFFLINE, '/static/app.css', '/static/theme.css', '/static/theme.js', '/static/pwa.js', '/static/icon.svg'];

self.addEventListener('install', function (e) {
  self.skipWaiting();
  // cache: 'reload' skips the browser's HTTP cache: .css/.js are cached for a year as
  // immutable (deploy/cf/_headers) and these unversioned URLs must be this version's files.
  e.waitUntil(caches.open(CACHE).then(function (c) {
    return c.addAll(PRECACHE.map(function (u) { return new Request(u, { cache: 'reload' }); }));
  }));
});

self.addEventListener('activate', function (e) {
  e.waitUntil(caches.keys().then(function (keys) {
    return Promise.all(keys.filter(function (k) { return k.indexOf('mv-static-') === 0 && k !== CACHE; })
      .map(function (k) { return caches.delete(k); }));
  }).then(function () { return self.clients.claim(); }));
});

self.addEventListener('fetch', function (e) {
  var req = e.request;
  if (req.method !== 'GET') return;
  var url = new URL(req.url);
  if (url.origin !== self.location.origin) return;

  if (url.pathname.indexOf('/static/') === 0) {
    // 3D models are large and fetched in ranges by AR viewers: leave them to the HTTP cache.
    if (req.headers.has('range') || url.pathname.indexOf('/static/models/') === 0) return;
    e.respondWith(caches.open(CACHE).then(function (c) {
      return c.match(req).then(function (hit) {
        return hit || fetch(req).then(function (res) {
          if (res.status === 200 && res.type === 'basic') c.put(req, res.clone());
          return res;
        });
      });
    }));
    return;
  }

  // Pages: network only; offline page if the network is down. Everything else (/api/*,
  // the manifest, this script) is not touched.
  if (req.mode === 'navigate') {
    e.respondWith(fetch(req).catch(function () {
      return caches.open(CACHE).then(function (c) { return c.match(OFFLINE); }).then(function (r) {
        return r || new Response('Sem conexão. Tente de novo em instantes.', { status: 503, headers: { 'content-type': 'text/plain; charset=utf-8' } });
      });
    }));
  }
});
