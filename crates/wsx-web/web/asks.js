// What the owner presses on a bubble: its buttons, what the pressed one reads while its press
// runs, and what came of it, in the same place (docs/web-client-tasks.md "Presses").
import { api, messageOf } from "./api.js";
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

// The state of the action a row runs, kept across renders: `run` starts it. `keep`: its buttons
// stay off after it worked, until the next read puts what came of it in their place; an action
// that answers `false` left that undone, and they come back.
export function useRowAction(key) {
  const status = actionOf(key);
  const [, renew] = useState(0);
  const refresh = () => renew((count) => count + 1);
  const run = async (action, pressed = null, keep = false) => {
    status.busy = true;
    status.error = "";
    status.pressed = pressed;
    refresh();
    try {
      status.busy = (await action()) !== false && keep;
    } catch (failure) {
      status.error = messageOf(failure);
      status.busy = false;
    }
    refresh();
  };
  return [status, run];
}

// wsx's own buttons (wsx-core `AskKind::buttons`): each one's word and tone, and what the
// pressed one reads while its press runs.
const BUTTONS = { deny: ["Deny", "danger"], approve: ["Approve", "accent"], dismiss: ["Dismiss"], land: ["Land", "accent"], close: ["Close", "accent"], merged: ["It is merged: end the task", "accent"] };
const PRESSING = { Approve: "Approving…", Deny: "Denying…", Land: "Landing…", Close: "Closing…", "It is merged: end the task": "Ending…", Dismiss: "Dismissing…" };

// The buttons of one ask and its error: `button` makes one that reads what it is doing once
// pressed (docs/web-client-tasks.md "Presses").
/** @returns {[(label: string, action: () => Promise<unknown>, tone?: string | null, keep?: boolean) => ReturnType<typeof html>, ReturnType<typeof html> | string | false]} */
function usePress(key) {
  const [status, run] = useRowAction(key);
  // ^ A choice is a sent message: the ask may stand until the lead acts on it, so its buttons
  // come back (`keep` false).
  const button = (label, action, tone, keep = true) => html`
    <button class="button button-sm" type="button" key=${label} data-tone=${tone ?? null} disabled=${status.busy} onClick=${() => run(action, label, keep)}>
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
    ${can("task_act") && html`<div class="ask-options">${["deny", "approve"].map((press) => button(BUTTONS[press][0], decide(press), BUTTONS[press][1]))}</div>`}
    ${failure}`;
}

// The buttons under an ask in its thread: one for each choice the ask ends with, which sends its
// words as the owner's answer, then wsx's own for its kind. Anything else is answered in the box.
export function AskActions({ project, room, need }) {
  const [button, failure] = usePress(`${project}/ask-${need.thread}-${need.id ?? need.task}-${need.since_unix_ms}`);
  if (!can("task_act")) return null;
  // ^ The words quote what is asked: the reply that asks, else the task's ask row.
  const quote = need.ask ?? (need.task != null ? { task: need.task, line: need.line } : null);
  const send = (words) => () => api(`api/tasks/${project}/say`, { method: "POST", json: { text: words, ...(quote != null && { quote }), ...asThread(need.thread), ...(room ? { chat: room } : {}) }, timeout: 60_000 });
  const item = { kind: need.kind, task: need.task, approval: need.id, ask: need.ask };
  // ^ Merged ends the task as a land does: the host's land of a pull request task ends it.
  const decide = (action) => () => act(project, item, action === "merged" ? "land" : action);
  const own = (press) => button(BUTTONS[press][0], decide(press), BUTTONS[press][1]);
  return html`
    ${need.options.length > 0 && html`<div class="ask-options" role="group" aria-label="Choices">${need.options.map((option) => button(option, send(option), null, false))}</div>`}
    ${need.buttons.length > 0 && html`<div class="ask-options">${need.buttons.map(own)}</div>`}
    ${failure}`;
}
