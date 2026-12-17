// Where a chat's or a thread's log is scrolled (web/lib.js `useFollowEnd`) while a finger drag or
// the momentum of a flick still runs, after "Jump to latest" and at a render: stub hooks and a stub log, no browser. Run by
// interact.rs with `node --test`.
import { register } from "node:module";
import { mock, test } from "node:test";
import assert from "node:assert/strict";

// ^ The page's hooks as far as the log needs them: each render of one hook gets its slots back.
const HOOKS = `data:text/javascript,${encodeURIComponent(`
  let slots = [], at = 0;
  const slot = (make) => at < slots.length ? slots[at++] : (slots[at++] = make());
  export const useRef = (value) => slot(() => ({ current: value }));
  export const useState = (value) => { const state = slot(() => ({ value })); return [state.value, (next) => { state.value = next; }]; };
  export const useCallback = (fn) => slot(() => fn);
  export const useMemo = (fn) => fn();
  export const useEffect = () => {};
  export const useLayoutEffect = () => {};
  export const mount = (hook) => { slots = []; return () => { at = 0; return hook(); }; };`)}`;
register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./preact-hooks.js") return { url: ${JSON.stringify(HOOKS)}, shortCircuit: true };
    const vendored = /^\\.\\/(preact|htm)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);

let clock = 1000;
mock.method(performance, "now", () => clock);
let frames = [];
let resized, added;
Object.assign(globalThis, {
  requestAnimationFrame: (fn) => frames.push(fn),
  ResizeObserver: class { constructor(fn) { resized = () => fn([]); } observe() {} unobserve() {} disconnect() {} },
  MutationObserver: class { constructor(fn) { added = () => fn([]); } observe() {} disconnect() {} },
  localStorage: { getItem: () => null, setItem: () => {} },
  document: { visibilityState: "visible", body: { getBoundingClientRect: () => ({ top: 0 }) } },
  dispatchEvent: () => true,
});
const frame = () => { const now = frames; frames = []; for (const fn of now) fn(); };

const { mount } = await import(HOOKS);
const { useFollowEnd } = await import("../web/lib.js");

const ROW = 100;
const BOX = 700;
// A log of 60 rows, opened at its end.
function open(rows = 60) {
  const listeners = {};
  let top = 0;
  const log = {
    children: [], style: {}, clientHeight: BOX, offsetWidth: 390, clientWidth: 390,
    parentElement: { style: { setProperty() {} } },
    get scrollHeight() { return this.children.length * ROW; },
    get scrollTop() { return top; },
    set scrollTop(value) { top = Math.min(Math.max(value, 0), this.scrollHeight - this.clientHeight); },
    getBoundingClientRect() { return { top: 0, bottom: this.clientHeight }; },
    querySelector: () => null,
    addEventListener: (kind, fn) => { listeners[kind] = fn; },
    removeEventListener: () => {},
  };
  const addRow = () => {
    const at = log.children.length;
    log.children.push({
      nodeType: 1, isConnected: true, dataset: { key: `r${at}`, at: String(at + 1), in: "" }, offsetTop: at * ROW, offsetHeight: ROW,
      scrollIntoView() { log.scrollTop = this.offsetTop - BOX / 2; },
    });
    added?.();
  };
  frames = [];
  added = null;
  for (let at = 0; at < rows; at++) addRow();
  const render = mount(() => useFollowEnd("test", true));
  render().log(log);
  resized();

  const emit = (type, touches) => listeners[type]?.({ type, touches, timeStamp: clock });
  // ^ A move of the log that the page did not make, 16 ms after the one before, and its event.
  const scroll = (to, after = 16) => { clock += after; log.scrollTop = to; render().scrolled(); };
  const drag = (by) => { emit("touchmove", [{}]); scroll(log.scrollTop - by); };
  const wheel = (by) => { clock += 16; emit("wheel"); scroll(log.scrollTop + by, 0); };
  return {
    log, addRow, emit, scroll, drag, wheel, render,
    resize: () => resized(),
    away: () => render().away,
    end: () => log.scrollHeight - log.clientHeight,
    jump: () => { clock += 16; render().toEnd(); },
  };
}
// A finger that went up the log and left the end.
function scrolledUp() {
  const page = open();
  page.emit("touchstart", [{}]);
  for (let step = 0; step < 15; step++) page.drag(20);
  assert.equal(page.away(), true);
  return page;
}

