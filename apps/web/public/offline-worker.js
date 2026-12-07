// Always fetch the live controller. Only a failed top-level navigation gets
// this offline page. API responses, credentials and decisions are never cached.
self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.mode !== "navigate" || request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin || url.pathname !== "/") return;
  event.respondWith(fetch(request).catch(() => new Response(
    '<!doctype html><html lang="en"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Code Goblins offline</title><main><h1>Controller offline</h1><p>Reconnect to check your jobs and answer pending questions.</p><a href="/">Reconnect</a></main></html>',
    { headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" } },
  )));
});
