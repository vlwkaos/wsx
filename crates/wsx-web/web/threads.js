// Threads of a chat (docs/design/task-threads.md): wsx-core `thread::place` sets each row's
// `thread`, the key of the row it replies under; this only sorts the rows for drawing, as
// wsx-core `thread::in_main`, `rows_of` and `bars` do for the TUI. A thread's route is
// `#/c/<chat>/thread/<key>`: a root's key, or the key of a row in it.
import { ago, html, useEffect, useFollowEnd } from "./lib.js";
import { SheetBar } from "./ui.js";
import { runs } from "./bubbles.js";

// The main chat's rows and each thread's bar (reply count and newest reply), by root key. A row in
// a thread stays out of the main chat, also the one that asks: its root's bar says so. A row whose
// root is not among `rows` stays, but a To check item: the task has no row here, and the item is in its
// thread and the To check list.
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
  // ^ A task's root while it needs nothing of the owner has no row here until someone writes in its
  // thread (wsx-core `thread::in_main`, `talked`): a thread the owner answered in stays.
  const talked = new Set(rows.filter((row) => row.kind === "message" && row.thread).map((row) => row.thread));
  const quiet = (row) => row.kind === "line" && row.key.startsWith("task-") && row.thread_state !== "your_turn" && !talked.has(row.key);
  return { main: rows.filter((row) => (!row.thread || (!keys.has(row.thread) && row.kind !== "check")) && !quiet(row)), bars };
}

// The rows of the thread `key` names: its root, then its replies in time order.
export function rowsOf(rows, key) {
  const root = rows.find((row) => row.key === key)?.thread ?? key;
  return rows.filter((row) => row.key === root || row.thread === root)
    .sort((left, right) => (left.key !== root) - (right.key !== root) || left.at - right.at);
}

// What a message in the thread `key` quotes, so the lead's reply and wsx-core keep it there: the
// newest lead row with an id; else, in a task's thread (`task-<n>`), what the task asks (its line,
// which names it), else its newest To check item; else its root.
export function threadReply(rows, key) {
  const shown = rowsOf(rows, key);
  const lead = shown.findLast((row) => row.author !== "owner" && row.id != null && row.quote);
  if (lead) return { line: lead.quote, id: lead.id };
  const root = shown[0];
  if (root?.turn && root.turn.kind !== "check") return { line: root.turn.line };
  const item = shown.findLast((row) => row.kind === "check")?.item;
  if (item) return { line: item.check, check: item.id };
  const task = /^task-(\d+)$/.exec(key)?.[1];
  if (task) return { line: `#${task}: more` };
  return root?.id != null ? { line: root.quote ?? root.text, id: root.id } : null;
}

// What a thread's state says in its bar (wsx-core `ThreadState`, set on the root row).
export const STATE_WORDS = { your_turn: "Your turn", lead_working: "Lead working", done: "Done" };

// Under a thread's root, its bar: the thread's state, the reply count, the newest reply's writer
// and words and its age. A tap opens the thread.
export function ThreadLink({ row, bar, onOpen }) {
  if (bar) {
    const newest = bar.newest;
    const words = (newest.text || newest.item?.check || "").split("\n")[0];
    return html`
      <button class="thread-bar" type="button" data-state=${row.thread_state} data-unread=${row.unread ? "" : null} onClick=${() => onOpen(row.key)}
        aria-label=${`Open the thread: ${STATE_WORDS[row.thread_state] ?? ""}, ${bar.replies} ${bar.replies === 1 ? "reply" : "replies"}${row.unread ? ", unread" : ""}`}>
        ${row.unread && html`<span class="thread-unread" aria-hidden="true"></span>`}
        <span class="thread-count">${STATE_WORDS[row.thread_state] ? `${STATE_WORDS[row.thread_state]} · ` : ""}${bar.replies} ${bar.replies === 1 ? "reply" : "replies"}</span>
        <span class="thread-newest"><b>${newest.name ?? "You"}</b> ${words}</span>
        <span class="thread-age">${ago(Date.now() - newest.at)}</span>
      </button>`;
  }
  return null;
}

// The thread sheet: its rows, drawn as the chat draws them, and a composer whose messages quote
// the thread (`composer`, built by the chat with `threadReply`). Beside the chat on a wide
// screen, over it on a phone (tasks.js `Sheet`). The log follows its end as the chat's does
// (lib.js `useFollowEnd`), and goes to it when the owner's own message comes in. `answering`:
// the root of the thread the lead's running turn answers; then `typing` shows here, not in the chat.
export function ThreadPage({ item: key, rows = [], draw, composer, onClose, grip, answering = null, typing = null }) {
  const shown = rowsOf(rows, key).map((row) => ({ ...row, first: undefined, last: undefined }));
  runs(shown, (row) => row.kind === "message");
  const root = rows.find((row) => row.key === key)?.thread ?? key;
  const { log, scrolled, toEnd } = useFollowEnd(`thread-${root}`, shown.length > 0);
  const newest = shown.at(-1);
  useEffect(() => { if (newest?.author === "owner") toEnd(); }, [newest?.key]);
  return html`
    <div class="page task-page thread-page">
      <${SheetBar} grip=${grip} onClose=${onClose}><span class="bar-label">Thread</span></${SheetBar}>
      <div class="log thread-log" ref=${log} onScroll=${scrolled} role="log" aria-label="Thread">
        ${shown.length ? shown.map((row) => draw(row, false, true))
          : html`<p class="empty">This thread is not in the part of the chat that is read.</p>`}
        ${answering === root && typing}
      </div>
      ${composer}
    </div>`;
}
