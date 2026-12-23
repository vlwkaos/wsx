// The page's view library: Preact with htm templates, vendored as ES modules
// (scripts/vendor-preact.sh). No build step, and no inline script or style.
import { h, render } from "./preact.js";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "./preact-hooks.js";
import htm from "./htm.js";
import { ApiError, RETRY_MS } from "./api.js";

export const html = htm.bind(h);
export { render, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState };

const ICONS = {
  lock: "M5.5 9h9v7h-9zM7.5 9V6.5a2.5 2.5 0 0 1 5 0V9",
  box: "M4.5 4.5h11v11h-11z",
  boxed: "M4.5 4.5h11v11h-11zM7 10.2l2.1 2.1L13.2 8",
  unchecked: "M10 3 18 17H2ZM10 8.5v3.5M10 14.5h.01",
  back: "M12.5 4.5 7 10l5.5 5.5",
  chevron: "M7.5 4.5 13 10l-5.5 5.5",
  attach: "M14.5 9.5 9 15a3 3 0 0 1-4.2-4.2l6-6a2 2 0 0 1 2.8 2.8l-5.7 5.7a1 1 0 0 1-1.4-1.4L11 7.4",
  down: "M10 4v12M5 11l5 5 5-5",
  up: "M10 16V4M5 9l5-5 5 5",
  search: "M8.5 3.5a5 5 0 1 0 0 10 5 5 0 0 0 0-10ZM12.2 12.2l4.3 4.3",
  share: "M10 12.5V3.5M6.5 7 10 3.5 13.5 7M6.5 9.5h-1a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-5a1 1 0 0 0-1-1h-1",
  send: "M10 16V4M5 9l5-5 5 5",
  plus: "M10 4.5v11M4.5 10h11",
  pass: "M4.5 10.5 8 14l7.5-8",
  fail: "M5.5 5.5l9 9M14.5 5.5l-9 9",
  play: "M7 4.5v11l8.5-5.5z",
  dot: "M10 6a4 4 0 1 0 0 8 4 4 0 0 0 0-8ZM10 8a2 2 0 1 0 0 4 2 2 0 0 0 0-4Z",
  working: "M10 4.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM10 8.5a1.5 1.5 0 1 0 0 3 1.5 1.5 0 0 0 0-3Z",
  stop: "M6 6h8v8H6zM8 8h4v4H8z",
  pause: "M7.5 4.5v11M12.5 4.5v11",
  bolt: "M11 3.5 5.5 11h4l-1 5.5L14.5 9h-4z",
  open: "M11 4.5h4.5V9M15.5 4.5 9 11M8 5.5H5.5a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V12",
  copy: "M7.5 7.5h8v8h-8zM12.5 4.5h-8v8",
  retry: "M15.5 10a5.5 5.5 0 1 1-1.6-3.9M15.5 4v3.5H12",
  reply: "M8.5 5.5 4 10l4.5 4.5M4.5 10H12a4 4 0 0 1 4 4v1",
  file: "M5 3.5h7l3 3v10H5zM12 3.5v3h3M7.5 10h5M7.5 13h5",
  routines: "M10 4.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM10 7v3.2l2 1.3",
  panel: "M3.5 4.5h13v9h-13zM7 16.5h6M10 13.5v3",
  land: "M10 4v9M6 9.5l4 4 4-4M4.5 16h11",
  terminal: "M3.5 4.5h13v11h-13zM6.5 8l2.5 2-2.5 2M10.5 12.5h3",
  home: "M3.5 9 10 3.5 16.5 9v7a1 1 0 0 1-1 1h-3.5v-4.5h-4V17H4.5a1 1 0 0 1-1-1z",
  inbox: "M3.5 11.5 5.5 4.5h9l2 7v4a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1zM3.5 11.5h4l.5 1.5h4l.5-1.5h4",
  projects: "M3.5 6a1 1 0 0 1 1-1h3.5l1.5 2h5.5a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-10.5a1 1 0 0 1-1-1z",
  settings: "M3.5 6h5.5M13 6h3.5M11 4a2 2 0 1 0 0 4 2 2 0 0 0 0-4ZM3.5 14h2.5M10 14h6.5M8 12a2 2 0 1 0 0 4 2 2 0 0 0 0-4Z",
  streams: "M4 5.5h12M4 10h8M4 14.5h5",
  pin: "M10 3.5l1.8 3.7 4 .6-2.9 2.8.7 4L10 12.6 6.4 14.6l.7-4L4.2 7.8l4-.6z",
};
// A line icon. The control around it carries the accessible name.
export const Icon = ({ name }) => html`
  <svg class="icon" viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor"
    stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d=${ICONS[name]} />
  </svg>`;

