// One shared state for the page. Views read it through `useStore` and never keep
// their own copy. The event stream is its only writer after the first load.
import { api } from "./api.js";
import { readMap, useEffect, useState, writeMap } from "./lib.js";

/**
 * @type {{
 *   site: import("../web-types/replies").SessionInfo["site"] | null,
 *   device: import("../web-types/replies").SessionInfo["device"] | null,
 *   projects: import("../web-types/replies").ProjectView[],
 *   sessions: import("../web-types/replies").WorkspaceSession[],
 *   loaded: boolean, daemon: boolean, online: boolean, newBuild: string | null,
 *   build: import("../web-types/replies").SessionInfo["build"] | null,
 *   tasks: Record<number, any>,
 *   skills: Record<number, import("../web-types/replies").Command[]>,
 *   push: import("../web-types/replies").PushView | null,
 *   bar: string, hiddenTabs: string[],
 * }}
 */
export const state = {
  site: null,
  device: null,
  projects: [],
  sessions: [],
  // False until the first workspace event: the lists are not known yet.
  loaded: false,
  daemon: true,
  online: true,
  // The server's build when it differs from this page's: the page offers a reload.
  newBuild: null,
  // wsx version, commit, build id and server start, from api/session.
  build: null,
  // Each granted project's task overview by project id, with task_view (docs/web-client-tasks.md).
  tasks: {},
  // The owner's skills by project id, once read (task-words.js `readSkills`).
  skills: {},
  // This device's notification switches and muted sessions (api/push), once read.
  push: null,
  // Where the header bar sits on this device: "top" or "bottom" (ui.js, settings.js).
  bar: "top",
  // The bottom-bar tabs this device hides, by name (ui.js; Settings is never in it).
  hiddenTabs: [],
};

// ^ This page's build: the path segment its modules were loaded from, assets/<build>/.
export const pageBuild = new URL(import.meta.url).pathname.split("/").at(-2);
export function noteBuild(build) {
  if (build && build !== pageBuild && build !== state.newBuild) update({ newBuild: build });
}
// The service worker fetches the new files first, so an offline reload still has them;
// then the page reloads. Drafts are kept on the device (chat.js), so nothing typed is lost.
export async function reloadForBuild() {
  try {
    const registration = await navigator.serviceWorker?.getRegistration();
    await Promise.race([registration?.update(), new Promise((done) => setTimeout(done, 3000))]);
  } catch { /* an update that fails still reloads from the network */ }
  location.reload();
}
// ^ Read once when Settings or a session's menu first needs it; each change answers the new state.
/** @type {Promise<unknown> | null} */
let pushRead = null;
export function loadPush() {
  pushRead ??= api("api/push").then((data) => update({ push: data })).catch((failure) => { pushRead = null; throw failure; });
  return pushRead;
}
export async function setMuted(session, muted) {
  update({ push: await api("api/push/mute", { method: "POST", json: { session, muted } }) });
}
// ^ The last lists the server sent, kept on this device so the next start paints Home from them at once
// while the network answers (docs/web-client.md "First paint"). Only a page the server has answered
// writes it, and a build reads only its own: the shape may change between builds.
const snapshotKey = () => `wsx.snapshot:${new URL(document.baseURI).pathname}`;
const SNAPSHOT_EVERY_MS = 2000;
let live = false;
/** @type {ReturnType<typeof setTimeout> | undefined} */
let saving;
export function restoreSnapshot() {
  try {
    const saved = JSON.parse(localStorage.getItem(snapshotKey()) ?? "null");
    if (saved?.build !== pageBuild || !saved.site) return false;
    update({ site: saved.site, device: saved.device, projects: saved.projects, sessions: saved.sessions, tasks: saved.tasks, loaded: true, daemon: true });
    return true;
  } catch { return false; }
}
/** The device is unpaired or the server refused it: nothing of its lists stays behind. */
export function forgetSnapshot() {
  live = false;
  clearTimeout(saving);
  saving = undefined;
  try { localStorage.removeItem(snapshotKey()); } catch { /* storage may be off: nothing was kept */ }
}
/** The server answered this page: from now on its lists are the ones to keep. */
export function goLive() {
  live = true;
  keepSnapshot();
}
function keepSnapshot() {
  if (!live || saving) return;
  saving = setTimeout(() => {
    saving = undefined;
    const { site, device, projects, sessions, tasks } = state;
    try { localStorage.setItem(snapshotKey(), JSON.stringify({ build: pageBuild, site, device, projects, sessions, tasks })); } catch { /* full or off: the next start waits for the network */ }
  }, SNAPSHOT_EVERY_MS);
}
const listeners = new Set();
let version = 0;
export function update(patch) {
  Object.assign(state, patch);
  version += 1;
  if ("projects" in patch || "sessions" in patch || "tasks" in patch) keepSnapshot();
  showBadge();
  for (const listener of listeners) listener();
}
// ^ The app badge counts what needs the owner, as the server does for a push: blocked agent
// sessions of the lists and every project's task needs (docs/web-client.md "PWA and push").
// The count changes when the data loads and when an opened item is answered.
let badge = null;
const blockedCount = () => listedSessions(state.sessions).filter((session) => isAgent(session) && stateOf(session).key === "blocked").length;
const needsCount = () => Object.values(state.tasks).reduce((sum, overview) => sum + (overview?.counts?.needs ?? 0), 0);
function showBadge() {
  if (!state.loaded || !("setAppBadge" in navigator)) return;
  const count = blockedCount() + needsCount();
  if (count === badge) return;
  badge = count;
  (count ? navigator.setAppBadge(count) : navigator.clearAppBadge()).catch(() => {});
}
export function useStore() {
  const [, renew] = useState(0);
  const rendered = version;
  useEffect(() => {
    const listener = () => renew((count) => count + 1);
    listeners.add(listener);
    // An update between this render and this subscription would be missed.
    if (rendered !== version) listener();
    return () => listeners.delete(listener);
  }, []);
  return state;
}