function atEnd(page, when) {
  assert.equal(page.log.scrollTop, page.end(), `at the end ${when}`);
  assert.equal(page.away(), false, `no button ${when}`);
}

test("a jump during a finger drag holds the end, also over the rest of the drag and its momentum", () => {
  const page = scrolledUp();
  page.jump();
  atEnd(page, "after the tap");
  for (let step = 0; step < 10; step++) page.drag(20);
  atEnd(page, "while the finger goes on");
  // ^ A finger that rests, then moves again.
  clock += 1000;
  page.drag(120);
  atEnd(page, "after the finger rested");
  page.emit("touchend", []);
  for (let step = 1; step <= 30; step++) page.scroll(page.end() - 400 + step);
  atEnd(page, "after the momentum");
  page.addRow();
  atEnd(page, "with a new row");
});

test("a jump during momentum holds the end and stops the momentum with a drawn frame", () => {
  const page = scrolledUp();
  page.emit("touchend", []);
  let own = page.log.scrollTop - 100;
  page.scroll(own);
  page.jump();
  // ^ A frame's callbacks run before it draws: hidden overflow must still be there after the first.
  frame();
  assert.equal(page.log.style.overflowY, "hidden");
  frame();
  assert.equal(page.log.style.overflowY, "");
  // ^ A momentum that went on writes its own place again.
  for (let step = 0; step < 60; step++) page.scroll(own -= 10);
  // ^ Its tail goes on by a pixel at a time.
  for (let step = 0; step < 20; step++) page.scroll(page.log.scrollTop - 1);
  atEnd(page, "after the momentum");
  page.addRow();
  atEnd(page, "with a new row");
});

test("a jump while a wheel's momentum runs holds the end", () => {
  const page = open();
  for (let step = 0; step < 15; step++) page.wheel(-20);
  assert.equal(page.away(), true);
  page.jump();
  for (let step = 0; step < 40; step++) page.wheel(-10);
  atEnd(page, "after the wheel's momentum");
});

test("after a jump the reader leaves the end again", () => {
  for (const [how, leave] of [
    ["a new touch", (page) => { page.emit("touchend", []); page.emit("touchstart", [{}]); page.drag(200); }],
    ["a scroll after a quiet time", (page) => { page.emit("touchend", []); page.scroll(page.end() - 200, 1000); }],
    ["a scroll while a reply grows", (page) => {
      page.emit("touchend", []);
      for (let row = 0; row < 10; row++) {
        clock += 100;
        page.addRow();
        // ^ The event of the page's own move to the new end.
        page.render().scrolled();
      }
      page.scroll(page.end() - 200);
    }],
    ["a new wheel gesture at once", (page) => { page.emit("touchend", []); page.wheel(-200); }],
    ["a press on the scrollbar", (page) => { page.emit("touchend", []); page.emit("pointerdown"); page.scroll(page.end() - 200); }],
    ["a key", (page) => { page.emit("touchend", []); page.emit("keydown"); page.scroll(page.end() - 200); }],
    ["a quote's tap", (page) => { page.render().reveal(page.log.children[10]); page.addRow(); }],
  ]) {
    const page = scrolledUp();
    page.jump();
    leave(page);
    assert.ok(page.log.scrollTop < page.end() - 80, `left the end with ${how}`);
    assert.equal(page.away(), true, `the button shows after ${how}`);
  }
});

test("a find's match near the end keeps its place after a jump", () => {
  const page = scrolledUp();
  page.jump();
  page.render().reveal(page.log.children[56]);
  const place = page.log.scrollTop;
  assert.ok(place < page.end(), "the match is above the end");
  page.resize();
  assert.equal(page.log.scrollTop, place);
});

// ^ A poll renders the chat (the thread sheet draws its rows again) and the log settles after it.
// iOS moves the log on its own thread, so that can be before the move's scroll event, with no
// finger on the log: the log must stay where the momentum or the bounce has it.
test("a render during a flick leaves the log where the momentum has it", () => {
  const page = scrolledUp();
  page.emit("touchend", []);
  let own = page.log.scrollTop;
  for (let step = 0; step < 5; step++) {
    page.log.scrollTop = own -= 30;
    page.resize();
    assert.equal(page.log.scrollTop, own, `momentum frame ${step}`);
    page.scroll(own);
  }
});

