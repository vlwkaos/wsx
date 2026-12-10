// The system's back (Safari's swipe and button) goes where wsx's own Back does (web/store.js
// `stackUnder` and `openOverlay`, web/ui.js `Back` and `useOverlay`): stub hooks and a stub
// history that skips entries as WebKit's does, no browser. Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

// ^ Effects run at once; `unmount` runs their cleanups.
const HOOKS = `data:text/javascript,${encodeURIComponent(`
  let cleanups = [];
  export const useRef = (value) => ({ current: value });
  export const useState = (value) => [typeof value === "function" ? value() : value, () => {}];
  export const useCallback = (fn) => fn;
  export const useMemo = (fn) => fn();
  export const useEffect = (fn) => { cleanups.push(fn()); };
  export const useLayoutEffect = useEffect;
  export const unmount = () => { for (const cleanup of cleanups.splice(0)) cleanup?.(); };`)}`;
register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./preact-hooks.js") return { url: ${JSON.stringify(HOOKS)}, shortCircuit: true };
    const vendored = /^\\.\\/(preact|htm)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);

// A tab's history. `flagged` marks an entry the page added with no recent tap.
let entries, index, listeners, tapped;
const URL_BASE = "http://wsx.test/";
const emit = (kind, event = {}) => { for (const fn of listeners[kind] ?? []) fn(event); };
const hashOf = (url) => url.slice(url.indexOf("#"));
const move = (to) => {
  const old = entries[index].url;
  index = to;
  emit("popstate");
  if (entries[index].url !== old) emit("hashchange", { oldURL: old, newURL: entries[index].url });
};
const enter = (state, url, flagged) => {
  entries.splice(index + 1, Infinity, { state, url, flagged });
  index += 1;
};
const absolute = (url) => url.startsWith("#") ? URL_BASE + url : url;
Object.assign(globalThis, {
  addEventListener: (kind, fn) => { (listeners[kind] ??= []).push(fn); },
  removeEventListener: () => {},
  dispatchEvent: (event) => { emit(event.type, event); return true; },
  HashChangeEvent: class { constructor(type, init) { Object.assign(this, { type }, init); } },
  document: { querySelector: () => null },
  history: {
    get state() { return entries[index].state; },
    get length() { return entries.length; },
    pushState(state, _, url) { enter(state, url ? absolute(url) : entries[index].url, !tapped); },
    replaceState(state, _, url) { Object.assign(entries[index], { state, url: url ? absolute(url) : entries[index].url }); },
    go(delta) { setImmediate(() => move(index + delta)); },
    back() { this.go(-1); },
  },
  location: {
    get href() { return entries[index].url; },
    get hash() { return hashOf(entries[index].url); },
    // ^ A link or an assignment: a new entry, then popstate and hashchange.
    set hash(value) {
      const old = entries[index].url;
      enter(null, absolute(value), false);
      emit("popstate");
      emit("hashchange", { oldURL: old, newURL: entries[index].url });
    },
  },
});
Object.defineProperty(globalThis, "navigator", { configurable: true, value: { userActivation: { get isActive() { return tapped; } } } });

const store = await import("../web/store.js");
const { Back, useOverlay } = await import("../web/ui.js");
const { unmount } = await import(HOOKS);
store.state.site = { capabilities: [], panels: [] };

const settled = () => new Promise((done) => setTimeout(done, 5));
const at = () => location.hash;
// The page loaded at `hash`, after the pages `before` of the same tab.
function boot(hash, before = []) {
  entries = [...before, hash].map((each) => ({ state: null, url: absolute(each), flagged: false }));
  index = entries.length - 1;
  listeners = {};
  tapped = false;
  store.trackHistory();
}
function tap() { tapped = true; emit("click"); }
// Safari's own back, which no script sees coming: WebKit
// `itemStartingAtIndexSkippingItemsAddedByJSWithoutUserGesture`.
async function swipe() {
  tapped = false;
  let to = index - 1;
  if (to >= 0 && entries[index].flagged) {
    while (to >= 0 && entries[to].flagged) to -= 1;
    if (to > 0) to -= 1;
  }
  assert.ok(to >= 0, `swipe from ${at()} leaves wsx`);
  move(to);
  await settled();
}

test("a thread opened from Home: back shows its chat, then Home, as the sheet's Back does", async () => {
  boot("#/");
  tap();
  location.hash = "#/c/main/thread/task-4";
  store.stackUnder("#/c/main");
  assert.equal(store.backTarget(""), "#/c/main");
  await swipe();
  assert.equal(at(), "#/c/main");
  await swipe();
  assert.equal(at(), "#/");
});