export function bytes(count) {
  if (count < 1024) return `${count} B`;
  if (count < 1024 * 1024) return `${(count / 1024).toFixed(1)} KB`;
  return `${(count / 1024 / 1024).toFixed(1)} MB`;
}

// Elapsed time in tabular form: 42s, 3m 05s, 1h 02m.
export function elapsed(ms) {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${String(seconds % 60).padStart(2, "0")}s`;
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, "0")}m`;
}

// How long ago, in one short word: now, 5m ago, 3h ago, 2d ago.
// "950", "42k", "1.2M": a token count in a header's few characters.
export const tokensShort = (count) => count < 1000 ? String(count) : count < 1_000_000 ? `${Math.round(count / 1000)}k` : `${(count / 1_000_000).toFixed(1)}M`;

export function ago(ms) {
  const minutes = Math.floor(Math.max(0, ms) / 60000);
  if (minutes < 1) return "now";
  if (minutes < 60) return `${minutes}m ago`;
  if (minutes < 48 * 60) return `${Math.floor(minutes / 60)}h ago`;
  return `${Math.floor(minutes / 1440)}d ago`;
}

// A message's time: the clock today, the date and the clock before.
export function clock(ms) {
  const date = new Date(ms);
  const time = date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return new Date().toDateString() === date.toDateString() ? time
    : `${date.toLocaleDateString([], { month: "short", day: "numeric" })} ${time}`;
}

// The last whole sentence of a line, or the line when none ends in it. A dot with no space
// after it (context.md, v1.2, e.g.) does not end a sentence, so a sentence starts only at the
// text's start or after an end and its space.
export function lastSentence(text) {
  const whole = (text ?? "").trim().match(/(?:^|(?<=[.!?]\s+))\S.*?[.!?]+(?=\s|$)/gs);
  return (whole?.at(-1) ?? text ?? "").trim();
}

// `3 files`, `1 file`: the count with its noun; `many` when the plural is not `one` + s.
export const plural = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

// A commit hash shortened for reading.
export const short = (commit) => (commit ?? "").slice(0, 8);

// A line of text kept per device; a private window reads as none and a failed write is dropped.
export function kept(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}
export function keep(key, value) {
  try { localStorage.setItem(key, value); } catch { /* kept in memory only */ }
}
// A map kept per device. A private window, cleared site data or a broken value reads as
// empty, and a write that fails keeps the page working without it.
export function readMap(key) {
  try { return JSON.parse(localStorage.getItem(key) ?? "null") ?? {}; } catch { return {}; }
}
export function writeMap(key, map) {
  try { localStorage.setItem(key, JSON.stringify(map)); } catch { /* kept in memory only */ }
}
// Sets `id` in the map at `key`, or deletes it when `value` is empty.
export function keepIn(key, id, value) {
  const all = readMap(key);
  if (value) all[id] = value;
  else delete all[id];
  writeMap(key, all);
}