// A thread that is still opening grows its box while the reader already flicks: a move as large as
// the box's change is still the reader's, never written back (2026-12-11).
test("a flick while the log's box grows stays where the momentum has it", () => {
  const page = scrolledUp();
  page.emit("touchend", []);
  let own = page.log.scrollTop;
  for (let step = 0; step < 5; step++) {
    page.log.clientHeight += 60;
    page.log.scrollTop = own -= 40;
    page.resize();
    assert.equal(page.log.scrollTop, own, `momentum frame ${step}`);
    page.scroll(own);
  }
});

test("a render as a flick leaves the end does not pull the log back", () => {
  const page = open();
  page.emit("touchstart", [{}]);
  page.drag(10);
  page.emit("touchend", []);
  const own = page.end() - 40;
  page.log.scrollTop = own;
  page.resize();
  assert.equal(page.log.scrollTop, own);
});

// ^ The keyboard shrinks the log from its bottom (main.js `followViewport` pins the page to the
// visual viewport): the row at the bottom edge stays at it, and comes back when the keyboard closes.
test("a box that shrinks from the bottom keeps the row at its bottom edge, and gives it back", () => {
  const page = open();
  page.scroll(page.end() - 400);
  const place = page.log.scrollTop;
  const bottom = () => page.log.scrollTop + page.log.clientHeight;
  const edge = bottom();
  for (const height of [BOX - 100, BOX - 250, BOX - 380]) {
    page.log.clientHeight = height;
    page.resize();
    assert.equal(bottom(), edge, `with a box of ${height}`);
  }
  assert.equal(page.away(), true);
  for (const height of [BOX - 250, BOX]) {
    page.log.clientHeight = height;
    page.resize();
  }
  assert.equal(page.log.scrollTop, place);
});

test("a box that shrinks under a reader at the end keeps the end", () => {
  const page = open();
  page.log.clientHeight = BOX - 380;
  page.resize();
  atEnd(page, "with the keyboard up");
  page.log.clientHeight = BOX;
  page.resize();
  assert.equal(page.log.scrollTop, page.end());
});

test("rows that grow above a reader who scrolled up keep the row they read in place", () => {
  const page = scrolledUp();
  const place = page.log.scrollTop;
  for (const row of page.log.children.slice(1)) row.offsetTop += 50;
  page.log.children.push({ ...page.log.children.at(-1), dataset: { key: "grown" } });
  page.resize();
  assert.equal(page.log.scrollTop, place + 50);
});

test("content that gets shorter under a reader is no move of theirs: the row they read stays", () => {
  const page = scrolledUp();
  page.log.scrollTop = page.end() - 100;
  page.render().scrolled();
  const read = page.log.children.find((row) => row.offsetTop >= page.log.scrollTop);
  const on = read.offsetTop - page.log.scrollTop;
  // ^ Two rows above go: the browser pushes the log up to its new end.
  page.log.children.splice(0, 2);
  for (const row of page.log.children) row.offsetTop -= 2 * ROW;
  page.log.scrollTop = page.log.scrollTop;
  page.resize();
  assert.equal(read.offsetTop - page.log.scrollTop, on);
});

// A thread opens at its top while it is still short (its task's head and drawings come in after):
// the top is also the end then. The rows that come in keep the top, and the log is no longer at its
// end: the reader's first move down is theirs, never written back to the top (2026-12-17: a flick
// right after opening a thread or a task jumped up and down until a slow scroll).
test("a log put at its top while short is not at its end once rows come in: the first move down is the reader's", () => {
  const page = open(3);
  page.render().reveal(page.log.children[0], "start");
  for (let at = 0; at < 57; at++) page.addRow();
  assert.equal(page.log.scrollTop, 0);
  assert.equal(page.away(), true, "rows below the screen");
  page.emit("touchstart", [{}]);
  page.drag(-40);
  assert.equal(page.log.scrollTop, 40, "the drag");
  page.emit("touchend", []);
  let own = page.log.scrollTop;
  for (let step = 0; step < 5; step++) {
    page.log.scrollTop = own += 30;
    page.resize();
    assert.equal(page.log.scrollTop, own, `momentum frame ${step}`);
    page.scroll(own);
  }
});
