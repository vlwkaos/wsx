// Threads of a chat (docs/design/chat-places.md): each row's stored `thread` is the key of the
// row it replies under; this only sorts the rows for drawing, as
// wsx-core `thread::in_main`, `rows_of` and `bars` do for the TUI. A thread's route is
// `#/c/<chat>/thread/<key>`: a root's key, or the key of a row in it.
import { ago, html, useEffect, useFollowEnd, useRef, useState } from "./lib.js";
import { SheetBar } from "./ui.js";
import { replaceHash, rootRoute, trace } from "./store.js";
import { conversation, Dot, LimitLine, runs } from "./bubbles.js";
import { markFound, useReply } from "./reply.js";
import { TaskState } from "./task.js";
import { TaskChip } from "./task-words.js";

// The main chat's rows and each thread's bar (reply count and newest reply), by root key. A row in
// a thread stays out of the main chat, also the one that asks: its root's bar says so. A row whose
// root is not among `rows` stays.
export function threadsOf(rows) {
  const keys = new Set(rows.map((row) => row.key));
  const bars = new Map();
  for (const row of rows) {
    if (!row.thread) continue;
    const bar = bars.get(row.thread) ?? { replies: 0, newest: row };
    bar.replies += 1;
    if (row.at >= bar.newest.at) bar.newest = row;
    bars.set(row.thread, bar);
  }
  // ^ A root's bar is in its fields, so a drawn root is drawn again when its thread grows (tasks.js `useRowNodes`).
  for (const [key, bar] of bars) {
    const root = rows.find((row) => row.key === key);
    if (root) root.bar = `${bar.replies} ${bar.newest.key} ${root.thread_state} ${root.unread}`;
  }
  return { main: rows.filter((row) => !row.listed_only && (!row.thread || !keys.has(row.thread))), bars };
}

// The rows the page draws for a chat read: `everything` (the log's rows, marks and what the owner
// just sent) and `rows`, the main chat's part of it, with each thread's `bars`. A message a held
// lead has not taken (a failed start, a limit; wsx-core `waiting_ids`) is a row like the others, in
// its time order, with its waiting mark. The sent message shows until the log has it.
export function pageRows(chat, ready, sent, reading = []) {
  const all = chat?.rows ?? [];
  const everything = ready ? conversation(all, chat?.asked ?? [], chat?.asks ?? [], chat?.marks ?? [], { states: chat?.states, reading, threads: chat?.threads }) : [];
  const pending = sent && !all.some((row) => row.kind === "message" && row.id === sent.id);
  if (pending && sent.thread) {
    const root = everything.find((row) => row.key === sent.thread)?.thread ?? sent.thread;
    everything.push({ kind: "message", key: "sending", author: "owner", name: "You", at: Date.now(), thread: root, pending: true, text: sent.text, quoted: sent.quoted });
  }
  const { main: rows, bars } = threadsOf(everything);
  if (pending && !sent.thread) {
    const last = rows.at(-1);
    const grouped = last?.kind === "message" && last.author === "owner";
    if (grouped) last.last = false;
    rows.push({ kind: "message", key: "sending", author: "owner", name: "You", at: Date.now(), first: !grouped, last: true, pending: true, text: sent.text, quoted: sent.quoted });
  }
  return { everything, rows, bars };
}

// The rows of the thread `key` names: its root, then its replies in time order.
export function rowsOf(rows, key) {
  const root = rows.find((row) => row.key === key)?.thread ?? key;
  return rows.filter((row) => row.key === root || row.thread === root)
    .sort((left, right) => Number(left.key !== root) - Number(right.key !== root) || left.at - right.at);
}

// A thread's tasks (`row.tasks`, wsx-core `thread::topics`: the owner's turn first) as chips on one line under its row in the
// Threads list, at most three; `+N` is the rest and opens the thread's task list (`onMore`). None without tasks.
export const MAX_CHIPS = 3;
export const ThreadChips = ({ project, tasks = [], onMore }) => tasks.length === 0 ? null : html`
  <div class="thread-chips">
    ${tasks.slice(0, MAX_CHIPS).map((task) => html`<${TaskChip} key=${task.id} project=${project} id=${task.id} />`)}
    ${tasks.length > MAX_CHIPS && html`<button class="link-action thread-more" type="button" aria-label=${`Show all ${tasks.length} tasks of this thread`} onClick=${onMore}>+${tasks.length - MAX_CHIPS}</button>`}
  </div>`;

// What a thread's state says in its bar (wsx-core `ThreadState`, set on the root row).
export const STATE_WORDS = { your_turn: "Your turn", lead_working: "Lead working", held: "Waits for the lead", done: "Done" };

// Under a thread's root, its bar: the thread's state, the reply count, the newest reply's writer
// and words and its age. A tap opens the thread.
export function ThreadLink({ row, bar, onOpen }) {
  if (bar) {
    const newest = bar.newest;
    // ^ A pointer has only its quote line (wsx-core `thread::bar_words`).
    const words = (newest.text || newest.quoted || "").split("\n")[0];
    return html`
      <button class="thread-bar" type="button" data-state=${row.thread_state} data-unread=${row.unread ? "" : null} onClick=${() => onOpen(row.key)}
        aria-label=${`Open the thread: ${STATE_WORDS[row.thread_state] ?? ""}, ${bar.replies} ${bar.replies === 1 ? "reply" : "replies"}${row.unread ? ", unread" : ""}`}>
        <span class="thread-count">${STATE_WORDS[row.thread_state] ? `${STATE_WORDS[row.thread_state]} · ` : ""}${bar.replies} ${bar.replies === 1 ? "reply" : "replies"}${row.reading && row.thread_state !== "lead_working" && html` <${Dot} />`}</span>
        <span class="thread-newest"><b>${newest.name ?? "You"}</b> ${words}</span>
        <span class="thread-age">${ago(Date.now() - newest.at)}</span>
      </button>`;
  }
  return null;
}