// One read at a time for a screen that reloads on change. The returned `load` starts a read;
// called during one, it asks for one more after it and returns the running read's promise.
// `step(current)` is one read that applies its answer, and checks `current()` after each
// await: a change of `deps` (the screen shows another id) or the unmount ends the reads of
// the old ones, and their answers are dropped. `fail(error)` is called for a failed read that
// is still current. A screen's first read that fails for want of an answer (a timeout, no
// connection, a server that restarts: status 0 or 5xx) is
// read again after RETRY_MS until one answers: the screen reads again on a change only, and
// until then it would show nothing. The generation guard is chat.js's pattern, shared.
export function useCoalescedLoad(step, fail, deps) {
  /** @type {{ current: { generation: number, loading: boolean, again: boolean, pending: Promise<void> | null, answered: boolean, tries: number, retry: ReturnType<typeof setTimeout> | undefined } }} */
  const run = useRef({ generation: 0, loading: false, again: false, pending: null, answered: false, tries: 0, retry: undefined });
  const latest = useRef({ step, fail });
  latest.current = { step, fail };
  useEffect(() => () => {
    clearTimeout(run.current.retry);
    run.current.generation += 1;
    run.current.loading = false;
    run.current.again = false;
    run.current.answered = false;
    run.current.tries = 0;
  }, deps);
  return useCallback(function load() {
    const state = run.current;
    if (state.loading) {
      state.again = true;
      return state.pending;
    }
    state.loading = true;
    const mine = state.generation;
    const current = () => mine === state.generation;
    state.pending = (async () => {
      try {
        do {
          state.again = false;
          // ^ A read that failed (one that gave up on a dead connection) still runs again
          // when a change came during it (docs/web-client.md "Event stream").
          try {
            await latest.current.step(current);
            if (current()) state.answered = true;
          } catch (error) {
            if (current()) {
              latest.current.fail(error);
              if (!state.answered && error instanceof ApiError && (error.status === 0 || error.status >= 500)) clearTimeout(state.retry), state.retry = setTimeout(load, RETRY_MS[Math.min(state.tries++, RETRY_MS.length - 1)]);
            }
          }
          if (!current()) return;
        } while (state.again);
      } finally {
        if (current()) state.loading = false;
      }
    })();
    return state.pending;
  }, []);
}

// The present time, renewed every `every` ms (a second) while `active` is true.
export function useNow(active, every = 1000) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!active) return undefined;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(timer);
  }, [active, every]);
  return now;
}

// Where this device read each chat to and where it left it (docs/web-client-chat.md "Opening
// a chat"), by the hook's `name`: `read` is the time of the newest incoming message that was
// on screen, `place` the first row in view and its distance from the log's top, or null at the end.
const READ_KEY = "wsx-read";
const READ_KEPT = 200;
function keepRead(name, entry) {
  const all = readMap(READ_KEY);
  // ^ The newest entries last; the oldest go first once there are too many.
  delete all[name];
  all[name] = entry;
  writeMap(READ_KEY, Object.fromEntries(Object.entries(all).slice(-READ_KEPT)));
  dispatchEvent(new Event(READ_EVENT));
}
// ^ The time of the newest message of a chat this device read, or null before it first opened
// there; READ_EVENT fires when it changes (home.js marks a project's new message with it).
const readUpTo = (name) => readMap(READ_KEY)[name]?.read ?? null;
export const READ_EVENT = "wsx-read";
// ^ A server `news` ({unix_ms, text}) this device has not read in chat `name`, else null: the one
// rule of a project's home row and a chat's contact. A chat never opened here has nothing new.
export function unreadNews(name, news) {
  const read = readUpTo(name);
  return news && read != null && news.unix_ms > read ? news : null;
}

// A jump to the end is held until nothing but the page moved the log for this long, with no
// finger on it. A wheel's events closer together than this are one gesture.
const HOLD_QUIET_MS = 300;

