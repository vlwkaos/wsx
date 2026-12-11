// What the owner presses on a bubble: its buttons, what the pressed one reads while its press
// runs, and what came of it, in the same place (docs/web-client-tasks.md "Presses").
import { api } from "./api.js";
import { clock, html, useState } from "./lib.js";
import { can } from "./store.js";
import { act } from "./task-api.js";

// The say request's `thread`: a key that names one (wsx-core `Thread`).
export const asThread = (key) => (/^(message|reply|task)-\d+$/.test(key ?? "") ? { thread: key } : {});

const pending = new Map();
const actionOf = (key) => {
  if (!pending.has(key)) pending.set(key, { busy: false, error: "", pressed: null });
  return pending.get(key);
};

// The state of the action a row runs, kept across renders: `run` starts it. `once`: a press on an
// ask, whose buttons stay off after it worked, until the next read puts what came of it there.
export function useRowAction(key, once = false) {
  const status = actionOf(key);
  const [, renew] = useState(0);
  const refresh = () => renew((count) => count + 1);
  const run = async (action, pressed = null) => {
    status.busy = true;
    status.error = "";
    status.pressed = pressed;
    refresh();
    try {
      await action();
      status.busy = once;
    } catch (failure) {
      status.error = failure.message;
      status.busy = false;
    }
    refresh();
  };
  return [status, run];
}

// What the pressed button reads while its press runs.
const PRESSING = { Approve: "Approving…", Deny: "Denying…", Land: "Landing…", Close: "Closing…", Dismiss: "Dismissing…" };

// The buttons of one ask and its error: `button` makes one that reads what it is doing once
// pressed (docs/web-client-tasks.md "Presses").
function usePress(key) {
  const [status, run] = useRowAction(key, true);
  const button = (label, action, tone) => html`
    <button class="button button-sm" type="button" key=${label} data-tone=${tone ?? null} disabled=${status.busy} onClick=${() => run(action, label)}>
      ${status.busy && status.pressed === label ? PRESSING[label] ?? "Sending…" : label}</button>`;
  return [button, status.error && html`<p class="error" role="alert">${status.error}</p>`];
}

// An approval under the bubble that asks, wherever that bubble shows: Deny and Approve while it
// waits, then the line of what came of it.
export function Approval({ project, asked }) {
  const [button, failure] = usePress(`${project}/approval-${asked.approval}`);
  if (asked.done) {
    return html`<p class="status-line" data-tone=${asked.failed ? "danger" : null} data-done=${asked.approval}>${asked.done} · ${clock(asked.unix_ms)}</p>`;
  }
  const decide = (action) => () => act(project, { kind: "approval", approval: asked.approval }, action);
  return html`
    <p class="ask-label">Your turn · ${asked.label}</p>
    ${can("task_act") && html`<div class="ask-options">${button("Deny", decide("deny"), "danger")}${button("Approve", decide("approve"), "accent")}</div>`}
    ${failure}`;
}

// The buttons under a waiting task's ask in its thread: one for each choice the ask ends with, which
// sends its words as the owner's answer, for a question of no task Dismiss, and for a task that waits to land, Land. Anything else is
// answered in the box.
export function AskActions({ project, room, need }) {
  const [button, failure] = usePress(`${project}/ask-${need.thread}-${need.id ?? need.task}-${need.since_unix_ms}`);
  if (!can("task_act")) return null;
  // ^ The words quote what is asked: the reply that asks, else the task's ask row.
  const quote = need.ask ?? (need.task != null ? { task: need.task, line: need.line } : null);
  const send = (words) => () => api(`api/tasks/${project}/say`, { method: "POST", json: { text: words, ...(quote != null && { quote }), ...asThread(need.thread), ...(room && { chat: room }) }, timeout: 60_000 });
  const item = { kind: need.kind, task: need.task, approval: need.id, ask: need.ask };
  const decide = (action) => () => act(project, item, action);
  const actions = need.kind === "approval" ? [button("Deny", decide("deny"), "danger"), button("Approve", decide("approve"), "accent")]
    : need.kind === "question" && !need.thread.startsWith("task-") ? button("Dismiss", decide("dismiss"))
    : need.kind !== "land" ? null
    : need.close ? button("Close", decide("close"), "accent")
    : button("Land", decide("land"), "accent");
  return html`
    ${need.options.length > 0 && html`<div class="ask-options" role="group" aria-label="Choices">${need.options.map((option) => button(option, send(option)))}</div>`}
    ${actions && html`<div class="ask-options">${actions}</div>`}
    ${failure}`;
}