// `history` and `exchange` events of the stream, for the open chat.
export const events = new EventTarget();

// A screen that reads its data now and again when the stream says it changed: `load` runs on
// each event in `names` (one name or a list) whose detail `wanted` accepts. `deps` as for
// useEffect: the ids that `wanted` and `load` stand for.
export function useEventLoad(names, load, wanted, deps) {
  useEffect(() => {
    const list = [names].flat();
    const changed = (event) => { if (wanted(event.detail)) load(); };
    load();
    for (const name of list) events.addEventListener(name, changed);
    return () => { for (const name of list) events.removeEventListener(name, changed); };
  }, deps);
}

export const can = (capability) => state.site?.capabilities.includes(capability) ?? false;
export const shows = (panel) => state.site?.panels.includes(panel) ?? false;
export const touch = () => matchMedia("(pointer: coarse)").matches || innerWidth < 700;

// State in words. `group` places a session in the inbox; `tone` repeats the word in color.
const STATES = {
  blocked: { word: "needs input", group: "needs", tone: "attention" },
  error: { word: "error", group: "needs", tone: "danger" },
  working: { word: "working", group: "running", tone: "working" },
  done: { word: "done", group: "finished", tone: "muted" },
  idle: { word: "idle", group: "rest", tone: "muted" },
  unknown: { word: "not connected", group: "rest", tone: "muted" },
};
// A session without an agent is a shell: no inbox group, no chat.
export const isAgent = (session) => Boolean(session.agent);
// ^ A task worker (`task-<n>`, `task-<n>-hand`) or a chat's host (`task-<name>`): its task or the
// chat shows it, so the session lists leave it out (the server's `task_session`, wsx-core
// `session_news::is_task_session`; docs/web-client-tasks.md "Home").
export const listedSessions = (sessions) => sessions.filter((session) => !session.task_session);
export function stateOf(session) {
  if (session.exited) return { key: "exited", word: "exited", group: session.agent ? "needs" : null, tone: session.agent ? "danger" : "muted" };
  if (!session.agent) return { key: "shell", word: "open", group: null, tone: "muted" };
  const key = session.agent.attached ? session.agent.state : "unknown";
  return { key, ...(STATES[key] ?? STATES.unknown) };
}

