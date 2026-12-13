/*! Sages service worker: COOP/COEP headers for SharedArrayBuffer plus
 * same-origin asset caching so the app shell loads offline. */
const CACHE = "sages-assets-__SAGES_BUILD__";

if (typeof window === "undefined") {
  self.addEventListener("install", () => self.skipWaiting());
  self.addEventListener("activate", (event) => {
    event.waitUntil(
      caches
        .keys()
        .then((keys) => {
          const stale = keys.filter((k) => k.startsWith("sages-assets-") && k !== CACHE);
          return Promise.all(stale.map((k) => caches.delete(k)));
        })
        .then(() => {
          if (caches.has("sages-assets-coi")) {
            return caches
              .open("sages-assets-coi")
              .then((old) => old.keys())
              .then((requests) =>
                caches
                  .open(CACHE)
                  .then((fresh) =>
                    Promise.all(
                      requests.map((r) =>
                        oldMatch(r).then((res) => (res ? fresh.put(r, res) : undefined)),
                      ),
                    ),
                  )
                  .catch(() => {}),
              )
              .then(() => caches.delete("sages-assets-coi"))
              .catch(() => {});
          }
        })
        .then(() => self.clients.claim()),
    );
  });

  function oldMatch(request) {
    return caches.open("sages-assets-coi").then((c) => c.match(request));
  }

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
  if (navigator.serviceWorker) {
    const reloaded = window.sessionStorage.getItem("sagesSwReloaded");
    window.sessionStorage.removeItem("sagesSwReloaded");
    const reloadOnce = () => {
      window.sessionStorage.setItem("sagesSwReloaded", "1");
      window.location.reload();
    };
    const scriptUrl = window.document.currentScript.src;
    const baseScope = new URL(".", scriptUrl).href;
    navigator.serviceWorker
      .getRegistrations()
      .then(async (registrations) => {
        const ours = registrations.find((r) => r.scope === baseScope);
        if (ours && ours.active && !ours.active.scriptURL.endsWith("/sw.js")) {
          await ours.unregister();
          navigator.serviceWorker
            .register(scriptUrl)
            .then((registration) => {
              const onState = () => {
                if (registration.active && !reloaded) {
                  reloadOnce();
                }
              };
              registration.addEventListener("updatefound", () => {
                const worker = registration.installing;
                if (worker) {
                  worker.addEventListener("statechange", onState);
                }
              });
              onState();
            })
            .catch(() => {});
          return;
        }
        if (!navigator.serviceWorker.controller && !reloaded) {
          navigator.serviceWorker
            .register(scriptUrl)
            .then((registration) => {
              const onState = () => {
                if (registration.active) {
                  reloadOnce();
                }
              };
              registration.addEventListener("updatefound", () => {
                const worker = registration.installing;
                if (worker) {
                  worker.addEventListener("statechange", onState);
                }
              });
              onState();
            })
            .catch(() => {});
        }
      })
      .catch(() => {});
  }
}