// A conversation log that keeps its reader at the end only while the reader is at the end,
// and otherwise keeps the row the reader reads where it is on the screen
// (docs/web-client-chat.md "Following the end"). `log` is the scroller's ref callback; `toEnd`
// goes to the end and follows it (the jump button, the reader's own send); `away` shows the
// jump button. Nothing else moves a reader who scrolled up.
// ^ Rows change size after they render (a diagram draws, an image loads, an entry animates),
// rows come and go above the reader, and the box itself moves or changes size (the
// "Since you left" line, the reservoir, the keyboard): none of these fires a scroll event, and
// iOS Safari has no CSS scroll anchoring. So the log watches its box and each row, and settles
// after every change, before the browser paints.
// `name` keeps the reading per chat. Once `ready` (the first read is in), the log opens at its
// `.log-new` row when the component shows one, else where the reader left it, else at the end.
// Rows are the log's children: `data-key` names a row, `data-in` and `data-at` mark an incoming
// message and its time. `since` is the read time at opening, for the component's `.log-new`
// row; `unread` counts the incoming messages below the screen.
export function useFollowEnd(name, ready) {
  const node = useRef(null);
  const atEnd = useRef(true);
  /** @type {{ current: { disconnect(): void }[] }} */
  const watchers = useRef([]);
  // The first row that starts in view, its distance from the top of the screen and the log's bottom edge.
  const anchor = useRef(null);
  const height = useRef(0);
  // The scroll position and the content height after the last settle or scroll.
  const top = useRef(0);
  const full = useRef(0);
  const [away, setAway] = useState(false);
  // ^ The place the log shows: its read mark and where the reader left it. A new `name` is a first
  // opening of that place: the old one is kept first.
  /** @type {{ current: { name: string | null, opened: { read?: number | null, place?: { key: string, offset: number } } | null } }} */
  const entered = useRef({ name: null, opened: null });
  const placed = useRef(false);
  // ^ The row the reader left, held where they left it until they scroll: the rows above it
  // may still grow (a diagram draws) after the log opens, while the log is too short to
  // scroll there yet.
  const restore = useRef(null);
  // ^ After a jump the end is held, whatever still scrolls the log: the drag or the momentum from
  // before the tap is not the reader leaving. The time the log was last moved while held (the tap
  // first), null when not held; and the fingers on the screen at the log's last touch.
  const held = useRef(null);
  const fingers = useRef(0);
  const wheeled = useRef(0);
  // ^ The observers keep the first render's functions: they read the props through refs.
  const loaded = useRef(ready);
  loaded.current = ready;
  /** @type {{ current: number | null }} */
  const read = useRef(null);
  const [unread, setUnread] = useState(0);
  // ^ Layout positions, not getBoundingClientRect: a row's entry animation moves it with a
  // transform, which must not count as a move. `.log` is positioned, so offsetTop is in the log.
  // ^ The log's top is taken from the page's top: while a field takes typing the page follows the
  // visual viewport down the layout viewport (main.js), which does not move it on the screen.
  const onScreen = (row) => node.current.getBoundingClientRect().top - document.body.getBoundingClientRect().top
    + row.offsetTop - node.current.scrollTop;
  // ^ The log's bottom edge on the same footing: the page's bottom moves with the keyboard.
  const bottomEdge = () => node.current.getBoundingClientRect().bottom - document.body.getBoundingClientRect().top;
  const incoming = () => [...node.current.children].filter((row) => row.dataset.in != null && row.dataset.at);
  // ^ A message counts as read once its end was on a visible screen.
  const seen = () => {
    const element = node.current;
    const bottom = element.scrollTop + element.clientHeight + 1;
    const rows = incoming();
    if (document.visibilityState === "visible") {
      const before = read.current;
      for (const row of rows) if (row.offsetTop + row.offsetHeight <= bottom) read.current = Math.max(read.current ?? 0, Number(row.dataset.at));
      // ^ Kept at once, so a list beside the chat (the rail's home) sees it read.
      if (read.current !== before) keepRead(entered.current.name, { ...readMap(READ_KEY)[entered.current.name ?? ""], read: read.current });
    }
    setUnread(rows.filter((row) => Number(row.dataset.at) > (read.current ?? 0)).length);
  };
  // ^ The one reading of "at the end" (within 80 px), after the reader's scroll or a placement.
  const readEnd = () => {
    const element = node.current;
    atEnd.current = element.scrollHeight - element.scrollTop - element.clientHeight < 80;
    setAway(!atEnd.current);
  };
  const mark = () => {
    const element = node.current;
    // ^ Not the row cut by the top edge: when that row grows inside (its diagram draws), what
    // the reader sees of it is below the growth, and Chrome's CSS anchor there moves it too.
    // ^ A named row: a control above the rows (Show earlier) stays put while rows go in under it.
    const rows = [...element.children].filter((child) => child.dataset.key);
    const row = rows.find((child) => child.offsetTop >= element.scrollTop) ?? rows.at(-1);
    anchor.current = row ? { row, top: onScreen(row), bottom: bottomEdge() } : null;
    top.current = element.scrollTop;
    full.current = element.scrollHeight;
    if (placed.current) seen();
  };
  // ^ Read from the log as it is: a chat that closes still has its rows when its hooks clean up.
  const keep = () => {
    const element = node.current;
    if (!placed.current || !element) return;
    const named = !atEnd.current && [...element.children].find((child) => child.dataset.key && child.offsetTop >= element.scrollTop);
    keepRead(entered.current.name, { read: read.current, place: named ? { key: named.dataset.key, offset: named.offsetTop - element.scrollTop } : null });
  };
  if (entered.current.name !== name) {
    keep();
    entered.current = { name, opened: readMap(READ_KEY)[name] ?? null };
    read.current = entered.current.opened?.read ?? null;
    placed.current = false;
    restore.current = null;
    atEnd.current = true;
    held.current = null;
  }
  // The first placement, once the first read is in.
  const open = () => {
    const element = node.current;
    placed.current = true;
    // ^ A chat opened for the first time on this device has nothing unread.
    if (read.current == null) read.current = Math.max(0, ...incoming().map((row) => Number(row.dataset.at)));
    const fresh = element.querySelector(":scope > .log-new");
    const place = entered.current.opened?.place;
    const left = place && [...element.children].find((row) => row.dataset.key === place.key);
    if (fresh) element.scrollTop = fresh.offsetTop - parseFloat(getComputedStyle(element).paddingTop);
    else if (left) {
      restore.current = { row: left, offset: place.offset };
      element.scrollTop = left.offsetTop - place.offset;
    }
    else element.scrollTop = element.scrollHeight;
    readEnd();
    mark();
  };
  // ^ The one test of who moved the log: its own moves are all marked and the stylesheet turns the
  // browser's CSS anchor off (app.css .log), so a move since the mark is the reader's, also before
  // its scroll event and with no finger down. iOS moves a flick or a bounce on its own thread: read
  // as a change of the log, a poll's render wrote it back, over and over (2026-12-10). The browser
  // moves it only to clamp it at a new end: a box that grew or content that got shorter, up to
  // that end. Any other move is the reader's, also while the box changes: allowing a move up to
  // the box's change took a flick in a thread that was still opening for the browser's and wrote
  // it back each frame (2026-12-11).
  const readerMoved = (element) => {
    const moved = element.scrollTop - top.current;
    if (Math.abs(moved) <= 1) return false;
    const clamped = element.scrollTop >= element.scrollHeight - element.clientHeight - 1;
    const endCameUp = element.clientHeight > height.current || element.scrollHeight < full.current;
    if (moved < 0 && clamped && endCameUp) return false;
    // ^ Only scrolling up leaves the end. A move down there is the pin's own late event, also while
    // a row below grows in the same frame: read as the reader's, it left a late diagram 353 px
    // above the end (2026-11-25).
    return !(atEnd.current && moved > 0);
  };
  // Every change and every scroll event: the reader's move first, then the hold.
  const settle = () => {
    const element = node.current;
    // A change may still arrive after the view closed.
    if (!element) return;
    if (!placed.current && loaded.current) return open();
    if (placed.current && held.current == null && readerMoved(element)) {
      height.current = element.clientHeight;
      restore.current = null;
      readEnd();
      return mark();
    }
    // ^ The end is kept only when the content or the box changed since the last mark: a reader who
    // scrolls down into the last 80 px flips `atEnd`, the render settles, and that must not pull the
    // log on to the end (a jump of up to 80 px in a frame while the finger is down).
    const changed = element.scrollHeight !== full.current || element.clientHeight !== height.current;
    height.current = element.clientHeight;
    if (restore.current?.row.isConnected) {
      element.scrollTop = restore.current.row.offsetTop - restore.current.offset;
      // ^ Read again: a place kept while rows come in is no longer the end that a short log was,
      // and a stale end took the reader's first move down for the pin's own (2026-12-17).
      readEnd();
      return mark();
    }
    if (atEnd.current) {
      // ^ Held, also the steps of a pixel that a fling's tail takes, which add up unseen.
      if (changed || held.current != null) element.scrollTop = element.scrollHeight;
    } else if (anchor.current?.row.isConnected) {
      // ^ The box's bottom edge carries the rows with it: the keyboard or the reservoir that shrinks
      // the box lifts the row at the bottom edge with it, and its closing sets it down again.
      const moved = onScreen(anchor.current.row) - anchor.current.top - (bottomEdge() - anchor.current.bottom);
      // ^ Smaller moves add up against the same mark until they come to a pixel; the rows
      // below may still have changed, so the unread count is taken again.
      if (Math.abs(moved) < 1) return seen();
      element.scrollTop += moved;
    }
    mark();
  };
  const log = useCallback((element) => {
    for (const watcher of watchers.current) watcher.disconnect();
    watchers.current = [];
    node.current = element;
    if (!element) return;
    height.current = element.clientHeight;
    fingers.current = 0;
    const input = (event) => {
      fingers.current = event.touches?.length ?? fingers.current;
      if (event.type === "touchend" || event.type === "touchcancel") return;
      // ^ A new gesture ends a held jump. What runs on does not: a finger's moves, and the events
      // of a wheel or a trackpad's momentum that follow each other.
      const wheel = event.type === "wheel";
      const runsOn = event.type === "touchmove" || (wheel && event.timeStamp - wheeled.current <= HOLD_QUIET_MS);
      if (!runsOn) held.current = null;
      if (wheel) wheeled.current = event.timeStamp;
    };
    const kinds = ["wheel", "touchstart", "touchmove", "touchend", "touchcancel", "pointerdown", "keydown"];
    for (const kind of kinds) element.addEventListener(kind, input, { passive: true });
    // ^ A classic scrollbar takes its width from the log once the log scrolls: wide blocks leave it
    // out (app.css .markdown). An overlay scrollbar takes none. Its coming and going resizes the
    // log's content box, so the log's own entry sets the variable on `.log-wrap`.
    const sizes = new ResizeObserver((entries) => {
      if (entries.some((entry) => entry.target === element)) element.parentElement.style.setProperty("--log-scrollbar", `${element.offsetWidth - element.clientWidth}px`);
      settle();
    });
    sizes.observe(element);
    for (const row of element.children) sizes.observe(row);
    const rows = new MutationObserver((changes) => {
      for (const change of changes) {
        for (const row of change.addedNodes) if (row instanceof Element) sizes.observe(row);
        for (const row of change.removedNodes) if (row instanceof Element) sizes.unobserve(row);
      }
      settle();
    });
    rows.observe(element, { childList: true });
    const inputs = { disconnect: () => { for (const kind of kinds) element.removeEventListener(kind, input); } };
    watchers.current = [sizes, rows, inputs];
  }, []);
  // ^ Goes there itself: settle keeps the end only for content or a box that changed.
  const toEnd = () => {
    restore.current = null;
    atEnd.current = true;
    held.current = performance.now();
    setAway(false);
    const element = node.current;
    if (!element) return settle();
    element.scrollTop = element.scrollHeight;
    // ^ A running momentum draws its own place over the end for as long as it lasts. Hidden
    // overflow ends it once a frame is drawn that way: a frame's callbacks run before its drawing,
    // so it comes off in the second one. Only where the scrollbar takes no width (overlay), so
    // nothing shifts.
    if (element.offsetWidth === element.clientWidth) {
      element.style.overflowY = "hidden";
      requestAnimationFrame(() => requestAnimationFrame(() => {
        element.style.overflowY = "";
        settle();
      }));
    }
    settle();
  };
  // ^ A move the page makes for the reader (a find's current match): the log leaves the end
  // and keeps the new place, so a later settle does not take it back. `block: "start"` also holds it.
  const reveal = (row, block = "center") => {
    const element = node.current;
    if (!element || !row) return;
    restore.current = null;
    held.current = null;
    row.scrollIntoView({ block });
    // ^ A row put at the top stays there until the reader scrolls: the rows around it still settle (a
    // task's head above the asking bubble loads after the log opens), as for a place the reader left.
    if (block === "start") restore.current = { row, offset: row.offsetTop - element.scrollTop };
    readEnd();
    mark();
  };
  useLayoutEffect(() => settle());
  // ^ A tap on a quote (reply.js) shows its message through `reveal`, not by a scroll of its own.
  useEffect(() => {
    const show = (event) => { if (node.current?.contains(event.detail)) reveal(event.detail); };
    addEventListener("quote-show", show);
    return () => removeEventListener("quote-show", show);
  }, []);
  // ^ Kept when the chat closes or the page goes to the background (a phone may drop it then);
  // a page that shows again counts what is on screen as read.
  useEffect(() => {
    const shown = () => {
      if (document.visibilityState === "hidden") keep();
      else if (node.current && placed.current) seen();
    };
    document.addEventListener("visibilitychange", shown);
    addEventListener("pagehide", keep);
    return () => {
      document.removeEventListener("visibilitychange", shown);
      removeEventListener("pagehide", keep);
      keep();
    };
  }, []);
  // ^ `scrolled` is the log's scroll handler: the same settle. An event that moved nothing since the
  // last mark is the log's own move, delivered late; a row that changed size before it came is
  // corrected, not taken as the place. An event that moved it is the reader's (`readerMoved`).
  // A held jump ends at the first move after a quiet time; the events of its own moves, which a
  // reply that grows sends on and on, do not count.
  const scrolled = () => {
    if (held.current != null && node.current?.scrollTop !== top.current) {
      const now = performance.now();
      held.current = !fingers.current && now - held.current > HOLD_QUIET_MS ? null : now;
    }
    settle();
  };
  return { log, node, away, unread, since: entered.current.opened?.read ?? null, scrolled, toEnd, reveal };
}