test("a sheet opened from a sheet of the same chat keeps that sheet beneath", async () => {
  boot("#/");
  tap();
  location.hash = "#/c/main";
  location.hash = "#/c/main/thread/task-4";
  store.stackUnder("#/c/main");
  location.hash = "#/c/main/task/4";
  store.stackUnder("#/c/main");
  await swipe();
  assert.equal(at(), "#/c/main/thread/task-4");
});

test("a screen opened from a link after another page: back stays in wsx once the page was tapped", async () => {
  boot("#/s/3/chat", ["#other-page"]);
  Back({ fallback: "#/" });
  assert.equal(history.length, 2, "nothing added with no tap: Safari would skip it and the page");
  tap();
  assert.equal(store.backTarget(""), "#/");
  // ^ The tap that stacked it also opens a dialog: the dialog's entry goes above the stacked one.
  let open = true;
  store.openOverlay(() => { open = false; });
  await swipe();
  assert.deepEqual([at(), open], ["#/s/3/chat", false]);
  await swipe();
  assert.equal(at(), "#/");
});

test("a thread opened by a notification in a new window: back shows the chat before any tap", async () => {
  boot("#/c/main/thread/task-4");
  // ^ The header's Back under the sheet leaves the stacking to the sheet, whose chat goes first.
  Back({ fallback: "#/" });
  assert.equal(history.length, 1);
  store.stackUnder("#/c/main");
  await swipe();
  assert.equal(at(), "#/c/main");
  // ^ The chat's own Back target follows at the next tap.
  Back({ fallback: "#/" });
  tap();
  await swipe();
  assert.equal(at(), "#/");
});

test("a dialog or a viewer: back closes it and the screen stays", async () => {
  boot("#/");
  tap();
  location.hash = "#/c/main";
  let closed = 0;
  const dialog = { open: false, showModal() { this.open = true; }, close() { this.open = false; } };
  useOverlay({ current: dialog }, () => { closed += 1; });
  await swipe();
  assert.deepEqual([at(), dialog.open, closed], ["#/c/main", false, 1]);
  unmount();
  await swipe();
  assert.equal(at(), "#/");
});

test("two overlays close one at a time, and a button's close takes its entry with it", async () => {
  boot("#/");
  tap();
  const open = [];
  const leave = ["new chat", "add project"].map((name) => { open.push(name); return store.openOverlay(() => open.splice(open.indexOf(name), 1)); });
  await swipe();
  assert.deepEqual(open, ["new chat"]);
  await leave[0]();
  assert.deepEqual([open, index], [[], 0]);
  // ^ What follows the close is a screen above Home, not above the dialog's entry.
  location.hash = "#/c/research";
  await swipe();
  assert.equal(at(), "#/");
});

test("a link followed out of a dialog: back returns to the screen under it, not past it", async () => {
  boot("#/");
  tap();
  location.hash = "#/c/main";
  let open = true;
  store.openOverlay(() => { open = false; });
  location.hash = "#/c/research";
  assert.equal(open, false);
  await swipe();
  assert.deepEqual([at(), index], ["#/c/main", 1]);
});

test("a reload with a dialog open leaves no entry that does nothing", async () => {
  boot("#/");
  tap();
  location.hash = "#/c/main";
  store.openOverlay(() => {});
  const kept = entries;
  listeners = {};
  store.trackHistory();
  await settled();
  assert.deepEqual([index, kept.length], [1, 3]);
  await swipe();
  assert.equal(at(), "#/");
});

test("the rename sheet is a route over its chat", async () => {
  boot("#/");
  tap();
  location.hash = "#/c/main";
  location.hash = "#/c/main/rename";
  assert.equal(store.parseRoute(at()).sheet, "rename");
  await swipe();
  assert.equal(at(), "#/c/main");
});

test("each folder and file of the files screen is a route", async () => {
  boot("#/p/1/files");
  tap();
  location.hash = "#/p/1/files/src/";
  location.hash = "#/p/1/files/src/a%20b.rs";
  assert.equal(store.parseRoute(at()).file, "src/a b.rs");
  await swipe();
  assert.equal(store.parseRoute(at()).file, "src/");
  await swipe();
  assert.equal(store.parseRoute(at()).file, undefined);
});
