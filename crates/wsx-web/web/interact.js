// The page's one interaction layer (docs/web-client-interaction.md): every press, tap, drag, slide,
// pinch and wheel a component takes, and the closing of what floats (a menu), go through the one
// listener set `listen` adds to the document once. A component never adds a listener for a
// gesture: it declares the ones it takes on its element (`useGesture`, `attach`), and a floating
// thing declares how it closes (`useDismiss`). An element's own event (a button's click, a field's
// input or key) stays its own prop.
import { motion, useCallback, useEffect, useRef } from "./lib.js";

// The numbers every gesture shares. A tap moves at most `slopPx`; a double tap is two taps on the
// same row at most `doubleMs` and `doublePx` apart (a mouse: the system's own double click); a
// held touch is a press after `pressMs`.
export const LIMITS = { slopPx: 10, doubleMs: 300, doublePx: 30, pressMs: 500 };

// ^ No gesture of a row starts on these: each keeps its own meaning (a link, a task chip, an
// attachment, a control, a quote, or a block that scrolls sideways or is read as code).
export const OWN = "a, button, input, textarea, select, label, summary, [contenteditable], pre, code, .table-wrap, .diagram, .quote, .attachments, [data-view]";
export const startsOn = (target) => Boolean(target?.closest?.(OWN));

const far = (a, b, px) => Math.hypot(b.x - a.x, b.y - a.y) > px;
// A press that ends within the slop of where it started is a tap.
export const isTap = (down, up, limits = LIMITS) => !far(down, up, limits.slopPx);
// `now` ({ row, at, x, y, mouse, detail }) is the second tap of `last` on the same row. A mouse
// takes the system's double click (the click's `detail`), a finger the window of `limits`.
export function isDoubleTap(last, now, limits = LIMITS) {
  if (!last || last.row !== now.row) return false;
  if (now.mouse) return now.detail === 2;
  return now.at - last.at <= limits.doubleMs && !far(last, now, limits.doublePx);
}

// A slide that moved `px` of the `need` it takes goes the whole way when it went the whole way,
// or was a flick, or was past `need` and has not come back below half of it. A thumb arcs and a
// person who means a slide does not stop to measure.
const FLICK_SPEED = 0.35; // px/ms
const FLICK_SHARE = 0.75; // of `need`: a flick shorter than this is a tap's twitch
const TRAIL_MS = 100;
export const commits = (px, need, { speed = 0, past = false } = {}) =>
  px >= need || (speed >= FLICK_SPEED && px >= need * FLICK_SHARE) || (past && px >= need / 2);
// The finger's last TRAIL_MS as [time, progress] pairs, progress growing toward the action.
export const track = (trail, time, progress) => [...trail.filter(([at]) => time - at < TRAIL_MS), [time, progress]];
export function speedAt(trail, time) {
  if (trail.length < 2 || time - trail.at(-1)[0] >= TRAIL_MS) return 0;
  const [from, to] = [trail[0], trail.at(-1)];
  return to[0] > from[0] ? (to[1] - from[1]) / (to[0] - from[0]) : 0;
}

// --- Declarations. An element's spec (any of):
// `doubleTap(row, point)` with `over`: a double tap on a child of the element matching `over`.
// `press(point)`: a touch held `pressMs` without moving; the click that ends it does nothing.
// `drag: { move(dy), end(dy) }`: a vertical drag that does not start on `OWN`.
// `slide: true`: the row slides left to show its Remove (.row-slide), docs/web-client.md "Screens".
// `pointers: { down, move, up }`: each pointer event as it comes (the image viewer's pinch and pan).
// `wheel(event)`, `click(event, down)`: the wheel, and a click with the press that started it
// (`null` when it moved); every element up from the click that takes it gets it.
const specs = new WeakMap(); // element -> { current: spec }

// The spec for `element`, as a ref; `ref` (an object or a function) gets the element too.
export function useGesture(spec, ref) {
  const held = useRef(spec);
  held.current = spec;
  const forward = useRef(ref);
  forward.current = ref;
  return useCallback((element) => {
    if (element) take(element, held);
    const to = forward.current;
    if (typeof to === "function") to(element);
    else if (to) to.current = element;
  }, []);
}
// The same for an element no component renders.
export function attach(element, spec) {
  take(element, { current: spec });
}
// A wheel listener blocks the page's scroll until it returns, so the one that may cancel a wheel
// is on the element that takes it, not on the document.
const wheels = new WeakSet();
function take(element, held) {
  specs.set(element, held);
  if (!held.current.wheel || wheels.has(element)) return;
  wheels.add(element);
  element.addEventListener("wheel", (event) => specs.get(element)?.current.wheel?.(event), { passive: false });
}
// The ref of a row that slides left to show its Remove (a row in a list, where a hook cannot be).
export const slideRow = (element) => { if (element) attach(element, { slide: true }); };

