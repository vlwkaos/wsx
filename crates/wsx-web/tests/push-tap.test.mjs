// A tap on a notification opens its place (web/sw.js `notificationclick`, web/store.js
// `openNotified`), and every `url` a push carries is a route the page opens (`parseRoute`): no
// browser, a stub worker scope and stub hooks. Run by interact.rs with `node --test`.
import { register } from "node:module";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";

const HOOKS = `data:text/javascript,${encodeURIComponent(`
  export const useRef = (value) => ({ current: value });
  export const useState = (value) => [typeof value === "function" ? value() : value, () => {}];
  export const useCallback = (fn) => fn;
  export const useMemo = (fn) => fn();
  export const useEffect = () => {};
  export const useLayoutEffect = useEffect;`)}`;
register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./preact-hooks.js") return { url: ${JSON.stringify(HOOKS)}, shortCircuit: true };
    const vendored = /^\\.\\/(preact|htm)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);

const page = { hash: "#/", set(value) { this.hash = value; } };
const place = { hash: "#/" };
Object.defineProperty(globalThis, "location", { configurable: true, value: place });
Object.defineProperty(globalThis, "navigator", { configurable: true, value: {} });
globalThis.addEventListener = () => {};
globalThis.document = { addEventListener() {} };
const store = await import("../web/store.js");

// ^ The urls the server sends (tasks.rs `attention`, `wrote`; events.rs `agent_payload`).
const URLS = [
  ["#/c/wsx/thread/task-4", { chat: "wsx", sheet: "thread", item: "task-4" }],
  ["#/c/wsx/thread/reply-12", { chat: "wsx", sheet: "thread", item: "reply-12" }],
  ["#/c/wsx/thread/message-3", { chat: "wsx", sheet: "thread", item: "message-3" }],
  ["#/c/wsx", { chat: "wsx" }],
  ["#/s/12/chat", { screen: "session", id: 12, tab: "chat" }],
];

test("every url a push carries parses to the place it names, never Home", () => {
  for (const [url, want] of URLS) {
    const route = store.parseRoute(url);
    assert.notEqual(route.screen, "home", url);
    assert.deepEqual(Object.fromEntries(Object.keys(want).map((key) => [key, route[key]])), want, url);
  }
});

test("the page opens the route a tapped notification names, and only a route", () => {
  for (const [url] of URLS) {
    place.hash = "#/";
    store.openNotified({ open: url });
    assert.equal(place.hash, url);
  }
  place.hash = "#/";
  for (const wrong of [undefined, {}, { open: "https://example.org/" }, { open: "" }, { open: 7 }]) {
    store.openNotified(wrong);
    assert.equal(place.hash, "#/");
  }
});

// The worker file as the server serves it (placeholders filled), run on a stub scope.
function worker(windows) {
  const log = { opened: [], posted: [], focused: 0, closed: 0, navigated: 0 };
  const listeners = {};
  const scope = "https://wsx.test/";
  const client = {
    url: `${scope}#/`,
    postMessage: (message) => log.posted.push(message),
    focus: async () => { log.focused += 1; },
    // ^ What a window the worker does not control does.
    navigate: async () => { log.navigated += 1; throw new TypeError("not controlled"); },
  };
  const self = {
    registration: { scope },
    addEventListener: (name, fn) => { listeners[name] = fn; },
    clients: {
      matchAll: async () => (windows ? [client] : []),
      openWindow: async (url) => { log.opened.push(url); },
      claim: async () => {},
    },
  };
  const source = readFileSync(new URL("../web/sw.js", import.meta.url), "utf8")
    .replace("__WSX_CACHE__", "c").replace("__WSX_SHELL__", "[]").replace("__WSX_LAZY__", "[]").replace("__WSX_ICON__", "i.png");
  vm.runInNewContext(source, { self, navigator: {}, caches: {}, URL, console });
  const tap = async (url) => {
    let done;
    listeners.notificationclick({
      notification: { close: () => { log.closed += 1; }, data: { url } },
      waitUntil: (promise) => { done = promise; },
    });
    await done;
  };
  return { log, tap };
}

test("a tap tells an open window its route and focuses it; navigate is not used", async () => {
  const { log, tap } = worker(true);
  await tap("#/c/wsx/thread/task-4");
  // ^ JSON: the worker ran in its own realm.
  assert.equal(JSON.stringify(log.posted), JSON.stringify([{ open: "#/c/wsx/thread/task-4" }]));
  assert.equal(log.focused, 1);
  assert.deepEqual([log.opened, log.navigated, log.closed], [[], 0, 1]);
});

test("a tap with no window opens the app at the route; an unknown url opens it at Home", async () => {
  const { log, tap } = worker(false);
  await tap("#/s/12/chat");
  await tap(undefined);
  await tap("https://elsewhere.test/");
  assert.deepEqual(log.opened, ["https://wsx.test/#/s/12/chat", "https://wsx.test/", "https://wsx.test/"]);
});
