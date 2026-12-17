// A tapped notification opens its thread at the message it names (web/threads.js `ThreadPage`),
// also when the sheet's dialog is still closed as the page's first effects run (web/tasks.js
// `Sheet` opens it in its own, later effect): the real `ThreadPage` and `useFollowEnd` on stub
// hooks that run effects and a stub log that scrolls only while its dialog shows. Run by interact.rs
// with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

// ^ The page's hooks: a component's slots kept between renders, its effects run by `flush` when
// their dependencies changed (layout effects first), cleanups before the next run.
const HOOKS = `data:text/javascript,${encodeURIComponent(`
  let slots = [], at = 0, effects = [];
  const slot = (make) => at < slots.length ? slots[at++] : (slots[at++] = make());
  export const useRef = (value) => slot(() => ({ current: value }));
  export const useState = (value) => { const state = slot(() => ({ value })); return [state.value, (next) => { state.value = next; }]; };
  export const useCallback = (fn) => slot(() => fn);
  export const useMemo = (fn) => fn();
  const effect = (layout) => (fn, deps) => {
    const held = slot(() => ({ deps: undefined, cleanup: undefined, ran: false }));
    const changed = !held.ran || !deps || deps.some((dep, index) => !Object.is(dep, held.deps?.[index]));
    if (changed) effects.push({ held, fn, deps, layout });
  };
  export const useEffect = effect(false);
  export const useLayoutEffect = effect(true);
  export const mount = (component) => {
    slots = [];
    const render = () => { at = 0; effects = []; return component(); };
    const flush = () => {
      for (const layout of [true, false]) for (const { held, fn, deps, layout: is } of effects.filter((e) => e.layout === layout)) {
        held.cleanup?.();
        held.ran = true;
        held.deps = deps;
        held.cleanup = fn();
      }
      effects = [];
    };
    return { render, flush };
  };`)}`;
register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./preact-hooks.js") return { url: ${JSON.stringify(HOOKS)}, shortCircuit: true };
    const vendored = /^\\.\\/(preact|preact-hooks|htm|markdown-it|mermaid|highlight)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);

const noop = new Proxy(function () {}, { get: () => noop, apply: () => noop });
globalThis.markdownit = noop;
const ROW = 100;
const BOX = 700;
const place = { hash: "#/c/wsx/thread/reply-25" };
let resizers = [];
Object.assign(globalThis, {
  requestAnimationFrame: () => 0,
  ResizeObserver: class { constructor(fn) { this.fn = fn; } observe() { resizers.push(this.fn); } unobserve() {} disconnect() { resizers = resizers.filter((fn) => fn !== this.fn); } },
  MutationObserver: class { observe() {} disconnect() {} },
  localStorage: { getItem: () => null, setItem: () => {} },
  document: { visibilityState: "visible", body: { getBoundingClientRect: () => ({ top: 0 }) }, addEventListener() {} },
  addEventListener: () => {},
  dispatchEvent: () => true,
  HashChangeEvent: class {},
  history: { state: { wsx: true, depth: 0 }, replaceState: (_, __, url) => { place.hash = url; } },
  setTimeout: () => 0,
});
Object.defineProperty(globalThis, "location", { configurable: true, value: { get hash() { return place.hash; }, get href() { return `https://wsx.test/${place.hash}`; } } });
Object.defineProperty(globalThis, "navigator", { configurable: true, value: {} });

const { mount } = await import(HOOKS);
const { ThreadPage } = await import("../web/threads.js");

// A thread's log in a dialog that is `shown` or not: a closed dialog has no height, and
// `scrollIntoView` there moves nothing, as in a browser.
function dialogLog(keys) {
  const dialog = { shown: false };
  let top = 0;
  const rows = keys.map((key, at) => ({
    nodeType: 1, isConnected: true, dataset: { key, at: String(at + 1) }, offsetTop: at * ROW, offsetHeight: ROW,
    scrollIntoView(options) { if (dialog.shown) top = Math.max(0, this.offsetTop - (options?.block === "start" ? 0 : BOX / 2)); },
  }));
  const log = {
    children: rows, style: {}, offsetWidth: 390, clientWidth: 390,
    parentElement: { style: { setProperty() {} } },
    get clientHeight() { return dialog.shown ? BOX : 0; },
    get scrollHeight() { return rows.length * ROW; },
    get scrollTop() { return top; },
    set scrollTop(value) { if (dialog.shown) top = Math.min(Math.max(value, 0), this.scrollHeight - this.clientHeight); },
    getBoundingClientRect() { return { top: 0, bottom: this.clientHeight }; },
    // ^ The first bubble that asks is the one at `asks`, when the thread has one.
    querySelector: (selector) => selector === ".ask-bubble, .ask-options" ? (log.asks == null ? null : { closest: () => rows[log.asks] })
      : rows.find((row) => selector === `[data-key="${row.dataset.key}"]`) ?? null,
    addEventListener() {}, removeEventListener() {},
  };
  return { dialog, log, rows };
}

