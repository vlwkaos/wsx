// Service worker: offline shell and Web Push display. The server fills in the
// cache name and file list; every URL is relative to this file's own location.
const CACHE = "__WSX_CACHE__";
const SHELL = __WSX_SHELL__;
// Large files a page asks for only when it needs them. Not downloaded at install;
// kept after the first use, so a diagram also draws offline from then on.
const LAZY = __WSX_LAZY__;
const scope = self.registration.scope;

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys()
      .then((names) => Promise.all(names.filter((name) => name !== CACHE).map((name) => caches.delete(name))))
      .then(() => self.clients.claim()),
  );
});

// Shell files: network first so an update shows at once, cache when offline.
// API and media requests are never answered from this cache.
self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  if (event.request.method !== "GET" || !url.href.startsWith(scope)) return;
  const path = url.href.slice(scope.length).split(/[?#]/)[0];
  const key = path === "" ? "./" : path;
  if (!SHELL.includes(key) && !LAZY.includes(key)) return;
  event.respondWith(
    fetch(event.request)
      .then((response) => {
        if (response.ok) {
          const copy = response.clone();
          caches.open(CACHE).then((cache) => cache.put(key, copy));
        }
        return response;
      })
      .catch(() => caches.match(key, { cacheName: CACHE }).then((cached) => cached ?? Response.error())),
  );
});

// The app badge: what needs the owner, counted by the server. Where the browser has no
// Badging API (Android, Firefox), or the call fails, the notification still shows.
function showBadge(count) {
  if (!Number.isInteger(count) || !("setAppBadge" in navigator)) return Promise.resolve();
  return (count > 0 ? navigator.setAppBadge(count) : navigator.clearAppBadge()).catch(() => {});
}

// A reminder takes the place of the task's last one. The same `tag` does that where the browser
// honors it, and `renotify` lets the new one sound. iOS ignores `tag` and keeps both, so only then
// is the older one closed: a close of a replaced notice can take its successor with it. `silent` is
// the device's choice for this kind (docs/web-client.md "Notifications").
async function notify(data) {
  const replace = data.replace === true;
  const sameTag = () => self.registration.getNotifications()
    .then((shown) => shown.filter((notice) => notice.tag === data.tag), () => []);
  const older = replace ? await sameTag() : [];
  await self.registration.showNotification(data.title ?? "wsx", {
    body: data.body ?? "An agent changed state.",
    tag: data.tag,
    renotify: replace,
    silent: data.silent === true,
    icon: "__WSX_ICON__",
    data: { url: data.url },
  });
  if (older.length && (await sameTag()).length > 1) for (const notice of older) notice.close();
}

self.addEventListener("push", (event) => {
  let data = {};
  try { data = event.data?.json() ?? {}; } catch { /* an unreadable push still must show something */ }
  event.waitUntil(Promise.all([notify(data), showBadge(data.badge)]));
});

// A tap opens the notification's place: its `url` is a route of the page (`#/c/<chat>/thread/<key>`,
// `#/s/<id>/chat`), and the page's `parseRoute` owns which routes there are. The place is kept first
// (`remember`): an installed iOS app is suspended when the tap arrives, so the message to its window
// is lost and `openWindow` opens the start URL without the hash. The page asks for the kept place
// when it starts or comes back (`take`, store.js `askPlace`); the message to an open window stays as
// the fast path. `WindowClient.navigate` rejects for a window this worker does not control and is
// unreliable in an installed iOS app, so it is not used.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const { url } = event.notification.data ?? {};
  const hash = url?.startsWith("#/") ? url : "";
  event.waitUntil(remember(hash, Date.now()).then(() => openPlace(hash)));
});

// The place a tap named and when, in the worker's own cache so it survives the worker's restart.
const PLACE = "pending-place";
const PLACE_TTL = 30_000;

async function remember(hash, now) {
  const cache = await caches.open(CACHE);
  if (hash) await cache.put(PLACE, new Response(JSON.stringify({ hash, at: now })));
  else await cache.delete(PLACE);
}

// The kept place if it was tapped at most `PLACE_TTL` ago, and then no more: a place is taken once.
async function take(now) {
  const cache = await caches.open(CACHE);
  const kept = await cache.match(PLACE);
  if (!kept) return "";
  await cache.delete(PLACE);
  const { hash, at } = await kept.json().catch(() => ({}));
  return typeof hash === "string" && now - at <= PLACE_TTL ? hash : "";
}

self.addEventListener("message", (event) => {
  if (event.data?.take !== true) return;
  event.waitUntil(take(Date.now()).then((hash) => event.source?.postMessage({ open: hash, taken: true })));
});

async function openPlace(hash) {
  const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const page = windows.find((client) => client.url.startsWith(scope));
  if (!page) return self.clients.openWindow(`${scope}${hash}`);
  if (hash) page.postMessage({ open: hash });
  await page.focus().catch(() => {});
}