// The screen a session opens on: chat for an agent when the site has it, else the terminal.
export const sessionLink = (session, tab) =>
  `#/s/${session.id}/${tab ?? (isAgent(session) && shows("chat") ? "chat" : "terminal")}`;


// "Seen" is per device: the state a session had when its chat was last opened here.
const SEEN_KEY = "wsx-seen";
const seen = () => readMap(SEEN_KEY);
export const isNew = (session) => seen()[session.id] !== session.state_since_unix_ms;
export function markSeen(session) {
  const known = seen();
  if (known[session.id] === session.state_since_unix_ms) return;
  // Forget sessions that no longer exist, so the record stays small.
  const kept = Object.fromEntries(state.sessions.filter((other) => other.id in known).map((other) => [other.id, known[other.id]]));
  kept[session.id] = session.state_since_unix_ms;
  writeMap(SEEN_KEY, kept);
}

// ^ The one list of the bottom bar's screens: name, link, label, icon and the count on its
// icon, the two counts the app badge sums. The bar, its hidden tabs and Settings > UI read it,
// so a tab added here shows in all three (docs/web-client.md "Screens").
// ^ Machine (docs/panels.md "Machine panels") is there for a device that may read panels: wsxd's
// built-in panel is in it with no project.
export const tabs = () => {
  const list = can("task_view")
    ? [["home", "#/", "Home", "home", needsCount()], ["inbox", "#/sessions", "Sessions", "terminal", blockedCount()]]
    : [["home", "#/", "Inbox", "inbox", blockedCount()], ["projects", "#/projects", "Projects", "projects", 0]];
  if (can("terminal_input") && shows("terminal")) list.push(["machine", "#/machine", "Machine", "panel", 0]);
  return [...list, ["settings", "#/settings", "Settings", "settings", 0]];
};
// ^ The bottom bar holds at most this many tabs (docs/web-client.md "Screens"); Settings > UI
// disables the switches that are off while this many are on.
export const MAX_TABS = 4;
// The tabs this device shows: Settings always, so the way back to the switches stays; of the
// others the first ones in bar order, up to MAX_TABS, whatever a stored list says.
export const shownTabs = (list = tabs()) => {
  let room = MAX_TABS - 1;
  const on = list.filter(([name]) => name === "settings" || !state.hiddenTabs.includes(name));
  return on.length <= MAX_TABS ? on : on.filter(([name]) => name === "settings" || room-- > 0);
};

