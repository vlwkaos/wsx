// How often web/lib.js `useFollowEnd` writes `scrollTop` while a flick runs: stub hooks and a stub log (as
// crates/wsx-web/tests/follow.test.mjs). The reader's moves go to the stub's own place; every write through the
// `scrollTop` setter is the page's. `node docs/design/approve-feedback/flick.mjs`
import { register } from "node:module";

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
let resized;
Object.assign(globalThis, {
  requestAnimationFrame: () => 0,
  ResizeObserver: class { constructor(fn) { resized = () => fn([]); } observe() {} unobserve() {} disconnect() {} },
  MutationObserver: class { observe() {} disconnect() {} },
  localStorage: { getItem: () => null, setItem: () => {} },
  document: { visibilityState: "visible", body: { getBoundingClientRect: () => ({ top: 0 }) } },
});
const { mount } = await import(HOOKS);
const { useFollowEnd } = await import("../../../crates/wsx-web/web/lib.js");

// A log of 60 rows of 100 px in a box of 700 px.
function open() {
  const listeners = {};
  let top = 0;
  const writes = [];
  const log = {
    children: [], style: {}, clientHeight: 700, offsetWidth: 390, clientWidth: 390,
    parentElement: { style: { setProperty() {} } },
    get scrollHeight() { return this.children.reduce((sum, row) => sum + row.offsetHeight, 0); },
    get scrollTop() { return top; },
    set scrollTop(value) { const to = Math.min(Math.max(value, 0), this.scrollHeight - this.clientHeight); writes.push(to - top); top = to; },
    getBoundingClientRect: () => ({ top: 0 }),
    querySelector: () => null,
    addEventListener: (kind, fn) => { listeners[kind] = fn; },
    removeEventListener: () => {},
  };
  const addRow = () => {
    const at = log.children.length;
    log.children.push({ isConnected: true, dataset: { key: `r${at}`, at: String(at + 1), in: "" }, offsetHeight: 100,
      get offsetTop() { return log.children.slice(0, at).reduce((sum, row) => sum + row.offsetHeight, 0); } });
  };
  for (let at = 0; at < 60; at++) addRow();
  const render = mount(() => useFollowEnd("flick", true));
  render().log(log);
  resized();
  const emit = (type, touches) => listeners[type]?.({ type, touches, timeStamp: performance.now() });
  // ^ The compositor's move: not a write of the page.
  const move = (by) => { top = Math.min(Math.max(top + by, 0), log.scrollHeight - log.clientHeight); };
  return { log, addRow, emit, move, render, writes, resize: () => resized() };
}

// A flick of 30 frames, `by` px each, the finger gone after 3; `during(page, frame)` is what arrives between the
// move and its scroll event.
function flick(from, by, during) {
  const page = open();
  page.emit("touchstart", [{}]);
  for (let step = 0; step < 20; step++) { page.move(from / 20); page.render().scrolled(); }
  page.emit("touchend", []);
  page.emit("touchstart", [{}]);
  page.writes.length = 0;
  for (let frame = 0; frame < 30; frame++) {
    page.move(by);
    if (frame === 3) page.emit("touchend", []);
    during?.(page, frame);
    page.resize();
    page.render().scrolled();
  }
  return page.writes;
}

const cases = {
  "down, renders only": [-4000, 60],
  "down, a new row below each 5 frames": [-4000, 60, (page, frame) => frame % 5 || page.addRow()],
  "down, a row above grows 40 px (a picture or diagram draws)": [-4000, 60, (page, frame) => { if (frame % 5 === 1) page.log.children[2].offsetHeight += 40; }],
  "down, the box grows 60 px a frame (keyboard closing, a line above the log going)": [-4000, 40, (page, frame) => { if (frame > 3 && frame < 8) page.log.clientHeight += 60; }],
  "up from the end, the typing line grows": [0, -12, (page, frame) => { page.log.children.at(-1).offsetHeight += 2; }],
};
for (const [name, [from, by, during]] of Object.entries(cases)) {
  const writes = flick(from, by, during);
  console.log(`${String(writes.length).padStart(2)} writes${writes.length ? ` (${writes.slice(0, 6).map(Math.round).join(", ")} px)` : ""}  ${name}`);
}
