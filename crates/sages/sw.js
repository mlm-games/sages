/*! Sages service worker: COOP/COEP headers for SharedArrayBuffer plus
 * same-origin asset caching so the app shell loads offline. */
const CACHE = "sages-assets-__SAGES_BUILD__";

if (typeof window === "undefined") {
  const scope = new URL(self.registration.scope);
  const preferences = new URL("notification-settings", scope).href;
  const visible = new Map();
  const settingsCache = () => caches.open("sages-notifications");
  const ownPage = (href) => {
    const url = new URL(href);
    return url.origin === scope.origin &&
      (url.pathname === scope.pathname || url.pathname === scope.pathname + "index.html");
  };
  const windows = async () => (await self.clients.matchAll({ type: "window" }))
    .filter((client) => ownPage(client.url));
  let delivery = Promise.resolve();
  function enqueue(event, work) {
    const task = delivery.then(work);
    delivery = task.catch((error) => console.warn("Sages notification failed", error.name));
    event.waitUntil(task);
  }
  async function closeWhere(matches) {
    for (const n of await self.registration.getNotifications()) {
      if (matches(n)) n.close();
    }
  }
  async function readPreferences() {
    const response = await (await settingsCache()).match(preferences);
    return response ? response.json() : { enabled: false, preview: false };
  }
  async function savePreferences(client, data) {
    const { visible: tag, ...prefs } = data;
    visible.set(client.id, tag);
    const old = await readPreferences();
    if (!prefs.enabled || old.account !== prefs.account || (old.preview && !prefs.preview)) {
      await closeWhere(() => true);
    }
    if (JSON.stringify(prefs) !== JSON.stringify(old)) {
      await (await settingsCache()).put(preferences, new Response(JSON.stringify(prefs)));
    }
  }
  self.addEventListener("message", (event) => {
    if (!event.source || !ownPage(event.source.url)) return;
    switch (event.data?.type) {
      case "SAGES_PREFERENCES":
        enqueue(event, () => savePreferences(event.source, event.data));
        return;
      case "SAGES_CANCEL":
        enqueue(event, () => closeWhere((n) => n.tag === event.data.tag));
        return;
      case "SAGES_NOTIFY":
        enqueue(event, async () => show(event.data, await readPreferences(), await windows(), true));
        return;
    }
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
  const text = (value) => typeof value === "string" ? value.trim() : "";
  function name(value) {
    const chars = Array.from(text(value));
    return chars.length <= 40 ? chars.join("") : chars.slice(0, 39).join("") + "…";
  }
  function target(room, event, thread, account, protocol) {
    if (!room.startsWith("!") && !account) return scope.href;
    const params = new URLSearchParams({ id: room });
    if (account) params.set("account", account);
    if (protocol) params.set("protocol", typeof protocol === "string" ? protocol : JSON.stringify(protocol));
    if (event.startsWith("$")) params.set("event", event);
    if (thread.startsWith("$")) params.set("thread", thread);
    return scope.href + "#sages-room?" + params;
  }
  function tagFor(account, room, thread) {
    return [text(account), text(room), text(thread)].join("\x1f");
  }
  function quietHours(prefs) {
    if (!prefs.quiet) return false;
    const now = new Date();
    const minute = now.getHours() * 60 + now.getMinutes();
    return prefs.start <= prefs.end
      ? minute >= prefs.start && minute < prefs.end
      : minute >= prefs.start || minute < prefs.end;
  }
  async function show(data, prefs, clients, local = false, rootAccount = "") {
    const room = text(data.room_id);
    const event = text(data.event_id);
    const test = local && room === "__test__";
    const account = text(data.sages_account || data.account || rootAccount);
    if (!test && !prefs.enabled) return;
    const counts = data.counts || data;
    if (!event && !local && counts.unread != null) {
      if (Number(counts.unread) === 0 && Number(counts.mentions ?? 0) === 0) {
        await closeWhere((n) => (!room || n.data?.room === room) && (!account || n.data?.account === account));
      }
      return;
    }
    if (!room || (!test && !room.startsWith("!")) || data.sender === prefs.user && data.sender) return;
    const content = data.content || {};
    const relation = content["m.relates_to"];
    if (relation?.rel_type === "m.replace" || data.type === "m.room.redaction" || data.unsigned?.redacted_because) return;
    const thread = text(data.thread_id) || (relation?.rel_type === "m.thread" ? text(relation.event_id) : "");
    const tag = tagFor(account, room, thread);
    if (!prefs.whileOpen && clients.some((c) => c.focused && c.visibilityState === "visible" && visible.get(c.id) === tag)) return;
    const call = data.call || ["m.call.invite", "m.rtc.notification", "m.call.notify"].includes(data.type);
    if (call && (!prefs.calls || (content.expiration_ts && content.expiration_ts <= Date.now()))) return;
    const invite = data.type === "m.room.member" && (content.membership === "invite" || data.user_is_target);
    const sender = name(data.sender_display_name || data.sender);
    const roomName = name(data.room_name);
    const otherAccount = account && prefs.account && account !== prefs.account;
    const title = (otherAccount ? name(prefs.user || account) + " · " : "") +
      (name(data.title) || ((data.is_direct || call || invite) && sender) || roomName || sender || "Sages");
    let body = text(data.body) || text(content.body);
    if (invite) body = prefs.invite;
    if (call && !local) body = prefs.call;
    if (!local && body && sender && sender !== title && !data.title && !call && !invite) body = sender + ": " + body;
    if (!test && (!prefs.preview || !body)) body = prefs.newMessage || "New message";
    body = Array.from(body).slice(0, 240).join("");
    const active = await self.registration.getNotifications();
    const previous = active.find((n) => n.tag === tag);
    const timestamp = Number(data.timestamp || data.origin_server_ts) || 0;
    if (previous && !test && ((event && previous.data?.event === event) ||
        (timestamp && timestamp < previous.data?.timestamp) ||
        ((!event || !previous.data?.event) && previous.title === title && previous.body === body &&
          Date.now() - previous.data?.received < 5000 && previous.data?.local !== local))) return;
    const silent = quietHours(prefs) || (prefs.once && active.some((n) => n.data?.room === room && n.data?.account === account)) ||
      !(local ? data.sound : prefs.sound);
    await self.registration.showNotification(title, {
      body, tag, silent, renotify: !silent,
      ...(!silent && (local ? data.vibrate : prefs.vibrate) ? { vibrate: [180] } : {}),
      data: { account, protocol: data.protocol, room, event, thread, local, timestamp, received: Date.now(),
        url: target(room, event, thread, account, data.protocol) },
    });
  }

  self.addEventListener("push", (event) => {
    let root;
    try { root = event.data?.json(); } catch { return; }
    if (!root || typeof root !== "object") return;
    enqueue(event, async () => {
      const clients = await windows();
      const prefs = await readPreferences();
      const entries = [root.notification || root, ...["events", "notifications"]
        .flatMap((k) => Array.isArray(root[k]) ? root[k] : [])].slice(0, 64);
      const payload = JSON.stringify(root, (key, value) =>
        ["devices", "auth", "pushkey", "cs"].includes(key) ? undefined : value);
      for (const client of clients) client.postMessage({ type: "SAGES_PUSH", payload });
      if (root.ack_token) return;
      const rootAccount = text(root.sages_account);
      for (const item of entries) {
        if (item && typeof item === "object") await show(item, prefs, clients, false, rootAccount);
      }
    });
  });

  self.addEventListener("notificationclick", (event) => {
    event.notification.close();
    const data = event.notification.data || {};
    const url = target(text(data.room), text(data.event), text(data.thread), text(data.account), data.protocol);
    event.waitUntil(windows().then(async (clients) => {
      for (const client of clients) {
        try {
          const focused = await client.focus();
          if (url !== scope.href) focused.postMessage({ type: "SAGES_OPEN", url });
          return;
        } catch {}
      }
      return self.clients.openWindow(url);
    }));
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
      caches.match(request, { cacheName: CACHE }).then((hit) => {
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
    navigator.serviceWorker.addEventListener("message", (event) => {
      if (event.source !== navigator.serviceWorker.controller || event.data?.type !== "SAGES_OPEN") return;
      if (typeof event.data.url === "string" && event.data.url.startsWith(baseScope + "#sages-room?")) {
        window.location.hash = new URL(event.data.url).hash;
      }
    });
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