const walk = (node, seen = []) => {
  if (node == null || typeof node !== "object") return seen;
  if (Array.isArray(node)) return node.reduce((all, child) => walk(child, all), seen);
  seen.push(node);
  return walk(node.props?.children, seen);
};

// The thread `task-4`: its root and twenty replies, the tapped one near the top.
const KEYS = ["task-4", ...Array.from({ length: 20 }, (_, at) => `reply-${at + 10}`)];
const rows = KEYS.map((key, at) => ({ key, kind: "message", at: at + 1, ...(at ? { thread: "task-4" } : {}), author: "manager", name: "Lead", text: key }));

test("a thread opened at a row waits for its dialog to show, then scrolls to the row, marks it and names the root", () => {
  place.hash = "#/c/wsx/thread/reply-25";
  const { dialog, log, rows: nodes } = dialogLog(KEYS);
  const page = mount(() => ThreadPage({ project: 1, item: "reply-25", rows, draw: () => null, onClose() {}, onReply() {} }));
  const vnode = page.render();
  const ref = walk(vnode).find((node) => String(node.props?.class).includes("thread-log")).ref;
  if (typeof ref === "function") ref(log);
  else ref.current = log;
  page.flush();
  assert.equal(log.scrollTop, 0, "a closed dialog cannot scroll");
  assert.equal(place.hash, "#/c/wsx/thread/reply-25", "the aim is not spent");
  // ^ The sheet's effect opens the dialog; the log gets its height.
  dialog.shown = true;
  for (const resize of resizers) resize([]);
  const target = nodes[KEYS.indexOf("reply-25")];
  assert.equal(log.scrollTop, target.offsetTop - BOX / 2, "the row is in the middle of the log");
  assert.equal(target.dataset.found, "", "marked");
  assert.equal(place.hash, "#/c/wsx/thread/task-4", "the route names the root now");
});

// ^ Where a task's thread opens is its root's `opens` (wsx-core `thread::Opens`): the head of the
// task for `top`, its ask for `ask`, the end for `end` and for a root that says nothing.
for (const [opens, expected, words] of [["top", 0, "the top, where the task's head is"], ["ask", 12 * ROW, "the first bubble that asks"], ["end", 21 * ROW - BOX, "the end"], [undefined, 21 * ROW - BOX, "the end"]]) {
  test(`a thread whose root opens at ${opens} opens at ${words}`, () => {
    place.hash = "#/c/wsx/thread/task-4";
    const { dialog, log } = dialogLog(KEYS);
    dialog.shown = true;
    log.asks = 12;
    const root = { ...rows[0], opens };
    const page = mount(() => ThreadPage({ project: 1, item: "task-4", rows: [root, ...rows.slice(1)], draw: () => null, onClose() {}, onReply() {} }));
    const ref = walk(page.render()).find((node) => String(node.props?.class).includes("thread-log")).ref;
    if (typeof ref === "function") ref(log);
    else ref.current = log;
    page.flush();
    assert.equal(log.scrollTop, expected);
  });
}

// ^ Land while the thread is open: the ask goes and the root's `opens` turns from `ask` to `top`; the log goes
// to the task's head, not on standing where the ask card was.
test("a task that lands while its thread is open takes the log from its ask to its head", () => {
  place.hash = "#/c/wsx/thread/task-4";
  const { dialog, log } = dialogLog(KEYS);
  dialog.shown = true;
  log.asks = 12;
  let opens = "ask";
  const page = mount(() => ThreadPage({ project: 1, item: "task-4", rows: [{ ...rows[0], opens }, ...rows.slice(1)], draw: () => null, onClose() {}, onReply() {} }));
  const ref = walk(page.render()).find((node) => String(node.props?.class).includes("thread-log")).ref;
  if (typeof ref === "function") ref(log);
  else ref.current = log;
  page.flush();
  assert.equal(log.scrollTop, 12 * ROW, "at the ask");
  opens = "top";
  log.asks = null;
  page.render();
  page.flush();
  assert.equal(log.scrollTop, 0, "at the head once it landed");
});