// Routes: #/ (home: the projects with task_view, else the inbox), #/sessions (the inbox),
// #/projects, #/machine, #/settings[/ui|usage], #/s/<id>/chat|terminal, #/p/<id> (the project's chat with task_view, else the
// sessions), #/p/<id>/sessions, #/p/<id>/files[/<path>] (a folder's path ends in `/`),
// #/c/<chat>[/<sheet>] (a chat, a project's main chat or another one, docs/tasks.md "Chats", with a sheet over it: `task/<n>`,
// `checks[/<item>]`, `panels`, `media`, `rename`, `thread/<row key>` (a thread, docs/design/task-threads.md); a sheet is the end of its window's route, docs/web-client-tasks.md "Routes").
// The older #/p/<id>/<sheet> (`t/<n>` for a task) and #/p/<id>/c/<chat> read as the project's chat or the chat, and App
// replaces them by the window's route.
export const chatHash = (chat) => `#/c/${encodeURIComponent(chat)}`;
// ^ A thread of a chat, by a row key in it (wsx-core `thread::rows_of`).
// The project that runs chat `name` and its `room` (none for the project's main chat, which is
// its manager), from the task overviews: none until they are read, or when no project has it.
export function chatPlace(name) {
  for (const [id, overview] of Object.entries(state.tasks)) {
    if (overview?.main_chat === name) return { id: Number(id), room: null };
    if (overview?.chats?.some((chat) => chat.name === name)) return { id: Number(id), room: name };
  }
  return {};
}
// ^ The sheets over a chat.
const SHEET_NAMES = { __proto__: null, task: "task", panels: "panels", media: "media", deploy: "deploy", rename: "rename", thread: "thread" };
const sheetOf = (name, arg) => {
  const sheet = SHEET_NAMES[name];
  // ^ An older link to a task's page opens its thread.
  if (sheet === "task") return Number(arg) ? { sheet: "thread", item: `task-${Number(arg)}` } : {};
  if (sheet === "deploy") return /^deployed-\d+$/.test(arg ?? "") ? { sheet, item: arg } : {};
  if (sheet === "thread") return /^[a-z]+-[\w-]+$/.test(arg ?? "") ? { sheet, item: arg } : {};
  return sheet ? { sheet } : {};
};
// The end of a route that has a sheet: `/thread/task-7`, `/media`.
/** @param {{ sheet?: string, item?: string }} route */
export const sheetSuffix = ({ sheet, item }) => sheet ? `/${sheet}${item ? `/${item}` : ""}` : "";
// ^ A sheet's link: the open window's route and the sheet, so the chat stays under it. Outside
// a chat of this project it is the older `#/p/<project>/<sheet>`, which App replaces by the project's chat.
/** @param {number | string} project @param {string} sheet @param {string | null} [arg] */
export function sheetHash(project, sheet, arg = null) {
  const [, first, chat] = location.hash.split("/");
  const here = first === "c" && chatPlace(decodeURIComponent(chat)).id === project;
  const at = here ? `#/c/${chat}` : `#/p/${project}`;
  return `${at}/${sheet}${arg != null ? `/${arg}` : ""}`;
}
// ^ The route a tapped notification names (sw.js `take`): only a route of this page, `#/...`.
export function openNotified(data) {
  const hash = data?.open;
  const route = typeof hash === "string" && hash.startsWith("#/");
  if (route && location.hash !== hash) location.hash = hash;
  if (hash) trace("open", { open: hash, set: route, now: location.hash, route: route ? parseRoute(location.hash) : null });
}
// ^ The place a tapped notification kept in the worker (sw.js `take`), the one way a tap reaches the
// page: asked on boot, on return to the page, on focus and when the worker says a tap happened.
// The worker answers once and only within seconds of the tap.
export function askPlace() {
  toWorker({ take: true });
}
// ^ A step of a tap to the worker's trace log (sw.js `trace`); nothing when the site has it off.
export function trace(step, detail = {}) {
  toWorker({ trace: { step, detail } });
}
function toWorker(message) {
  const worker = globalThis.navigator?.serviceWorker;
  worker?.ready.then((registration) => registration.active?.postMessage(message)).catch(() => {});
}
/** @typedef {{ screen: string, id?: number, tab?: string, chat?: string, room?: string | null, task?: number, sheet?: string, item?: string, thread?: string, tray?: string, old?: boolean, file?: string, sub?: string, add?: string | null, workstream?: number, companion?: number, epic?: boolean }} Route */
/** @returns {Route} */
export function parseRoute(hash) {
  const [, first = "", second, third, fourth] = hash.split("/");
  if (first === "s" && Number(second)) return { screen: "session", id: Number(second), tab: third === "terminal" ? "terminal" : "chat" };
  if (first === "w" && Number(second)) {
    const workstream = third === "ws" && Number(fourth) ? Number(fourth) : undefined;
    const companion = third === "companion" && Number(fourth) ? Number(fourth) : undefined;
    const epic = third === "epic" ? true : undefined;
    return { screen: "workstreams", id: Number(second), ...(workstream ? { workstream } : {}), ...(companion ? { companion } : {}), ...(epic ? { epic } : {}) };
  }
  const old = sheetOf(third === "t" ? "task" : third, fourth);
  if (first === "p" && Number(second) && old.sheet) return { screen: "project", id: Number(second), ...old };
  if (first === "c" && second) {
    const chat = decodeURIComponent(second);
    return { screen: "chat", chat, ...chatPlace(chat), ...(third === "threads" ? { tray: "threads" } : sheetOf(third, fourth)) };
  }
  if (first === "p" && Number(second) && third === "c" && fourth) return { screen: "chat", chat: decodeURIComponent(fourth), ...chatPlace(decodeURIComponent(fourth)), old: true };
  if (first === "p" && Number(second)) {
    // ^ `#/p/<project>/files/<path>` opens that file (a manager's message about a routine links
    // it), or the folder when the path ends in `/`.
    if (third === "files" && fourth) {
      try {
        return { screen: "files", id: Number(second), file: hash.split("/").slice(4).map(decodeURIComponent).join("/") };
      } catch {
        return { screen: "files", id: Number(second) };
      }
    }
    return { screen: { files: "files", sessions: "sessions" }[third] ?? "project", id: Number(second) };
  }
  // ^ `#/settings/secrets?add=<project>/<NAME>`: an agent's link to a list's field (docs/secrets.md "Agents").
  if (first === "settings") {
    return { screen: first, sub: second?.split("?")[0], add: new URLSearchParams(hash.split("?")[1] ?? "").get("add") };
  }
  if (first === "projects" || first === "machine") return { screen: first };
  if (first === "sessions") return { screen: "inbox" };
  return { screen: "home" };
}
export function useRoute() {
  const [hash, setHash] = useState(location.hash);
  const rendered = location.hash;
  useEffect(() => {
    const changed = () => setHash(location.hash);
    addEventListener("hashchange", changed);
    // A hash change between this render and this subscription would be missed.
    if (location.hash !== rendered) changed();
    return () => removeEventListener("hashchange", changed);
  }, []);
  // ^ Read again each render: a chat's project comes from the overviews, which load after the route.
  return parseRoute(hash);
}

