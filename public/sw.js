/* Ankurit service worker — makes the app open at once (even on slow 2G/3G) and keeps it working without network.
   - App files (the page, js, css, icons): served straight from the phone (cache first). When a new version is
     published, this file changes (V below), the browser installs the new version in the background, and the app
     switches to it (on the next open, or at once if nothing has been touched yet). Always change V when any file
     in public/ changes.
   - Crop photos and other pictures from this site: from the phone at once, refreshed in the background.
   - GET /api/*: network first. If the network fails, or is very slow and a saved answer exists, the last good answer
     is returned with header X-Ankurit-Stale: <saved time>.
   - POST requests, AI streaming, health checks and the pesticide / price check are never cached here. */
var V = 'ankurit-v9.2.0';
var SHELL = 'shell-' + V, DATA = 'data-' + V, IMG = 'img-' + V;
var FILES = ['/', '/css/style.css?v=9.2.0', '/js/adapters.js?v=9.2.0', '/js/data.js?v=9.2.0', '/js/i18n.js?v=9.2.0', '/js/app.js?v=9.2.0', '/icon.svg', '/icon-192.png', '/icon-512.png', '/manifest.webmanifest'];
var NO_CACHE = /^\/api\/(ai|status|ai-check|photocands|input)\b/;
var MAX_DATA = 120, MAX_IMG = 160, SLOW_API_MS = 7000;

self.addEventListener('install', function(e){
  /* all files of the new version are saved together, so the page and its scripts always match */
  e.waitUntil(caches.open(SHELL).then(function(c){
    return Promise.all(FILES.map(function(u){
      var must = !/\.(png|svg|webmanifest)$/.test(u);   /* icons may fail on a weak network; page + scripts may not */
      /* 'no-cache' = ask the server "changed?" — files the page has just downloaded come back as 304 (no second download) */
      return fetch(new Request(u, {cache: 'no-cache'})).then(function(res){ if(!res.ok) throw new Error(u + ' ' + res.status); return c.put(u, res); }).catch(function(err){ if(must) throw err; });
    }));
  }).then(function(){ return self.skipWaiting(); }));
});

self.addEventListener('activate', function(e){
  e.waitUntil(caches.keys().then(function(keys){
    return Promise.all(keys.filter(function(k){ return k !== SHELL && k !== DATA && k !== IMG; }).map(function(k){ return caches.delete(k); }));
  }).then(function(){ return self.clients.claim(); }));
});

function trim(cache, max){
  return cache.keys().then(function(keys){ if(keys.length <= max) return; return Promise.all(keys.slice(0, keys.length - max).map(function(k){ return cache.delete(k); })); });
}
function stale(hit){
  return hit.blob().then(function(b){ var h = new Headers(hit.headers); h.set('X-Ankurit-Stale', hit.headers.get('X-Ankurit-Saved') || '1'); return new Response(b, {status: 200, headers: h}); });
}
function apiFetch(e, req){
  var net = fetch(req);
  /* save a copy of every good answer (registered first, so the copy is taken before the page reads the answer) */
  e.waitUntil(net.then(function(res){
    if(!res || !res.ok) return;
    var copy = res.clone();
    return copy.blob().then(function(b){
      var h = new Headers(copy.headers); h.set('X-Ankurit-Saved', String(Date.now()));
      return caches.open(DATA).then(function(c){ return c.put(req, new Response(b, {status: 200, headers: h})).then(function(){ return trim(c, MAX_DATA); }); });
    });
  }).catch(function(){}));
  var saved = caches.open(DATA).then(function(c){ return c.match(req); });
  return new Promise(function(resolve, reject){
    var done = false, timer = setTimeout(function(){ saved.then(function(hit){ if(hit && !done){ done = true; resolve(stale(hit)); } }); }, SLOW_API_MS);
    net.then(function(res){ if(!done){ done = true; clearTimeout(timer); resolve(res); } }, function(err){
      clearTimeout(timer);
      saved.then(function(hit){ if(done) return; done = true; if(hit) resolve(stale(hit)); else reject(err); });
    });
  });
}
/* the app page: always the saved copy of this version (opens instantly); the network only if nothing is saved yet */
function pageFetch(req){
  return caches.open(SHELL).then(function(c){ return c.match('/'); }).then(function(hit){
    return hit || fetch(req).then(function(res){ if(res && res.ok && res.type === 'basic'){ var copy = res.clone(); caches.open(SHELL).then(function(c){ c.put('/', copy); }); } return res; });
  });
}
/* js / css with ?v= never change, so the saved copy is always right */
function fileFetch(e, req, url){
  var versioned = /[?&]v=/.test(url.search);
  return caches.open(SHELL).then(function(c){
    return c.match(req, {ignoreSearch: !versioned}).then(function(hit){
      if(hit && versioned) return hit;
      var net = fetch(req).then(function(res){ if(res && res.ok && res.type === 'basic') return c.put(versioned ? req : url.pathname, res.clone()).then(function(){ return res; }); return res; });
      if(hit){ e.waitUntil(net.catch(function(){})); return hit; }
      return net;
    });
  });
}
/* pictures: saved copy at once, refreshed in the background */
function imgFetch(e, req){
  return caches.open(IMG).then(function(c){
    return c.match(req).then(function(hit){
      var net = fetch(req).then(function(res){ if(res && res.ok && res.type === 'basic'){ return c.put(req, res.clone()).then(function(){ trim(c, MAX_IMG); return res; }); } return res; });
      if(hit){ e.waitUntil(net.catch(function(){})); return hit; }
      return net;
    });
  });
}

self.addEventListener('fetch', function(e){
  var req = e.request;
  if(req.method !== 'GET') return;
  var url = new URL(req.url);
  if(url.origin !== self.location.origin) return;
  if(url.pathname.indexOf('/api/') === 0){
    if(NO_CACHE.test(url.pathname)) return;
    e.respondWith(apiFetch(e, req));
    return;
  }
  if(url.pathname === '/sw.js') return;
  if(req.mode === 'navigate'){ if(url.pathname === '/' || url.pathname === '/index.html') e.respondWith(pageFetch(req)); return; }
  if(/^\/img\//.test(url.pathname)){ e.respondWith(imgFetch(e, req)); return; }
  e.respondWith(fileFetch(e, req, url));
});

self.addEventListener('message', function(e){
  if(e.data === 'skip') self.skipWaiting();
  else if(e.data === 'version' && e.ports && e.ports[0]) e.ports[0].postMessage(V);   /* the page asks which version this copy is */
});