// ^ The owner's place is theirs: any other change of `opens` while the thread is open (a new question, a task
// that stops, one that ends) leaves the log where the owner reads.
for (const [from, to] of [["end", "ask"], ["end", "top"], ["top", "ask"], ["ask", "end"]]) {
  test(`a thread whose root goes from ${from} to ${to} while it is open keeps the owner's place`, () => {
    place.hash = "#/c/wsx/thread/task-4";
    const { dialog, log } = dialogLog(KEYS);
    dialog.shown = true;
    log.asks = 12;
    let opens = from;
    const page = mount(() => ThreadPage({ project: 1, item: "task-4", rows: [{ ...rows[0], opens }, ...rows.slice(1)], draw: () => null, onClose() {}, onReply() {} }));
    const ref = walk(page.render()).find((node) => String(node.props?.class).includes("thread-log")).ref;
    if (typeof ref === "function") ref(log);
    else ref.current = log;
    page.flush();
    log.scrollTop = 5 * ROW;
    opens = to;
    page.render();
    page.flush();
    assert.equal(log.scrollTop, 5 * ROW, "where the owner was reading");
  });
}

// ^ A task older than the rows read has no root row here: the task's own detail, read for its head,
// says where the thread opens (`TaskDetail::opens`), and the log goes there once it does.
for (const [opens, expected] of [["top", 0], ["end", 21 * ROW - BOX]]) {
  test(`a task thread with no root row opens at ${opens} once the task's detail says so`, () => {
    place.hash = "#/c/wsx/thread/task-4";
    const { dialog, log } = dialogLog(KEYS);
    dialog.shown = true;
    const older = rows.slice(1).map((row) => ({ ...row, opens: undefined }));
    const page = mount(() => ThreadPage({ project: 1, item: "task-4", rows: older, draw: () => null, onClose() {}, onReply() {} }));
    const first = walk(page.render());
    const ref = first.find((node) => String(node.props?.class).includes("thread-log")).ref;
    if (typeof ref === "function") ref(log);
    else ref.current = log;
    page.flush();
    assert.equal(log.scrollTop, 21 * ROW - BOX, "the log opens at its end until the task is read");
    first.find((node) => node.props?.onOpens).props.onOpens(opens);
    page.render();
    page.flush();
    assert.equal(log.scrollTop, expected);
  });
}

// ^ The sheet keeps one `ThreadPage` from thread to thread (a Chain row or a `#n` chip opens another
// task in it): after a row route, the next thread opens by its own `opens`.
test("the next thread opens by its own opens after a thread opened at a row", () => {
  place.hash = "#/c/wsx/thread/reply-25";
  const { dialog, log, rows: nodes } = dialogLog(KEYS);
  dialog.shown = true;
  let item = "reply-25";
  let shownRows = rows.slice(1);
  const page = mount(() => ThreadPage({ project: 1, item, rows: shownRows, draw: () => null, onClose() {}, onReply() {} }));
  const ref = walk(page.render()).find((node) => String(node.props?.class).includes("thread-log")).ref;
  if (typeof ref === "function") ref(log);
  else ref.current = log;
  page.flush();
  assert.equal(log.scrollTop, nodes[KEYS.indexOf("reply-25")].offsetTop - BOX / 2, "at the row the route names");
  item = "task-9";
  shownRows = [{ ...rows[0], key: "task-9", opens: "top" }, ...rows.slice(1).map((row) => ({ ...row, thread: "task-9" }))];
  place.hash = "#/c/wsx/thread/task-9";
  page.render();
  page.flush();
  assert.equal(log.scrollTop, 0, "the other task opens at its top");
});

// ^ A task opened at its card shows its state at the top of its topic. The row aim then rewrites
// the route to the topic's root, and the state stays: it is the page's task for that topic.
test("a task's state stays after the aim rewrote the route from its card to its topic", () => {
  place.hash = "#/c/wsx/thread/task-4";
  const keys = ["message-7", "task-4", "reply-9"];
  const { dialog, log } = dialogLog(keys);
  dialog.shown = true;
  const topic = [
    { key: "message-7", kind: "message", at: 1, author: "owner", text: "root", tasks: [{ id: 4 }] },
    { key: "task-4", kind: "line", at: 2, task: 4, thread: "message-7", text: "#4 waits" },
    { key: "reply-9", kind: "message", at: 3, thread: "message-7", author: "manager", text: "ok" },
  ];
  let item = "task-4";
  const page = mount(() => ThreadPage({ project: 1, item, rows: topic, draw: () => null, onClose() {}, onReply() {} }));
  const state = (vnode) => walk(vnode).find((node) => node.props?.onOpens);
  const first = page.render();
  const ref = walk(first).find((node) => String(node.props?.class).includes("thread-log")).ref;
  if (typeof ref === "function") ref(log);
  else ref.current = log;
  assert.equal(state(first)?.props.task, 4, "the state shows at the card");
  page.flush();
  assert.equal(place.hash, "#/c/wsx/thread/message-7", "the aim named the topic");
  item = "message-7";
  const second = page.render();
  assert.equal(state(second)?.props.task, 4, "the state stays once the route names the topic");
  item = "message-9";
  assert.equal(state(page.render()), undefined, "another thread has no task's state");
  item = "message-7";
  assert.equal(state(page.render()), undefined, "the topic opened plain does not bring the task's state back");
});