// Each element from `target` up whose spec takes `kind`, as [element, spec], the closest first.
/** @returns {Generator<[Element, any], void, void>} */
function* chain(target, kind) {
  for (let node = target instanceof Element ? target : target?.parentElement; node; node = node.parentElement) {
    const spec = specs.get(node)?.current;
    if (spec?.[kind]) yield [node, spec];
  }
}
// The closest one: a gesture belongs to one element.
/** @returns {[Element | null, any]} */
const declared = (target, kind) => {
  for (const found of chain(target, kind)) return found;
  return [null, null];
};

// A floating thing (a menu) that a press outside `node`, Escape, or (with `scroll`) a scroll
// closes. Open ones stack: Escape closes the top one only.
const open = [];
export function useDismiss(shown, node, close, { scroll = false } = {}) {
  const held = useRef(close);
  held.current = close;
  useEffect(() => {
    if (!shown) return undefined;
    const entry = { node, scroll, close: (event) => held.current(event) };
    open.push(entry);
    return () => open.splice(open.indexOf(entry), 1);
  }, [shown]);
}
// A key the page takes while `active` (`fn(event)`, after a floating thing had its Escape).
const keys = new Set();
export function useKey(active, fn) {
  const held = useRef(fn);
  held.current = fn;
  useEffect(() => {
    if (!active) return undefined;
    const entry = (event) => held.current(event);
    keys.add(entry);
    return () => keys.delete(entry);
  }, [active]);
}

// --- The row slide. The browser's own scroll moves the row; at the end of a touch it goes the
// whole way when the slide counts (`commits`: a quarter of the way, or a flick), else back, so a
// short drag opens it and the snap's halfway does not decide.
// ^ The snap is off while the finger is down and until the row is there: it ends a scroll of ours
// that starts at the touch's end halfway (measured: at 37 of 52 px, or back at 0).
// ^ The finger's last move can start a fling that goes on after touchend and after our scrollTo
// (measured: a quick 20 px drag, or the reset after a flick, ended fully open). overflow hidden
// ends it; the row is released when it is at `left`, or after 600 ms, or when a finger lands.
// data-open fills Remove only while the row is slid open.
const slides = new WeakMap(); // row -> the touch on it
const ending = new WeakMap(); // row -> the settle that has not arrived yet
const room = (row) => row.scrollWidth - row.clientWidth;
const snap = (row, on) => { row.style.scrollSnapType = on ? "" : "none"; };
function slideDown(row) {
  ending.delete(row);
  row.style.overflowX = "";
  slides.set(row, { open: row.scrollLeft > room(row) / 2, trail: [] });
  snap(row, false);
}
function slideMoved(row, time) {
  row.toggleAttribute("data-open", row.scrollLeft > 0);
  const now = slides.get(row);
  if (now) now.trail = track(now.trail, time, (now.open ? -1 : 1) * row.scrollLeft);
}
function slideEnd(row, time) {
  const now = slides.get(row);
  slides.delete(row);
  if (!now) return;
  const travel = now.open ? room(row) - row.scrollLeft : row.scrollLeft;
  const went = commits(travel, room(row) / 4, { speed: speedAt(now.trail, time) });
  const left = now.open === went ? 0 : room(row);
  const settle = { left, done: () => {
    if (ending.get(row) !== settle) return;
    ending.delete(row);
    row.style.overflowX = "";
    snap(row, true);
  } };
  ending.set(row, settle);
  row.style.overflowX = "hidden";
  setTimeout(settle.done, 600);
  row.scrollTo({ left, behavior: motion() ? "smooth" : "auto" });
  requestAnimationFrame(() => arrived(row));
}
function arrived(row) {
  const settle = ending.get(row);
  if (settle && Math.abs(row.scrollLeft - settle.left) < 1) settle.done();
}

// --- The one listener set.
/** @type {{ id: number, x: number, y: number, target: EventTarget | null, mouse: boolean, moved: boolean } | null} */
let down = null; // the last press: { id, x, y, target, mouse, moved }
/** @typedef {{ id: number, x: number, y: number, timer?: ReturnType<typeof setTimeout>, done: boolean }} Press */
/** @type {Press | null} */
let press = null; // a touch being held: { id, x, y, timer, done }
/** @type {{ row: Element, at: number, x: number, y: number, mouse: boolean, detail: number } | null} */
let lastTap = null; // the first tap of a double tap
const drags = new Map(); // pointerId -> { spec, y }

