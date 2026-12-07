// Cache only immutable/public shell assets. Never cache API data or writes.
const CACHE="goblins-mobile-shell-v2";
const SHELL=["/","/app.js","/app.css","/manifest.webmanifest","/icon.png"];
self.addEventListener("install",event=>event.waitUntil(caches.open(CACHE).then(cache=>cache.addAll(SHELL))));
self.addEventListener("activate",event=>event.waitUntil(caches.keys().then(keys=>Promise.all(keys.filter(key=>key.startsWith("goblins-mobile-shell-")&&key!==CACHE).map(key=>caches.delete(key))))));
self.addEventListener("fetch",event=>{const url=new URL(event.request.url);if(event.request.method!=="GET"||url.origin!==self.location.origin||url.search||!SHELL.includes(url.pathname))return;event.respondWith(fetch(event.request).catch(()=>caches.open(CACHE).then(cache=>cache.match(url.pathname))));});
