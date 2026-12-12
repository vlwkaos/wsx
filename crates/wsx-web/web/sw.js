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
      .catch(() => caches.match(key, { cacheName: CACHE })),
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
  try { data = event.data.json(); } catch { /* an unreadable push still must show something */ }
  event.waitUntil(Promise.all([notify(data), showBadge(data.badge)]));
});

// A tap opens the notification's place: its `url` is a route of the page (`#/c/<chat>/thread/<key>`,
// `#/s/<id>/chat`), and the page's `parseRoute` owns which routes there are. An open window is told
// the route and focused: `WindowClient.navigate` rejects for a window this worker does not control
// and is unreliable in an installed iOS app, so it is not used. With no window the app opens at it.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const { url } = event.notification.data ?? {};
  event.waitUntil(openPlace(url?.startsWith("#/") ? url : ""));
});

async function openPlace(hash) {
  const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const page = windows.find((client) => client.url.startsWith(scope));
  if (!page) return self.clients.openWindow(`${scope}${hash}`);
  if (hash) page.postMessage({ open: hash });
  await page.focus().catch(() => {});
}