// The thread sheet: its rows, drawn as the chat draws them, and a composer whose messages go in
// the thread (`composer`, built by the chat). Beside the chat on a wide
// screen, over it on a phone (tasks.js `Sheet`). The log follows its end as the chat's does
// (lib.js `useFollowEnd`), and goes to it when the owner's own message comes in. `reading`: the
// places the lead's running turn holds an unanswered message in; `typing` shows in this thread
// when it is one.
export function ThreadPage({ project, item: key, rows = [], draw, composer, onClose, onReply, grip, reading = [], typing = null, limit = null }) {
  const shown = rowsOf(rows, key).map((row) => ({ ...row, first: undefined, last: undefined }));
  runs(shown, (row) => row.kind === "message");
  const root = rows.find((row) => row.key === key)?.thread ?? key;
  const { log, node, scrolled, toEnd, reveal } = useFollowEnd(`thread-${root}`, shown.length > 0);
  // ^ Where a thread opens is its root's `opens` (wsx-core `thread::Opens`, what the owner reads next):
  // `ask` at the first bubble that asks, `top` at the task's head (title, Live, What changed),
  // `end` where the log opens (`useFollowEnd`). A task older than the rows read has no root here: its
  // detail, read for the head, says it by the task's own state (`TaskDetail::opens`).
  const [read, setRead] = useState(/** @type {{ root: string, opens: string } | null} */ (null));
  const opens = rows.find((row) => row.key === root)?.opens ?? (read && read.root === root ? read.opens : null);
  // ^ A route that names a row (a notification's) opens at that row (below), also after the detail is
  // read; the sheet keeps this page for the next thread, which opens by its own `opens`.
  const aimed = useRef(null);
  const aimedRoot = useRef(null);
  useEffect(() => {
    if (key !== root || aimedRoot.current === root) return;
    const log = node.current;
    const row = { ask: () => log?.querySelector(".ask-bubble, .ask-options")?.closest(".bubble"), top: () => log?.children[0] }[opens]?.();
    reveal(row, "start");
  }, [root, shown.length > 0, Boolean(opens)]);
  // ^ Only one change of `opens` moves the log of an open thread: `ask` turning `top`, a task that lands while its ask is
  // what the owner is at (the ask card goes, the log would stand where it was): it goes to the task's head, where Land's
  // outcome is. Any other change (a new question, a task that stops) leaves the owner where they read.
  const was = useRef({ root, opens });
  useEffect(() => {
    const landed = was.current.root === root && was.current.opens === "ask" && opens === "top";
    was.current = { root, opens };
    if (landed && key === root) reveal(node.current?.children[0], "start");
  }, [root, opens]);
  // ^ A route that names a row of the thread (a notification's) opens at that row, marked, once;
  // the route then names the root, as the page's place the server holds pushes back by. The sheet's
  // dialog opens after this page's first effects, and a log in a closed dialog has no height and
  // cannot scroll: the aim waits for the log to show.
  useEffect(() => {
    if (key === root || aimed.current === key) return;
    const element = node.current;
    const find = () => element?.querySelector(`[data-key="${key}"]`);
    trace("row", { key, root, found: Boolean(find()), height: element?.clientHeight });
    if (!find()) return;
    const aim = () => {
      const row = find();
      if (!row) return;
      aimed.current = key;
      aimedRoot.current = root;
      reveal(row);
      markFound(row);
      replaceHash(rootRoute(location.hash, root));
    };
    if (element.clientHeight) return aim();
    const showing = new ResizeObserver(() => {
      if (!element.clientHeight) return;
      showing.disconnect();
      aim();
    });
    showing.observe(element);
    return () => showing.disconnect();
  }, [key, shown.length]);
  // ^ Reply on a bubble quotes it in this thread's composer; without it the words quote nothing.
  const [logRef, menu] = useReply(onReply, log);
  const newest = shown.at(-1);
  useEffect(() => { if (newest?.author === "owner") toEnd(); }, [newest?.key]);
  const task = Number(/^task-(\d+)$/.exec(root)?.[1]) || null;
  return html`
    <div class="page thread-page">
      <${SheetBar} grip=${grip} onClose=${onClose}><span class="bar-label">${task ? `#${task}` : "Thread"}</span></${SheetBar}>
      <div class="log thread-log" ref=${logRef} onScroll=${scrolled} role="log" aria-label="Thread">
        ${task && html`<${TaskState} key=${task} project=${project} task=${task} onOpens=${(opens) => setRead({ root, opens })} />`}
        ${shown.length ? shown.map((row) => draw(row, false, true))
          : !task && html`<p class="empty">This thread is not in the part of the chat that is read.</p>`}
        ${reading.includes(root) && typing}
      </div>
      ${limit && composer && html`<${LimitLine} text=${limit} />`}
      ${composer}
      ${menu}
    </div>`;
}
