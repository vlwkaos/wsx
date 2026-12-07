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
    data: { session_id: data.session_id, url: data.url },
  });
  if (older.length && (await sameTag()).length > 1) for (const notice of older) notice.close();
}

self.addEventListener("push", (event) => {
  let data = {};
  try { data = event.data.json(); } catch { /* an unreadable push still must show something */ }
  event.waitUntil(Promise.all([notify(data), showBadge(data.badge)]));
});

// Open the session the notification is about, in an existing window when one is open.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const { session_id: session, url } = event.notification.data ?? {};
  // Any other notification names a list, a project, a chat, its To check list, a task or a
  // thread; only a route of this page is followed.
  const target = session ? `${scope}#/s/${session}/chat`
    : /^#\/(sessions|(p\/\d+|c\/[a-z0-9-]+)(\/t\/\d+|\/checks|\/thread\/[a-z]+-\d+)?)?$/.test(url ?? "") ? `${scope}${url}` : scope;
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((windows) => {
      const open = windows.find((client) => client.url.startsWith(scope));
      return open ? open.navigate(target).then((client) => client?.focus()) : self.clients.openWindow(target);
    }),
  );
});
