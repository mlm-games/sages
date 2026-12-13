/*! Sages service worker: COOP/COEP headers for SharedArrayBuffer plus
 * same-origin asset caching so the app shell loads offline. */
const CACHE = "sages-assets-__SAGES_BUILD__";

if (typeof window === "undefined") {
  self.addEventListener("install", () => self.skipWaiting());
  self.addEventListener("activate", (event) => {
    event.waitUntil(
      caches
        .keys()
        .then((keys) =>
          Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))),
        )
        .then(() => self.clients.claim()),
    );
  });

  function withCoiHeaders(response) {
    if (response.status === 0) {
      return response;
    }
    const headers = new Headers(response.headers);
    headers.set("Cross-Origin-Embedder-Policy", "credentialless");
    headers.set("Cross-Origin-Opener-Policy", "same-origin");
    return new Response(response.body, {
      status: response.status,
      statusText: response.statusText,
      headers,
    });
  }

  self.addEventListener("fetch", (event) => {
    const request = event.request;
    if (request.method !== "GET") {
      return;
    }
    if (request.cache === "only-if-cached" && request.mode !== "same-origin") {
      return;
    }
    const url = new URL(request.url);
    const sameOrigin = url.origin === self.location.origin;

    if (!sameOrigin) {
      const effective =
        request.mode === "no-cors"
          ? new Request(request, { credentials: "omit" })
          : request;
      event.respondWith(
        fetch(effective)
          .then(withCoiHeaders)
          .catch((e) => console.error(e)),
      );
      return;
    }

    if (request.mode === "navigate") {
      event.respondWith(
        fetch(request)
          .then((response) => {
            const wrapped = withCoiHeaders(response);
            event.waitUntil(
              caches
                .open(CACHE)
                .then((c) => c.put(request, wrapped.clone()))
                .catch(() => {}),
            );
            return wrapped;
          })
          .catch(() =>
            caches
              .match(request)
              .then((hit) => hit || caches.match(new URL("./", self.location.href))),
          ),
      );
      return;
    }

    event.respondWith(
      caches.match(request).then((hit) => {
        if (hit) {
          return hit;
        }
        return fetch(request).then((response) => {
          const wrapped = withCoiHeaders(response);
          if (response.ok) {
            event.waitUntil(
              caches
                .open(CACHE)
                .then((c) => c.put(request, wrapped.clone()))
                .catch(() => {}),
            );
          }
          return wrapped;
        });
      }),
    );
  });
} else {
  const reloaded = window.sessionStorage.getItem("sagesSwReloaded");
  window.sessionStorage.removeItem("sagesSwReloaded");
  if (
    navigator.serviceWorker &&
    !navigator.serviceWorker.controller &&
    !reloaded
  ) {
    const reloadOnce = () => {
      window.sessionStorage.setItem("sagesSwReloaded", "1");
      window.location.reload();
    };
    navigator.serviceWorker
      .register(window.document.currentScript.src)
      .then((registration) => {
        registration.addEventListener("updatefound", reloadOnce);
        if (registration.active) {
          reloadOnce();
        }
      })
      .catch(() => {});
  }
}
