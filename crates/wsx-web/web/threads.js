// Threads of a chat (docs/design/task-threads.md): wsx-core `thread::place` sets each row's
// `thread`, the key of the row it replies under; this only sorts the rows for drawing, as
// wsx-core `thread::in_main`, `rows_of` and `bars` do for the TUI. A thread's route is
// `#/c/<chat>/thread/<key>`: a root's key, or the key of a row in it.
import { ago, html } from "./lib.js";
import { SheetBar } from "./ui.js";
import { runs } from "./bubbles.js";

// The main chat's rows and each thread's bar (reply count and newest reply), by root key. A row in
// a thread stays out of the main chat unless it is the thread's open ask (wsx-core put it last) or
// its root is not among `rows`.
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
    if (root) root.bar = `${bar.replies} ${bar.newest.key}`;
  }
  return { main: rows.filter((row) => !row.thread || row.asks || !keys.has(row.thread)), bars };
}

// The rows of the thread `key` names: its root, then its replies in time order.
export function rowsOf(rows, key) {
  const root = rows.find((row) => row.key === key)?.thread ?? key;
  return rows.filter((row) => row.key === root || row.thread === root)
    .sort((left, right) => (left.key !== root) - (right.key !== root) || left.at - right.at);
}

// What a message in the thread `key` quotes, so the lead's reply and wsx-core keep it there: the
// newest lead row with an id, else its To check item, else its root.
export function threadReply(rows, key) {
  const shown = rowsOf(rows, key);
  const lead = shown.findLast((row) => row.author !== "owner" && row.id != null && row.quote);
  if (lead) return { line: lead.quote, id: lead.id };
  const root = shown[0];
  if (root?.kind === "check") return { line: root.item.check, check: root.item.id };
  return root?.id != null ? { line: root.quote ?? root.text, id: root.id } : null;
}

// Under a thread's root, its bar: the reply count, the newest reply's writer and words and its
// age; on a thread's open ask in the main chat, the way into its thread. A tap opens the thread.
export function ThreadLink({ row, bar, onOpen }) {
  if (bar) {
    const newest = bar.newest;
    const words = (newest.text || newest.item?.check || "").split("\n")[0];
    return html`
      <button class="thread-bar" type="button" onClick=${() => onOpen(row.key)} aria-label=${`Open the thread: ${bar.replies} ${bar.replies === 1 ? "reply" : "replies"}`}>
        <span class="thread-count">${bar.replies} ${bar.replies === 1 ? "reply" : "replies"}</span>
        <span class="thread-newest"><b>${newest.name ?? "You"}</b> ${words}</span>
        <span class="thread-age">${ago(Date.now() - newest.at)}</span>
      </button>`;
  }
  if (row.thread && row.asks) {
    return html`<button class="thread-bar" type="button" data-asks="" onClick=${() => onOpen(row.thread)}>
      <span class="thread-count">In a thread</span><span class="thread-newest">Answer there</span></button>`;
  }
  return null;
}

// The thread sheet: its rows, drawn as the chat draws them, and a composer whose messages quote
// the thread (`composer`, built by the chat with `threadReply`). Beside the chat on a wide
// screen, over it on a phone (tasks.js `Sheet`).
export function ThreadPage({ item: key, rows = [], draw, composer, onClose, grip }) {
  const shown = rowsOf(rows, key).map((row) => ({ ...row, first: undefined, last: undefined }));
  runs(shown, (row) => row.kind === "message");
  return html`
    <div class="page task-page thread-page">
      <${SheetBar} grip=${grip} onClose=${onClose}><span class="bar-label">Thread</span></${SheetBar}>
      <div class="scroll">
        <div class="log thread-log" role="log" aria-label="Thread">
          ${shown.length ? shown.map((row) => draw(row, false, true))
            : html`<p class="empty">This thread is not in the part of the chat that is read.</p>`}
        </div>
      </div>
      ${composer}
    </div>`;
}