// Motion that script drives (a list that reorders, a view that leaves) reads the same tokens
// as the stylesheet and is off where the user asked for less motion (docs/web-client.md "Motion").
export function motion() {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return null;
  const style = getComputedStyle(document.documentElement);
  const token = style.getPropertyValue("--motion-duration").trim();
  const duration = parseFloat(token) * (token.endsWith("ms") ? 1 : 1000);
  return duration > 0 ? { duration, easing: style.getPropertyValue("--motion-easing").trim() || "ease" } : null;
}

// One placeholder for a screen that waits for its data: three rows of a dot and two lines, the
// shape of a list row. Its words are for a screen reader.
export const Loading = () => html`
  <div class="loading" role="status">
    <span class="visually-hidden">Loading…</span>
    ${[0, 1, 2].map((row) => html`<div class="skeleton-row" key=${row} aria-hidden="true">
      <span class="skeleton skeleton-dot"></span>
      <span class="skeleton-lines"><span class="skeleton"></span><span class="skeleton"></span></span>
    </div>`)}
  </div>`;

// Holds `value` for one motion duration after it turns empty, so the view can fade out.
// Returns [value to show, true while it leaves].
export function useExit(value) {
  const last = useRef(value);
  const [, renew] = useState(0);
  if (value) last.current = value;
  useEffect(() => {
    const how = motion();
    if (value || !last.current) return undefined;
    if (!how) { last.current = null; return undefined; }
    const timer = setTimeout(() => { last.current = null; renew((count) => count + 1); }, how.duration);
    return () => clearTimeout(timer);
  }, [value]);
  return value ? [value, false] : [last.current, Boolean(last.current)];
}