// ^ Back returns to the screen the reader came from, as the system's swipe back does: both are
// history.back(). Each history entry of this page records its depth and the hash before it; an
// entry opened from outside (a link or a notification) has depth 0, and Back there replaces it
// with its fallback, so a swipe after it does not return (docs/web-client.md "Screens").
let depth = 0;
// ^ A list's scroll place, per entry (depth and hash): its screen remounts on a return, and the
// browser restores only the window's scroll. Held until a reload, one value per entry.
const places = new Map();
// ^ A hash change that a popstate started is a return; an overlay's popstate changes no hash.
/** @type {string | null} */
let popped = null;
let returning = false;
// ^ A dialog or a full-screen viewer over the page is one history entry with the same hash, so the
// system's back closes it before it leaves the screen. `history.state.overlay` counts the open
// ones at an entry.
const overlays = [];
// ^ Safari's own back skips an entry a page added with no tap in the last seconds, and the entry
// that added it (WebKit `itemStartingAtIndexSkippingItemsAddedByJSWithoutUserGesture`), while
// history.back() does not. So with no recent tap `stackUnder` adds its entry only in a history of
// one (nothing before it to skip to), else at the next tap.
/** @type {(() => void) | null} */
let atTap = null;
const screenScroll = () => document.querySelector("#main > .page > .scroll");
export function trackHistory() {
  const known = history.state?.wsx ? history.state : { wsx: true, depth: 0, from: null };
  depth = known.depth;
  history.replaceState(known, "");
  // ^ Reloaded with a dialog open: it is gone, and its entry would take one back that does nothing.
  if (known.overlay) history.back();
  addEventListener("popstate", () => {
    popped = location.href;
    const level = history.state?.overlay ?? 0;
    closeFrom(level);
    // ^ An entry whose overlay is gone (a forward, a screen that changed under it) is stepped past.
    if (level > overlays.length) history.back();
  });
  addEventListener("click", () => atTap?.(), true);
  addEventListener("hashchange", (event) => {
    returning = popped === location.href;
    popped = null;
    const from = new URL(event.oldURL).hash || "#/";
    // ^ The old screen is still drawn: the route renders after this event.
    const scroll = screenScroll();
    if (scroll) places.set(`${depth}${from}`, scroll.scrollTop);
    if (history.state?.wsx) {
      depth = history.state.depth;
      return;
    }
    depth += 1;
    history.replaceState({ wsx: true, depth, from }, "");
  });
}
// After a route renders: a return through history puts the list where it was left.
export function restorePlace() {
  if (!returning) return;
  returning = false;
  const scroll = screenScroll();
  const place = places.get(`${depth}${location.hash || "#/"}`);
  if (scroll && place) scroll.scrollTop = place;
}
// Put `under`, or keep one of its sheets, beneath the current entry, so the system's back goes
// where Back and a sheet's close do: a sheet opened from outside its chat (Home, a notification)
// gets the chat, and a screen opened from outside the page its Back's target.
export function stackUnder(under) {
  atTap = null;
  const from = previous();
  if (from === under || from?.startsWith(`${under}/`)) return;
  const hash = location.hash;
  const push = () => {
    atTap = null;
    if (location.hash !== hash || previous() !== from || overlays.length) return;
    history.replaceState({ wsx: true, depth, from: history.state.from }, "", under);
    depth += 1;
    history.pushState({ wsx: true, depth, from: under }, "", hash);
  };
  if (navigator.userActivation?.isActive === false && history.length > 1) atTap = push;
  else push();
}
// Closes the overlays above `level`, the topmost first.
function closeFrom(level) {
  for (const overlay of overlays.splice(level).reverse()) {
    overlay.close();
    overlay.done?.();
  }
}
// Gives an open overlay its history entry; `close` is called when the system's back takes it.
// Returns the function that leaves it from the page's side: it resolves once the entry is gone,
// so a caller may navigate after it.
export function openOverlay(close) {
  const overlay = { close };
  history.pushState({ ...history.state, overlay: overlays.push(overlay) }, "");
  return () => overlay.gone ??= new Promise((done) => {
    const at = overlays.indexOf(overlay);
    if (at < 0) return done(undefined);
    overlay.done = done;
    // ^ The screen changed under it: its entry is no longer the current one, so nothing goes back.
    if ((history.state?.overlay ?? 0) === overlays.length) history.go(at - overlays.length);
    else closeFrom(at);
  });
}
// The hash of this page's previous history entry, if there is one.
const previous = () => (depth > 0 && history.state?.from) || null;
// The screen Back leads to: the previous entry of this page, else `fallback`.
export const backTarget = (fallback) => previous() ?? fallback;
// ^ The one Back: the top row's Back, a sheet's close (its Back, Escape, a tap beside it, a swipe
// down) and the system's swipe back all take the same step.
export function goBack(fallback) {
  if (previous()) history.back();
  else replaceHash(fallback);
}
// Switch a section or a view of the same screen (a tab, a Settings section, Chat or Terminal)
// without a new history entry, so Back leaves the section instead of walking through the taps.
export function replaceRoute(event, hash) {
  event.preventDefault();
  leaveFor(hash);
}
// ^ The route of a thread named by a row's key, named by its root: the page reports the root
// as its place (places.js), which is what the server compares a push with.
export const rootRoute = (hash, root) => hash.replace(/\/thread\/[^/]+$/, `/thread/${root}`);
// Go to `hash` without a new entry: Back when the previous entry is `hash`, else replace this
// entry, so the next Back does not return to the screen left.
export function leaveFor(hash) {
  if (previous() === hash) history.back();
  else replaceHash(hash);
}
export function replaceHash(hash) {
  if (location.hash === hash) return;
  const oldURL = location.href;
  history.replaceState(history.state, "", hash);
  dispatchEvent(new HashChangeEvent("hashchange", { oldURL, newURL: location.href }));
}
