/*! Sages service worker: COOP/COEP headers for SharedArrayBuffer plus
 * same-origin asset caching so the app shell loads offline. */
const CACHE = "sages-assets-__SAGES_BUILD__";

if (typeof window === "undefined") {
  self.addEventListener("message", (event) => {
    if (event.data && event.data.type === "SKIP_WAITING") {
      self.skipWaiting();
    }
    if (event.data && event.data.type === "SAGES_PING") {
      event.source.postMessage({ type: "SAGES_PONG", t: event.data.t });
    }
    if (event.data && event.data.type === "SAGES_DIAG") {
      const report = { t: event.data.t, ok: false, error: "" };
      caches
        .open(CACHE)
        .then(async (cache) => {
          const url = new URL("./diag-probe.txt", self.location.href).href;
          const resp = await fetch(url);
          const wrapped = withCoiHeaders(resp.clone());
          const forCache = wrapped.clone();
          await cache.put(url, forCache);
          const hit = await cache.match(url);
          report.ok = !!hit;
          if (event.source) {
            event.source.postMessage({ type: "SAGES_DIAG_RESULT", report });
          }
        })
        .catch((e) => {
          report.error = e && e.message ? e.message : String(e);
          if (event.source) {
            event.source.postMessage({ type: "SAGES_DIAG_RESULT", report });
          }
        });
    }
  });
  self.addEventListener("push", (event) => {
    let payload = "";
    try {
      payload = event.data ? event.data.text() : "";
    } catch (e) {
      payload = "";
    }
    let data = {};
    try {
      data = payload ? JSON.parse(payload) : {};
    } catch (e) {
      data = {};
    }
    const notification = data.notification || {};
    const title = notification.title || data.title || "Sages";
    const body = notification.body || data.body || "";
    const tag = notification.room_id || data.room_id || "sages";
    const url = sagesUrl(notification.click_action || data.url);
    event.waitUntil(
      Promise.all([
        self.registration.showNotification(title, {
          body: body,
          tag: tag,
          data: { url: url },
        }),
        self.clients
          .matchAll({ type: "window", includeUncontrolled: true })
          .then((clients) => {
            for (const client of clients) {
              client.postMessage({ type: "SAGES_PUSH", payload: payload });
            }
          }),
      ])
    );
  });

  function sagesUrl(raw) {
    try {
      const url = new URL(raw || "./", self.location.href);
      if (url.origin === self.location.origin) {
        return url.href;
      }
    } catch (e) {}
    return new URL("./", self.location.href).href;
  }

  self.addEventListener("notificationclick", (event) => {
    event.notification.close();
    const data = event.notification.data || {};
    const url = sagesUrl(data.url);
    event.waitUntil(
      self.clients
        .matchAll({ type: "window", includeUncontrolled: true })
        .then((clients) => {
          for (const client of clients) {
            if ("focus" in client) {
              if ("navigate" in client) {
                client.navigate(url);
              }
              return client.focus();
            }
          }
          return self.clients.openWindow(url);
        })
    );
  });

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
      const preload = event.preloadResponse
        ? event.preloadResponse.catch(() => null)
        : Promise.resolve(null);
      event.respondWith(
        Promise.resolve(preload)
          .then((preloaded) => preloaded || fetch(request))
          .then(async (response) => {
            if (!response || response.status >= 400) {
              throw new Error("navigation failed");
            }
            const wrapped = withCoiHeaders(response.clone());
            const forCache = wrapped.clone();
            event.waitUntil(
              caches
                .open(CACHE)
                .then((c) => c.put(request, forCache))
                .catch((e) => console.error("sages cache put (navigate)", e)),
            );
            return wrapped;
          })
          .catch((e) => {
            console.error("sages navigate failed, serving cache", e);
            return caches
              .match(request)
              .then((hit) => hit || caches.match(new URL("./", self.location.href)));
          }),
      );
      return;
    }

    event.respondWith(
      caches.match(request).then((hit) => {
        if (hit) {
          return hit;
        }
        return fetch(request).then((response) => {
          const wrapped = withCoiHeaders(response.clone());
          if (response.ok) {
            const forCache = wrapped.clone();
            event.waitUntil(
              caches
                .open(CACHE)
                .then((c) => c.put(request, forCache))
                .catch((e) => console.error("sages cache put", e)),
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
    const watch = (registration, shouldReload) => {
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
      if (registration.waiting) {
        registration.waiting.postMessage({ type: "SKIP_WAITING" });
      }
      if (shouldReload) {
        onState();
      }
    };
    navigator.serviceWorker
      .getRegistrations()
      .then(async (registrations) => {
        const ours = registrations.find((r) => r.scope === baseScope);
        if (!ours) {
          navigator.serviceWorker
            .register(scriptUrl)
            .then((registration) => watch(registration, true))
            .catch(() => {});
          return;
        }
        if (ours.active && !ours.active.scriptURL.endsWith("/sw.js")) {
          navigator.serviceWorker
            .register(scriptUrl)
            .then((registration) => watch(registration, true))
            .catch(() => {});
          return;
        }
        if (!navigator.serviceWorker.controller && !reloaded) {
          watch(ours, true);
        }
      })
      .catch(() => {});
  }
}