// FLIP for a keyed list: rows glide to their new place, new rows fade in, and a row that
// went fades out where it was. Each child of `list` carries its key in `data-key`. The first
// render is left to the stylesheet's fade, so a screen arriving animates once.
export function useFlip(list) {
  const before = useRef(null);
  useLayoutEffect(() => {
    const parent = list.current;
    if (!parent) return;
    const how = motion();
    const rows = [...parent.children].filter((row) => !row.hasAttribute("data-ghost"));
    const now = new Map(rows.map((row) => [row.dataset.key, { top: row.offsetTop, row, copy: null }]));
    const past = before.current;
    if (how && past) {
      const timing = { duration: how.duration, easing: how.easing };
      for (const [key, entry] of now) {
        const old = past.get(key);
        if (!old) entry.row.animate([{ opacity: 0 }, { opacity: 1 }], timing);
        else if (old.top !== entry.top) entry.row.animate([{ transform: `translateY(${old.top - entry.top}px)` }, { transform: "none" }], timing);
      }
      for (const [key, old] of past) {
        if (now.has(key)) continue;
        const ghost = old.copy;
        ghost.setAttribute("data-ghost", "");
        ghost.setAttribute("aria-hidden", "true");
        parent.append(ghost);
        const at = `translateY(${old.top}px)`;
        ghost.animate([{ transform: at, opacity: 1 }, { transform: at, opacity: 0 }], timing).finished.then(() => ghost.remove(), () => ghost.remove());
      }
    }
    for (const entry of now.values()) entry.copy = how ? entry.row.cloneNode(true) : null;
    before.current = now;
  });
}