const handlers = {
  pointerdown(event) {
    const point = { x: event.clientX, y: event.clientY };
    down = { ...point, id: event.pointerId, target: event.target, mouse: event.pointerType === "mouse", moved: false };
    for (const entry of [...open]) if (!entry.node.current?.contains(event.target)) entry.close(event);
    if (event.target.closest?.("[data-keep-focus]")) event.preventDefault();
    clearTimeout(press?.timer);
    press = null;
    const [held, heldSpec] = declared(event.target, "press");
    if (held && event.pointerType === "touch") {
      /** @type {Press} */
      const mine = { ...point, id: event.pointerId, done: false };
      press = mine;
      mine.timer = setTimeout(() => { mine.done = true; heldSpec.press(point); }, LIMITS.pressMs);
    }
    const [row] = declared(event.target, "slide");
    if (row && event.pointerType === "touch") slideDown(row);
    const [grip, gripSpec] = declared(event.target, "drag");
    if (grip && event.button === 0 && !startsOn(event.target)) {
      drags.set(event.pointerId, { spec: gripSpec, y: event.clientY });
      grip.setPointerCapture(event.pointerId);
    }
    declared(event.target, "pointers")[1]?.pointers.down?.(event);
  },
  pointermove(event) {
    if (down != null && down.id === event.pointerId && !isTap(down, { x: event.clientX, y: event.clientY })) down.moved = true;
    if (press != null && press.id === event.pointerId && !press.done && !isTap(press, { x: event.clientX, y: event.clientY })) clearTimeout(press.timer);
    const drag = drags.get(event.pointerId);
    if (drag) drag.spec.drag.move(event.clientY - drag.y);
    declared(event.target, "pointers")[1]?.pointers.move?.(event);
  },
  pointerup(event) {
    if (press != null && press.id === event.pointerId) clearTimeout(press.timer);
    const drag = drags.get(event.pointerId);
    drags.delete(event.pointerId);
    if (drag) drag.spec.drag.end(event.clientY - drag.y);
    declared(event.target, "pointers")[1]?.pointers.up?.(event);
  },
  pointercancel(event) {
    if (down != null && down.id === event.pointerId) down.moved = true;
    handlers.pointerup(event);
  },
  // ^ A held press gets no system menu; a double click selects no word on a row that takes it.
  contextmenu(event) {
    if (press && !down?.mouse) event.preventDefault();
  },
  mousedown(event) {
    if (event.detail !== 2 || startsOn(event.target)) return;
    const [element, spec] = declared(event.target, "doubleTap");
    if (element && event.target.closest(spec.over)?.parentElement === element) event.preventDefault();
  },
  click(event) {
    if (press?.done) {
      press = null;
      event.preventDefault();
      return;
    }
    const tapped = down && !down.moved ? down : null;
    // ^ A click reaches every element that takes it, as a click bubbles: the page's image links too.
    for (const [, spec] of chain(event.target, "click")) spec.click(event, tapped);
    // ^ A double tap is read from clicks: a scroll or a drag makes none, a link or a control acts
    // on its own click at once, and the menu it opens comes after the second click, not under it.
    const [element, spec] = declared(event.target, "doubleTap");
    const row = element && event.target.closest(spec.over);
    if (!tapped || !row || row.parentElement !== element || startsOn(event.target) || getSelection()?.isCollapsed === false) {
      lastTap = null;
      return;
    }
    const now = { row, at: event.timeStamp, x: event.clientX, y: event.clientY, mouse: tapped.mouse, detail: event.detail };
    if (isDoubleTap(lastTap, now)) {
      lastTap = null;
      spec.doubleTap(row, { x: now.x, y: now.y });
    } else {
      lastTap = now;
    }
  },
  keydown(event) {
    if (event.key === "Escape" && open.length) {
      open.at(-1).close(event);
      event.preventDefault();
      return;
    }
    for (const fn of keys) fn(event);
  },
  scroll(event) {
    for (const entry of [...open]) if (entry.scroll) entry.close(event);
    if (specs.get(event.target)?.current.slide) slideMoved(event.target, event.timeStamp);
  },
  scrollend(event) {
    if (event.target instanceof Element) arrived(event.target);
  },
  touchend(event) {
    const [row] = declared(event.target, "slide");
    if (row) slideEnd(row, event.timeStamp);
  },
  // ^ iOS ignores user-scalable=no and starts a pinch with WebKit's gesture events: refused here,
  // so the page never zooms. The viewer reads pointers, which these do not stop.
  gesturestart: (event) => event.preventDefault(),
};
handlers.touchcancel = handlers.touchend;
handlers.gesturechange = handlers.gesturestart;

// Adds the one listener set; main.js calls it once. Each is taken on the way down, before a
// component's own handler and also for scroll, which does not bubble.
export function listen() {
  for (const [kind, handler] of Object.entries(handlers)) {
    document.addEventListener(kind, handler, { capture: true });
  }
}
