// Manager mode on a project: the manager chat as messages with short task chips, what needs
// the owner and what runs in pills in the composer row that open lists over it, the `#` task picker, and a
// task's or the project overview's sheet over the chat (docs/web-client-tasks.md). Fixed actions
// go straight to wsx.
import { api } from "./api.js";
import { ago, html, Icon, keepIn, plural, readMap, useCoalescedLoad, useEffect, useFollowEnd, useLayoutEffect, useMemo, useNow, useRef, useState } from "./lib.js";
import { backTarget, can, chatHash, goBack, leaveFor, sheetHash, shows, state, touch, useEventLoad, useStore } from "./store.js";
import { Back, confirmDialog, MoreMenu, PrivateMark, SheetPage, toast, useWide } from "./ui.js";
import { STATE_WORDS, ThreadLink, ThreadPage, threadReply, threadsOf } from "./threads.js";
import { ComposerBox, grow, JumpButton, Suggestions, useDraft, useListKeys, useRecent, withNewLine } from "./chat.js";
import { AskBubble, Bubble, CheckBubble, conversation, Dots, Fold, leadSpeaksLast, NeedLine, QuietReply, StatusLine, TalkLine, Typing } from "./bubbles.js";
import { FindBar, FindButton } from "./find.js";
import { markFound, quoteSplit, useReply, withQuote } from "./reply.js";
import { useGesture, useKey } from "./interact.js";
import { readTaskAhead, TaskPage } from "./task.js";
import { ProjectOverview } from "./overview.js";
import { ChecksPage } from "./checks.js";
import { UsagePage } from "./usage.js";
import { MediaPage } from "./media.js";
import { RoutineActions, routineAct, routineRow, useRoutines } from "./routines.js";
import { present, shownTrays, TRAYS, trayCounts, trayWords } from "./trays.js";
import { PanelsButton, PanelsPage } from "./panels.js";
import { loadTasks, act } from "./task-api.js";
import { agentWords, BANDS, calm, KIND_TONE, LEAVE_MS, rowLine, skillCuts, taskLink, TaskTitle, withChips } from "./task-words.js";

// A count that ticks: it is a new element when it changes, which plays its entry.
const Tick = ({ value }) => html`<span class="tick" key=${value}>${value}</span>`;

// `list` with the items that just left kept in place for LEAVE_MS, to play their exit:
// `[{ item, key, leaving }]`.
function useLeaving(list, keyOf) {
  const [ghosts, setGhosts] = useState([]);
  const last = useRef(list);
  useEffect(() => {
    const keys = new Set(list.map(keyOf));
    const gone = calm() ? [] : last.current.filter((item) => !keys.has(keyOf(item))).map((item) => ({ item, key: keyOf(item), at: last.current.indexOf(item), leaving: true }));
    last.current = list;
    setGhosts((now) => {
      const kept = now.filter((entry) => !keys.has(entry.key));
      return kept.length === now.length && !gone.length ? now : [...kept, ...gone];
    });
    if (gone.length) setTimeout(() => setGhosts((now) => now.filter((entry) => !gone.includes(entry))), LEAVE_MS);
  }, [list.map(keyOf).join()]);
  const rows = list.map((item) => ({ item, key: keyOf(item), leaving: false }));
  for (const ghost of ghosts) rows.splice(Math.min(ghost.at, rows.length), 0, ghost);
  return rows;
}

const sameFields = (a, b) => {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => a[key] === b[key]);
};

// A For you row that is answered in place, with its buttons: an approval, and a question that is
// no task's. Every other row opens its thread.
export const direct = (item) => item.kind === "approval" || (item.kind === "question" && !item.thread.startsWith("task-"));
export const itemKey = (item) => item.kind === "approval" ? item.approval : direct(item) ? `ask-${item.ask}` : item.thread;

// Outcomes of actions, by `<project>/<item>`, kept across the cards' re-renders.
const pending = new Map();
const actionOf = (key) => {
  if (!pending.has(key)) pending.set(key, { busy: false, error: "" });
  return pending.get(key);
};

// One row of the For you, Tasks and Routines lists, the same in each (docs/web-client-tasks.md
// "Project screen"): the label, then the task's number after it (small, muted, never cut) or,
// for a row without a task, an icon before it; the one line under it, with its glyph;
// the row's actions in a line of their own. The text opens `href`, or `onOpen` when it is a
// button. `nest` comes from the server's `flow.place` (a task in a chain).
function ListRow({ rowKey, leaving, task = null, icon, tone, glyph, label, context, href, onOpen, openLabel, actions, error, nest = 0 }) {
  const line = [context].flat().map((text, at) => text && html`<span class="row-context" key=${at}>${glyph && html`<span class="row-glyph" data-tone=${tone}><${Icon} name=${glyph} /></span>`}${text}</span>`);
  const title = task != null ? html`<${TaskTitle} title=${label} id=${task} />`
    : html`<span class="row-title"><span class="row-icon" data-tone=${tone}><${Icon} name=${icon} /></span><span class="row-label">${label}</span></span>`;
  const body = html`${title}${line}`;
  return html`
    <li class="need" data-key=${rowKey} data-leaving=${leaving ? "" : null} data-nest=${nest || null} inert=${Boolean(leaving)}>
      <div class="row-link list-row">
        ${href ? html`<a class="row-main row-open" href=${href}>${body}</a>`
          : onOpen ? html`<button class="row-main row-open" type="button" aria-label=${openLabel} onClick=${onOpen}>${body}</button>`
          : html`<span class="row-main">${body}</span>`}
        ${actions && html`<span class="row-actions">${actions}</span>`}
      </div>
      ${error && html`<p class="error need-error" role="alert">${error}</p>`}
    </li>`;
}

// ^ An icon and its word, in the row's own line: the title and what the item waits for keep the
// row's width. An icon only (owner, 2026-11-25): the label is the button's title and, with what it
// acts on, its accessible name. `quiet` draws no fill (Dismiss); `danger` is the refusing one.
const rowButton = (busy, label, icon, tone, onClick, extra = {}) => html`
  <button class="icon-button button-sm need-action" type="button" title=${label.split(":")[0]} aria-label=${label} data-tone=${tone} disabled=${busy}
    onClick=${onClick} ...${extra}><${Icon} name=${icon} /></button>`;

// The state of the action a row runs, kept across renders: `run` starts it, `onActing` says an
// action started and `onFailed` that it failed (the reservoir moves the focus on when the row
// leaves, before or after the action's answer).
function useRowAction(key, id, index, onActing, onFailed) {
  const status = actionOf(key);
  const [, renew] = useState(0);
  const refresh = () => renew((count) => count + 1);
  const run = async (action) => {
    status.busy = true;
    status.error = "";
    refresh();
    onActing(id, index);
    try {
      await action();
    } catch (failure) {
      onFailed(id);
      status.error = failure.message;
    }
    status.busy = false;
    refresh();
  };
  return [status, run, refresh];
}

// A task that waits for the owner, one row each in For you: what to do, what lands with its title,
// then what to check. A tap opens its thread, where the ask is whole and is answered
// (docs/web-client-tasks.md "Project screen").
export const TaskAskRow = ({ need, onOpen, leaving }) => html`
  <${ListRow} rowKey=${itemKey(need)} leaving=${leaving} task=${need.task} label=${need.line.replace(/^#\d+: /, "")}
    context=${[need.lands ? `${need.lands} · ${need.title}` : need.title, need.check]}
    onOpen=${() => onOpen(need.thread)} openLabel=${`Open the thread: ${need.line}`} />`;

// An approval or an open question in For you, with its actions: an approval reads as the action it
// asks for, never as its id; a question has Reply (`onReply` opens its thread) and Dismiss, and its
// words are a button that opens that thread too (`onShow`).
export function NeedRow({ project, item, index, onActing, onFailed, onReply, onShow, leaving }) {
  const [status, doAct, refresh] = useRowAction(`${project}/${itemKey(item)}`, itemKey(item), index, onActing, onFailed);
  const run = (action) => doAct(() => act(project, item, action));
  const button = (...args) => rowButton(status.busy, ...args);
  const asks = item.kind === "question";
  let actions = null;
  if (!can("task_act")) actions = null;
  else if (asks) {
    actions = html`${button("Dismiss", "fail", "quiet", () => run("dismiss"), { "aria-label": `Dismiss: ${item.label}` })}${button("Reply", "reply", "accent", () => onReply(item.label, item.thread), { "aria-label": `Reply: ${item.label}` })}`;
  } else if (status.running) {
    // ^ The approved action runs until its decision settles the row; it may take minutes.
    actions = html`<span class="row-context" role="status">Running…</span>`;
  } else {
    const approve = async () => {
      await run("approve");
      if (!status.error) { status.running = true; refresh(); }
    };
    actions = html`${button("Deny", "fail", "danger", () => run("deny"), { "aria-label": `Deny: ${item.label}` })}${button("Approve", "pass", "accent", approve, { "aria-label": item.label })}`;
  }
  return html`
    <${ListRow} rowKey=${itemKey(item)} leaving=${leaving} icon=${asks ? "reply" : "unchecked"} tone=${KIND_TONE[item.kind]}
      label=${item.label} context=${asks ? "Your turn" : item.why ?? item.title ?? item.url ?? item.commit ?? ""}
      href=${item.task != null ? taskLink(project, item.task) : null}
      onOpen=${asks ? () => onShow(item.thread) : null} openLabel=${`Show the question: ${item.label}`}
      actions=${actions} error=${status.error} />`;
}

// The buttons under a waiting task's ask in its thread: one for each choice the ask ends with, which
// sends its words as the owner's answer, and for a task that waits to land, Land or, on a live trial,
// Pass and land and Fail (docs/tasks.md "Hold and trial"). Anything else is answered in the box.
function AskActions({ project, room, need, onFail }) {
  const key = `${need.thread}-${need.id ?? need.task}`;
  const [status, run] = useRowAction(`${project}/ask-${key}`, key, 0, () => {}, () => {});
  const overview = useStore().tasks[project];
  const trial = need.task != null && overview?.trial?.task === need.task ? overview.trial : null;
  if (!can("task_act")) return null;
  const button = (label, onClick, tone) => html`
    <button class="button button-sm" type="button" key=${label} data-tone=${tone ?? null} disabled=${status.busy} onClick=${onClick}>${label}</button>`;
  const send = (words) => run(() => api(`api/tasks/${project}/say`, { method: "POST", json: { text: withQuote(need.line, words), thread: need.thread, ...(room && { chat: room }) }, timeout: 60_000 }));
  const item = { kind: need.kind, task: need.task, approval: need.id, label: need.line };
  const decide = (action) => () => run(() => act(project, item, action));
  const actions = need.kind === "approval" ? [button("Deny", decide("deny"), "danger"), button("Approve", decide("approve"), "accent")]
    : need.kind !== "land" ? null
    : trial?.stage === "live" ? [button("Fail: tell the chat", onFail, "danger"), button("Pass and land", decide("pass"), "accent")]
    : trial ? html`<span class="row-context" role="status">Going live…</span>`
    : need.close ? button("Close", decide("close"), "accent")
    : button("Land", decide("land"), "accent");
  return html`
    ${need.options.length > 0 && html`<div class="ask-options" role="group" aria-label="Choices">${need.options.map((option) => button(option, () => send(option)))}</div>`}
    ${actions && html`<div class="ask-options">${actions}</div>`}
    ${status.error && html`<p class="error" role="alert">${status.error}</p>`}`;
}

// An action the owner approved in the chat that runs when its task lands: no choice left, so no
// button (docs/tasks.md "Approvals").
const WaitingRow = ({ project, item }) => html`
  <${ListRow} rowKey=${`wait-${item.approval}`} icon="pause" label=${item.label}
    context=${`Runs when #${item.after} lands`} href=${taskLink(project, item.after)} />`;

// An open task in the Tasks list: its number, title and `rowLine`; a task in a chain nests under
// the task it waits for (`flow.place`, the server's order).
const TaskRow = ({ project, task, leaving }) => {
  const { glyph, text } = rowLine(task);
  return html`
    <${ListRow} rowKey=${`run-${task.id}`} leaving=${leaving} task=${task.id} glyph=${glyph} tone=${glyph === "play" ? "working" : null}
      label=${task.title} context=${text} href=${taskLink(project, task.id)} nest=${task.flow.place.depth} />`;
};

// The four lists over the composer and the pills that open them (docs/web-client-tasks.md
// "Project screen"); the trays are defined in trays.js, as Home shows them. One list is open at a time.
// The open list's name, or null: a list whose count fell to 0 closes. A tap on the open pill
// closes it; a tap on another pill switches to its list.
function useTray(counts) {
  const [tray, setTray] = useState(null);
  const open = tray && present(counts, TRAYS.find((each) => each.key === tray)) ? tray : null;
  useEffect(() => { if (tray && !open) setTray(null); }, [tray, open]);
  return [open, (key) => setTray(open === key ? null : key), setTray];
}

// `bar`: a device that cannot act has no composer, so the pills stand in a bar of their own.
function Pills({ counts, open, onToggle, bar = false }) {
  const shown = shownTrays(counts);
  if (!shown.length) return null;
  return html`
    <div class=${bar ? "pills pill-bar" : "pills"} role="group" aria-label="For you, tasks, routines">
      ${shown.map((tray) => html`
        <button class="pill" type="button" key=${tray.key} data-kind=${tray.key} data-tone=${tray.tone?.(counts) ?? null} aria-pressed=${open === tray.key}
          aria-controls=${open === tray.key ? "reservoir-list" : null} aria-label=${trayWords(tray, counts)}
          onClick=${() => onToggle(tray.key)}>
          <${Icon} name=${tray.icon} /><span class="pill-count"><${Tick} value=${tray.count(counts)} /></span><span class="pill-label" aria-hidden="true">${tray.label}</span>
        </button>`)}
    </div>`;
}

// A routine in the Routines list: the schedule, the last run and whether it has a message. A
// tap on the text of a routine with a message takes the chat to it (`onRun`); the actions turn
// the routine on or off and run it now, for a device that may act. `onList` takes the list the
// action answers.
function RoutineRow({ project, row, now, onList, onRun }) {
  const [status, doAct] = useRowAction(`${project}/routine-${row.name}`, row.name, 0, () => {}, () => {});
  const { tone, message, context } = routineRow(row, now);
  const actions = can("task_act") && html`<${RoutineActions} row=${row} busy=${status.busy} onAct=${(verb) => doAct(async () => onList(await routineAct(project, row.name, verb)))} />`;
  return html`
    <${ListRow} rowKey=${`routine-${row.name}`} icon="routines" tone=${tone} label=${row.name} context=${context}
      onOpen=${message != null ? () => onRun(message) : null} openLabel=${`Show the message of ${row.name}'s last run`}
      actions=${actions} error=${status.error} />`;
}

// The open list, pinned over the composer: For you (one row for each task that waits for the owner,
// then the approvals and questions with their actions), Tasks (every open task in
// its chain, under the band of the chain's head) or Routines. Done tasks are in none of them. A cleared row leaves and the focus moves to the next row's action,
// or to the composer after the last one. A question's label opens its thread; a routine's moves the chat to its run.
function Reservoir({ project, open, items, tasks, waiting, threads, routines, onRoutines, look, onLooked, onReply, onShow, onRun, onThread, onClose, onOpenList }) {
  const node = useRef();
  // ^ A focus inside the list would fall to the body when the list goes: it goes to the open pill.
  const close = () => {
    if (node.current?.contains(document.activeElement)) document.querySelector(`.pill[data-kind=${open}]`)?.focus({ preventScroll: true });
    onClose();
  };
  // ^ The row whose action runs: a `tasks` event may remove it long before the answer comes.
  const cleared = useRef(null);
  // ^ A task that waits for the owner is in For you (`items`), not in this list: one row says how many wait.
  const openTasks = tasks.filter((task) => task.flow?.place && !items.some((item) => item.task === task.id && (item.kind !== "approval" || task.stage === "your_turn")));
  const taskAsks = items.filter((item) => !direct(item));
  const others = items.filter(direct);
  // ^ The count of the For you pill: its rows.
  const forYou = items.length;
  const keys = [...taskAsks.map(itemKey), ...others.map(itemKey)];
  const askRows = useLeaving(taskAsks, itemKey);
  const needRows = useLeaving(others, itemKey);
  const runRows = useLeaving(openTasks, (task) => `run-${task.id}`);
  const now = useNow(open === "routines");
  useLayoutEffect(() => {
    const done = cleared.current;
    if (!done || keys.includes(done.key)) return;
    cleared.current = null;
    // ^ Only when the focus is still in the list, or left with the removed button.
    const focus = document.activeElement;
    if (focus && focus !== document.body && !node.current?.contains(focus)) return;
    const next = keys[Math.min(done.index, keys.length - 1)];
    const row = next && node.current?.querySelector(`.need[data-key="${CSS.escape(next)}"]`);
    // ^ The row's action first; its title only when the site may not act; the open pill last.
    const target = row?.querySelector(".need-action") ?? row?.querySelector(".row-open") ?? document.querySelector(".pill[aria-pressed=true]");
    target?.focus({ preventScroll: true });
  }, [keys.join()]);
  // ^ Escape closes the list from inside it, from the pills or from the page body (a text field keeps
  // its own Escape). The focus goes to the pill, never to a text field: that opens a phone's keyboard.
  useKey(Boolean(open), (event) => {
    const at = event.target;
    if (event.key !== "Escape" || event.defaultPrevented || !(at === document.body || at.closest?.(".reservoir, .pills"))) return;
    event.preventDefault();
    close();
  });
  // ^ A tag under a reply asked for this row: it scrolls into view and shows marked, as a found message does.
  // The list reveals by growing from no height, so the row is brought into view again when the reveal ends.
  useLayoutEffect(() => {
    if (!look || open !== "you") return;
    const row = node.current?.querySelector(`.need[data-key="${CSS.escape(look)}"]`);
    if (row) {
      const show = () => row.isConnected && row.scrollIntoView({ block: "nearest" });
      show(); markFound(row);
      Promise.allSettled(node.current.getAnimations({ subtree: true }).map((animation) => animation.finished)).then(show);
    }
    onLooked();
  }, [look, open]);
  // ^ Open, each item's task is read ahead, so its sheet shows at once.
  useEffect(() => {
    if (open === "you") for (const item of items) if (item.task != null) readTaskAhead(project, item.task);
  }, [open, keys.join()]);
  if (!open) return null;
  const onActing = (key, index) => { cleared.current = { key, index }; };
  const onFailed = (key) => { if (cleared.current?.key === key) cleared.current = null; };
  const label = TRAYS.find((tray) => tray.key === open).label;
  return html`
    <section class="reservoir" ref=${node} aria-label=${label}>
      <div class="reservoir-reveal" key=${open}>
        <div class="reservoir-body" id="reservoir-list">
          <div class="reservoir-head">
            <span class="reservoir-title">${label}</span>
            <button class="icon-button reservoir-close" type="button" aria-label=${`Close ${label}`} title=${`Close ${label}`} onClick=${close}><${Icon} name="down" /></button>
          </div>
          <div class="reservoir-scroll">
            ${open === "tasks" ? html`
              <ul class="reservoir-list" aria-label="Tasks">
                ${forYou > 0 && html`<${ListRow} rowKey="wait-for-you" icon="unchecked" tone="attention" label=${`${forYou} wait for you`} context="Open For you" onOpen=${() => onOpenList("you")} openLabel=${`${forYou} wait for you: open For you`} />`}
                ${runRows.map(({ item, key, leaving }, at) => {
                  const [place, before] = [item.flow.place, runRows[at - 1]?.item.flow.place];
                  return html`
                    ${before?.band !== place.band && html`<li class="reservoir-band" data-band=${place.band} key=${`band-${place.band}`}>${BANDS[place.band]}</li>`}
                    <${TaskRow} key=${key} project=${project} task=${item} leaving=${leaving} />`;
                })}
                ${waiting.map((item) => html`<${WaitingRow} key=${item.approval} project=${project} item=${item} />`)}
              </ul>` : null}
            ${open === "you" ? html`
              <ul class="reservoir-list" aria-label="For you">
                ${askRows.map(({ item, key, leaving }) => html`<${TaskAskRow} key=${key} need=${item} onOpen=${onThread} leaving=${leaving} />`)}
                ${needRows.map(({ item, key, leaving }) => html`<${NeedRow} key=${key} project=${project} item=${item} index=${taskAsks.length + others.indexOf(item)} onActing=${onActing} onFailed=${onFailed} onReply=${onReply} onShow=${onShow} leaving=${leaving} />`)}
              </ul>` : null}
            ${open === "threads" ? html`
              <ul class="reservoir-list" aria-label="Threads">
                ${threads.map((row) => html`<${ListRow} key=${row.key} rowKey=${row.key} icon="reply" tone=${row.thread_state === "your_turn" ? "attention" : null}
                  label=${(row.quote ?? row.text).split("\n")[0]} context=${[STATE_WORDS[row.thread_state], row.unread && "unread", ago(Date.now() - row.unix_ms)].filter(Boolean).join(" · ")}
                  onOpen=${() => onThread(row.key)} openLabel=${`Open the thread: ${(row.quote ?? row.text).split("\n")[0]}`} />`)}
              </ul>` : null}
            ${open === "routines" ? html`
              ${routines.error ? html`<p class="error empty" role="alert">${routines.error}</p>` : null}
              <ul class="reservoir-list" aria-label="Routines">
                ${routines.routines.map((row) => html`<${RoutineRow} key=${row.name} project=${project} row=${row} now=${now} onList=${onRoutines} onRun=${onRun} />`)}
              </ul>` : null}
          </div>
        </div>
      </div>
    </section>`;
}

// Unsent manager messages by project, kept on this device.
const DRAFTS_KEY = "wsx-manager-drafts";

// While the word at the caret starts with `#` (a task), `@` (another chat) or, as the whole
// text so far, `/` (one of the owner's skills): what it names so far.
function wordQuery(text, caret) {
  const before = text.slice(0, caret);
  const typed = /(?:^|\s)([#@])([\w.-]*)$/.exec(before) ?? /(?:^|\s)(\/)([\w:.-]*)$/.exec(before);
  return typed ? { mark: typed[1], query: typed[2].toLowerCase(), start: caret - typed[2].length - 1 } : null;
}
const within = (names, query, pick) => {
  const starts = names.filter((item) => pick(item).toLowerCase().startsWith(query));
  return [...starts, ...names.filter((item) => !starts.includes(item) && pick(item).toLowerCase().includes(query))].slice(0, 50);
};

// The `@` picker's chats: the shown name with its agent's, muted, and the chat's state as Home reads it from the rows the
// page holds, then the `@id` it types and the chat's goal. The project shows only when the name
// does not say it.
const chatState = (chat) => chat.busy ? ["working", "working"]
  : chat.first != null || chat.counts?.needs > 0 || chat.asks > 0 ? ["waits for you", "attention"]
  : ["idle"];
const chatOptions = (chats, query, store) => within(chats, query, (other) => `${other.id} ${other.name}`).map((other) => {
  const project = store.projects.find((candidate) => candidate.name === other.project);
  const row = store.tasks[project?.id]?.chats?.find((candidate) => candidate.name === other.id);
  const [state, tone] = row ? chatState(row) : [];
  return {
    key: other.id, name: row?.lead ? html`${other.name}<span class="slash-lead"> · ${row.lead}</span>` : other.name, project: other.project === other.name ? null : other.project,
    state, tone, handle: `@${other.id}`, description: other.goal || "No goal yet", insert: `@${other.id} `,
  };
});

// The owner's skills and the other chats, read once per chat while the page is open.
const mentionLists = new Map();
function loadMentions(project, room) {
  const key = `${project}/${room ?? ""}`;
  if (!mentionLists.has(key)) {
    mentionLists.set(key, api(`api/tasks/${project}/mentions`, { query: room && { chat: room } }).catch((failure) => {
      mentionLists.delete(key);
      throw failure;
    }));
  }
  return mentionLists.get(key);
}

const LIST_LABELS = { "#": "Tasks", "@": "Chats", "/": "Skills" };
const emptyNote = (mark, tasks, mentions, failed, retry) => mark === "#" ? (tasks.length ? "No task matches that." : "This project has no task yet.")
  : failed ? html`<span class="slash-failed" role="alert">${failed}</span>
    <button class="link-action" type="button" data-keep-focus onClick=${retry}>Retry</button>`
  : !mentions ? "Loading…"
  : mark === "@" ? (mentions.chats.length ? "No chat matches that." : "There is no other chat.")
  : (mentions.skills.length ? "No skill matches that." : "You have no skills to lend the agents.");

// The `#` picker's tasks: the title and the task's state, then the `#n` it types and its status
// sentence. A task done or closed more than a day ago folds away until the text after `#` names
// it (docs/web-client-tasks.md "Project screen").
const DAY_MS = 86_400_000;
const settled = (task) => ["live", "closed"].includes(task.stage) && Date.now() - task.updated_unix_ms > DAY_MS;
const taskOptions = (tasks, query) => tasks
  .filter((task) => (query || !settled(task)) && (String(task.id).startsWith(query) || task.title.toLowerCase().includes(query))).slice(0, 50)
  .map((task) => ({ key: task.id, name: task.title, handle: `#${task.id}`, state: task.state, tone: task.tone, description: task.status?.sentence, insert: `#${task.id} ` }));
const foldedNote = (tasks, query) => {
  const folded = query ? 0 : tasks.filter(settled).length;
  return folded ? `${folded} done more than a day ago: type a number or a word to find ${folded === 1 ? "it" : "them"}.` : null;
};

// A draft with a mention of task `n`, the caret after it: [text, caret]. A new mention goes after
// the words; one already there stays where it is, and ends with a space so no `#` list opens.
function withMention(text, n) {
  const mark = `#${n}`;
  const found = text.search(new RegExp(`${mark}\\b`));
  if (found < 0) {
    const next = `${text}${text && !/\s$/.test(text) ? " " : ""}${mark} `;
    return [next, next.length];
  }
  const end = found + mark.length;
  if (end === text.length) return [`${text} `, end + 1];
  return [text, /\s/.test(text[end]) ? end + 1 : end];
}

function ManagerComposer({ project, room, thread = null, busy: thinking, reply, onSent, field, pills, tray }) {
  const store = useStore();
  // ^ Another chat's draft is its own, and so is a thread's (`thread`: its key; `reply`, the quote that keeps the lead's answer there, is fixed and not shown).
  const draft = [project, room, thread].filter(Boolean).join("/");
  const [text, setText] = useState(() => readMap(DRAFTS_KEY)[draft] ?? "");
  const [caret, setCaret] = useState(0);
  const { active, setActive, shut, keys } = useListKeys(text);
  const [busy, setBusy] = useState(false);
  // ^ Files to send with the next message; they are lost on leaving the project.
  const files = useRef({ attachments: [], uploads: [] }).current;
  const [, renew] = useState(0);
  const filesChanged = () => renew((count) => count + 1);
  const tasks = store.tasks[project]?.tasks ?? [];
  const typed = shut ? null : wordQuery(text, caret);
  const [mentions, setMentions] = useState(null);
  // ^ A failed read shows its error and a Retry in the list, not "Loading…" for ever.
  const [failed, setFailed] = useState("");
  const [attempt, setAttempt] = useState(0);
  const mark = typed?.mark;
  useEffect(() => {
    if (mark !== "/" && mark !== "@") return undefined;
    let current = true;
    setFailed("");
    loadMentions(project, room).then((value) => { if (current) setMentions(value); }, (failure) => { if (current) setFailed(failure.message); });
    return () => { current = false; };
  }, [project, mark === "/" || mark === "@", attempt]);
  // ^ A status sentence counts minutes, and a wait raises no event: read the tasks as `#` opens.
  useEffect(() => { if (mark === "#") loadTasks(project); }, [project, mark === "#"]);
  // ^ `#` lists tasks, `@` the other projects, `/` the owner's skills the lead can use. A pick
  // reads `/<name>`, as picked: the lead reads the skill by that name (no slash command runs).
  const options = !typed ? null
    : mark === "#" ? taskOptions(tasks, typed.query)
    : mark === "@" ? chatOptions(mentions?.chats ?? [], typed.query, store)
    : within(mentions?.skills ?? [], typed.query, (skill) => skill.name)
      .map((skill) => ({ key: skill.name, name: `/${skill.name}`, description: skill.description, source: "skill", insert: `/${skill.name} ` }));
  const listOpen = Boolean(options);
  useLayoutEffect(() => { if (listOpen) document.getElementById(`slash-${active}`)?.scrollIntoView({ block: "nearest" }); }, [active, listOpen]);
  // ^ A skill word shows in the accent colour (the overlay behind the transparent field), as typed.
  const cuts = skillCuts(text, store.skills[project]);
  const coloured = cuts.some((part) => typeof part !== "string");
  const changed = () => {
    const node = field.current;
    setText(node.value);
    setCaret(node.selectionStart);
    setActive(0);
    keepIn(DRAFTS_KEY, draft, node.value);
    grow(node);
  };
  const drafting = useDraft(field, files, { text, key: project, filesChanged, inlined: () => { changed(); filesChanged(); } });
  const { setError } = drafting;
  const pick = ({ insert }) => {
    const node = field.current;
    node.value = text.slice(0, typed.start) + insert + text.slice(caret);
    const at = typed.start + insert.length;
    node.focus();
    node.setSelectionRange(at, at);
    changed();
  };
  const send = async () => {
    const body = field.current.value.trim();
    if (busy || files.uploads.length || (!body && !files.attachments.length)) return;
    setBusy(true);
    setError("");
    try {
      const attachments = files.attachments.map((item) => item.hash);
      const text = withQuote(reply?.line, body);
      // ^ A say may start the manager first: up to about 40 s (docs/tasks.md "Chat host").
      const answer = await api(`api/tasks/${project}/say`, { method: "POST", json: { text: reply?.id != null || reply?.check ? body : text, attachments, ...(room && { chat: room }), ...(reply?.id != null && { quote_id: reply.id }), ...(reply?.check && { check: reply.check }), ...(thread && { thread }) }, timeout: 60_000 });
      field.current.value = "";
      files.attachments = [];
      changed();
      onSent({ id: answer.id, text });
    } catch (failure) {
      // The draft stays in the field; nothing was sent.
      setError(failure.message);
    }
    setBusy(false);
  };
  const keydown = (event) => {
    if (event.isComposing || event.keyCode === 229) return;
    if (listOpen && keys(event, options, pick)) return;
    if (event.key !== "Enter" || event.shiftKey || touch()) return;
    event.preventDefault();
    send();
  };
  return html`
    <${ComposerBox} files=${files} draft=${drafting} pills=${pills} tray=${tray} inputRef=${field}
      mirror=${coloured && cuts.map((part) => typeof part === "string" ? part : html`<span class="composer-token">${part.word}</span>`)}
      list=${listOpen && html`<${Suggestions} label=${LIST_LABELS[mark]} active=${active} onHover=${setActive} onPick=${pick}
        options=${options}
        notes=${[!options.length && emptyNote(mark, tasks, mentions, failed, () => setAttempt((count) => count + 1)), mark === "#" && foldedNote(tasks, typed.query)]} />`}
      active=${listOpen && options.length ? `slash-${active}` : null}
      field=${{
        "aria-label": `Message to ${room ?? "the lead"}`, placeholder: "Message · # task @ chat / skill",
        onInput: changed, onKeyDown: keydown, onKeyUp: () => setCaret(field.current.selectionStart), onClick: () => setCaret(field.current.selectionStart),
      }}
      send=${thinking ? "Queue" : "Send"} disabled=${busy || files.uploads.length > 0} onSend=${send} />`;
}

// When this device last left each project's screen, for "since you left".
const LEFT_KEY = "wsx-project-left";
const readLeft = () => readMap(LEFT_KEY);
const noteLeft = (project) => keepIn(LEFT_KEY, project, Date.now());
// Shorter absences are a glance away, not an absence.
const AWAY_MS = 60_000;
// ^ The word leads each group, so a phone shows what happened before any ids.
const SINCE_WORDS = [["landed", "Landed"], ["ready", "Ready"], ["failed", "Failed"], ["blocked", "Blocked"], ["conflict", "Conflicted"], ["revised", "Revised"], ["started", "Started"]];
// The line never cuts what happened: it wraps to two lines, and when a group's ids would need more
// it shows the first ones and "+N more" (docs/web-client-tasks.md "Since you left").
const SINCE_LINES = 2;

// "Since you left": what the task logs say happened while this device was away from the
// project, on opening it or on coming back to it. Nothing runs while away. It goes by itself
// once the newest reply that came while away has been on screen, or the owner sent a message.
// `reply` is the time of the newest message that is not the owner's.
function SinceLine({ project, reply, sent }) {
  const [since, setSince] = useState(null);
  useEffect(() => {
    const ask = () => {
      const left = readLeft()[project];
      if (left && Date.now() - left > AWAY_MS) {
        api(`api/tasks/${project}/since`, { query: { after: left } }).then((data) => setSince({ ...data, left }), () => {});
      }
    };
    const changed = () => (document.visibilityState === "hidden" ? noteLeft(project) : ask());
    ask();
    document.addEventListener("visibilitychange", changed);
    return () => {
      document.removeEventListener("visibilitychange", changed);
      noteLeft(project);
    };
  }, [project]);
  useEffect(() => { if (sent) setSince(null); }, [sent]);
  // ids shown per group: all, then fewer, at last only the count, until the text fits SINCE_LINES
  // lines. The cap belongs to one answer (`for`), so a new answer starts with all ids.
  const [fit, setFit] = useState({ for: null, cap: null });
  const cap = fit.for === since ? fit.cap : null;
  const box = useRef(null);
  const width = useRef(0);
  useLayoutEffect(() => {
    const text = box.current?.querySelector("p");
    if (!text) return;
    const most = Math.max(0, ...Object.values(since.tasks).map((ids) => ids.length));
    const fits = text.scrollHeight <= SINCE_LINES * parseFloat(getComputedStyle(text).lineHeight) + 1;
    if (!fits && (cap ?? most) > 0) setFit({ for: since, cap: (cap ?? most) - 1 });
  }, [since, cap]);
  useLayoutEffect(() => {
    if (!box.current) return undefined;
    const watch = new ResizeObserver(([one]) => {
      const next = Math.round(one.contentRect.width);
      if (width.current && next !== width.current) setFit({ for: null, cap: null });
      width.current = next;
    });
    watch.observe(box.current);
    return () => watch.disconnect();
  }, [!since]);
  const left = since?.left;
  useEffect(() => {
    if (!left || !reply || reply <= left) return undefined;
    // ^ Bubbles of one entry share a time: the newest is the last of them.
    const bubble = [...document.querySelectorAll(`.log .bubble[data-side="in"][data-at="${reply}"]`)].at(-1);
    if (!bubble) return undefined;
    const watch = new IntersectionObserver((seen) => { if (seen.some((one) => one.isIntersecting)) setSince(null); }, { root: bubble.closest(".log") });
    watch.observe(bubble);
    return () => watch.disconnect();
  }, [left, reply]);
  if (!since) return null;
  const parts = SINCE_WORDS.filter(([key]) => since.tasks[key]?.length).map(([key, words]) => html`
    <span key=${key}>${words} ${cap === 0 ? since.tasks[key].length : html`${since.tasks[key].slice(0, cap ?? undefined).map((id) => html`<a href=${taskLink(project, id)}>#${id}</a> `)}${cap && since.tasks[key].length > cap ? html`<span class="since-more">+${since.tasks[key].length - cap} more</span>` : ""}`}</span>`);
  if (since.replies) parts.push(html`<span key="replies">${plural(since.replies, "reply", "replies")}</span>`);
  if (!parts.length) return null;
  return html`
    <div class="since" role="status" ref=${box}>
      <p>${parts.map((part, index) => html`${index ? " · " : ""}${part}`)}</p>
      <button class="icon-button" type="button" title="Dismiss" aria-label="Dismiss" onClick=${() => setSince(null)}><${Icon} name="fail" /></button>
    </div>`;
}

// The project's one shell in its main checkout, the one the TUI's `S` opens: the live one,
// else a new one (docs/web-client-tasks.md "Project screen"). Nothing when the site gives no terminal.
function ProjectShell({ project }) {
  const [busy, setBusy] = useState(false);
  if (!shows("terminal") || !can("session_start") || !can("terminal_input")) return null;
  const open = async () => {
    setBusy(true);
    try {
      const { session_id } = await api(`api/projects/${project.id}/shell`, { method: "POST" });
      location.hash = `#/s/${session_id}/terminal`;
    } catch (failure) {
      toast(failure.message, { failure: true });
    }
    setBusy(false);
  };
  return html`<button class="icon-button project-shell" type="button" disabled=${busy} onClick=${open}
    aria-label="Shell" title="Shell"><${Icon} name="terminal" /></button>`;
}

// The top row's ⋯: the project's sessions, usage, media and files, and the rename of its first
// chat and its agent; the header's tools (find, overview, panels, shell) stay icons at every width.
function More({ project, manager, onRename }) {
  const files = shows("files") && can("files_read");
  return html`
    <${MoreMenu}>
      <a role="menuitem" href=${`#/p/${project.id}/sessions`}>Sessions</a>
      <a role="menuitem" href=${sheetHash(project.id, "usage")}>Usage</a>
      <a role="menuitem" href=${sheetHash(project.id, "media")}>Media</a>
      ${files && html`<a role="menuitem" href=${`#/p/${project.id}/files`}>Files</a>`}
      ${can("task_act") && manager?.id && html`<button type="button" role="menuitem" onClick=${onRename}>Rename chat and lead</button>`}
    </${MoreMenu}>`;
}

// ^ A chat's ⋯ menu: the owner renames it and its agent (the names Home and the room show; its id,
// its links and `say --to` stay) and closes it (docs/tasks.md "Chats", `chats::close`), after one confirm, and the
// page goes to Home, where its row is gone.
function ChatMore({ project, chat, shown, onRename }) {
  const close = async () => {
    const sure = await confirmDialog({ title: `Close ${shown}?`, text: "Its log and notes stay; New chat with the same name opens it again.", confirm: "Close chat" });
    if (!sure) return;
    try {
      await api(`api/tasks/${project}/chats/${encodeURIComponent(chat)}/close`, { method: "POST" });
      leaveFor("#/");
    } catch (failure) {
      toast(failure.message, { failure: true });
    }
  };
  return html`
    <${MoreMenu}>
      <button type="button" role="menuitem" onClick=${onRename}>Rename chat and lead</button>
      <button type="button" role="menuitem" onClick=${close}>Close chat</button>
    </${MoreMenu}>`;
}

// ^ The rename sheet, over the chat as the Usage sheet is: the names are posted to
// api/tasks/<project>/chats/<chat>/rename; the server says why it refuses one. The agent's name
// goes only when changed: a picked word that is saved as it reads stays picked. `value` is the
// owner's name for the chat, empty for none; `fallback` what it reads then (its id, or the project
// for a project's first chat). The fields take
// `defaultValue`, so a render under the open sheet (the chat is live) keeps what was typed; the
// sheet opens only with the chat read, so the names are there when the caret goes after them.
function RenameSheet({ project, chat, value, fallback, lead = "", onDone, onClose }) {
  const field = useRef();
  const named = useRef();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const title = "Rename chat and lead";
  const submit = async (event) => {
    event.preventDefault();
    setBusy(true);
    setError("");
    try {
      await api(`api/tasks/${project}/chats/${encodeURIComponent(chat)}/rename`, { method: "POST", json: { title: field.current.value, lead: named.current.value.trim() === lead ? undefined : named.current.value } });
    } catch (failure) {
      setError(failure.message);
      setBusy(false);
      return;
    }
    onClose();
    loadTasks(project);
    onDone();
  };
  return html`
    <${Sheet} label=${title} fit onClose=${onClose}>
      ${(grip) => html`
        <${SheetPage} grip=${grip} onClose=${onClose} bar=${html`<span class="bar-label">${title}</span>`}>
          <form class="task-body rename" onSubmit=${submit} noValidate>
            <label class="field">Name
              <input class="input" type="text" name="title" ref=${field} defaultValue=${value} autofocus placeholder=${fallback} maxlength="40" autocomplete="off" enterkeyhint="done" />
              <span class="field-note">Links keep the id ${chat}</span>
            </label>
            <label class="field">Lead's name
              <input class="input" type="text" name="lead" ref=${named} defaultValue=${lead} maxlength="24" autocomplete="off" enterkeyhint="done" />
              <span class="field-note">Empty: the word it was given</span>
            </label>
            <p class="error" role="alert">${error}</p>
            <div class="actions sheet-actions">
              <button class="button button-primary" type="submit" disabled=${busy}>Save</button>
            </div>
          </form>
        </${SheetPage}>`}
    </${Sheet}>`;
}

// A task or the project overview over the chat, about 85% of the height (a `fit` sheet only as
// high as its content): Back, Escape, a tap
// beside it or a swipe down on its top closes it, and the chat under it keeps its scroll and
// its draft. A fit sheet's top follows its height, so it opens once its content calls `ready`:
// rows that came after the slide would lift it again. Its first read gives up after a while
// (api.js), so `ready` always comes.
// `side`: on a wide screen it opens beside the chat, which stays usable (a thread), not over it.
function Sheet({ label, fit = false, side = false, onClose, children }) {
  const dialog = useRef();
  const [ready, setReady] = useState(!fit);
  const wide = useWide();
  const beside = side && wide;
  useEffect(() => {
    if (ready && !dialog.current.open) beside ? dialog.current.show() : dialog.current.showModal();
  }, [ready]);
  useEffect(() => {
    const node = dialog.current;
    return () => { if (node.open) node.close(); };
  }, []);
  const cancel = (event) => { event.preventDefault(); onClose(); };
  // ^ A dialog beside the chat is not modal and gets no cancel: Escape from inside it closes it.
  useKey(beside, (event) => {
    if (event.key === "Escape" && !event.defaultPrevented && event.target.closest?.("dialog") === dialog.current) cancel(event);
  });
  const backdrop = (event) => { if (event.target === dialog.current) onClose(); };
  // ^ A drag down on the sheet's top or its bar moves it with the finger; past 80 px it closes.
  const drag = {
    move: (dy) => { dialog.current.style.translate = `0 ${Math.max(0, dy)}px`; },
    end: (dy) => {
      dialog.current.style.translate = "";
      if (dy > 80) onClose();
    },
  };
  const top = useGesture({ drag });
  return html`
    <dialog class="task-sheet" data-fit=${fit || undefined} data-side=${beside || undefined} ref=${dialog} aria-label=${label} onCancel=${cancel} onClick=${backdrop}>
      <div class="task-sheet-top" ref=${top}>
        <span class="sheet-grip" aria-hidden="true"></span>
      </div>
      ${children({ drag, ready: () => setReady(true) })}
    </dialog>`;
}

// ^ The sheets over the chat, by the route's `sheet` (store.js parseRoute): the page, its label, `fit` (only
// as high as its content) and `refocus` (closing it gives the composer the focus). A page takes the
// props `project`, `task`, `item`, `onClose`, `onMention`, `onReply` and `grip`, and uses the ones it needs.
const SHEETS = {
  task: { Page: TaskPage, label: "Task", refocus: true },
  overview: { Page: ProjectOverview, label: "Overview", refocus: true },
  checks: { Page: ChecksPage, label: "To check", fit: true, refocus: true },
  usage: { Page: UsagePage, label: "Usage", fit: true },
  panels: { Page: PanelsPage, label: "Panels", fit: true },
  media: { Page: MediaPage, label: "Media" },
  thread: { Page: ThreadPage, label: "Thread", side: true },
};

// ^ The conversation of a manager (or another chat) as the rows the page holds. A read asks after the
// last entry it has; one read at a time, one more after a change during it. `search` is the one
// record of what the rows were read for: `words` and `around` are what is asked, `read` and
// `readAround` what the shown rows hold. A find's words read the conversation from the oldest entry
// that shows them, not only its newest 400 entries, and those rows stay after the find closes
// (docs/web-client-chat.md "Find"). `around` is the message a tap on a quote opened the chat at
// (docs/web-client-chat.md "Replies"): the rows are a snapshot of that part, no later read adds to
// them, until `back` reads the newest part.
function useManagerLog(id, room) {
  const [chat, setChat] = useState(null);
  const [failure, setFailure] = useState("");
  const [finding, setFinding] = useState(false);
  const [, renew] = useState(0);
  const shown = useRef([]);
  const cut = useRef(false);
  const search = useRef({ words: "", read: "", around: null, readAround: null });
  const aim = (change) => { Object.assign(search.current, change); renew((count) => count + 1); };
  const load = useCoalescedLoad(async (current) => {
    const { words, around: at } = search.current;
    const fresh = words !== search.current.read || at !== search.current.readAround;
    if (at != null && !fresh) return;
    // ^ A queued row is read again until a turn takes it: the read starts after the newest row
    // before the oldest queued one, and the later rows it brings join by their keys.
    const taken = shown.current.filter((entry) => !entry.queued);
    const oldest = Math.min(...shown.current.filter((entry) => entry.queued).map((entry) => entry.id));
    const last = fresh ? null : taken.findLast((entry) => entry.id != null && entry.id < oldest)?.id;
    const next = await api(`api/tasks/${id}/chat`, { query: { ...(last != null && { after: last }), ...(fresh && words && { find: words }), ...(fresh && !words && at != null && { around: at }), ...(room && { chat: room }) } });
    if (!current()) return;
    if (fresh) {
      search.current.read = words;
      search.current.readAround = at;
      cut.current = Boolean(next.skipped);
      if (at != null && !words && !next.rows.some((row) => row.id === at)) {
        // ^ The log no longer has it: the newest part shows.
        aim({ around: null, readAround: null });
        toast("That message is no longer in the conversation.");
      }
      shown.current = next.rows;
      setChat(next);
      setFailure("");
      return;
    }
    // ^ A rotation, a stop or a limit has no id, so every read after the last id returns it
    // again until the next message: a row joins once, by its key, with the newest read's words
    // (a run of stops grows its count).
    const again = new Map(next.rows.map((row) => [row.key, row]));
    // ^ A task has one line, the newest read's: a thread's root is keyed by its task.
    const retold = new Set(next.rows.filter((row) => row.kind === "line" && row.task != null).map((row) => row.task));
    const kept = shown.current.filter((row) => !row.queued && (again.has(row.key) || row.kind !== "line" || !retold.has(row.task))).map((row) => again.get(row.key) ?? row);
    const keys = new Set(kept.map((row) => row.key));
    const joined = [...kept, ...next.rows.filter((row) => !keys.has(row.key))];
    if (search.current.read) shown.current = joined;
    else {
      if (next.skipped || joined.length > 400) cut.current = true;
      shown.current = joined.slice(-400);
    }
    setChat({ ...next, rows: shown.current });
    setFailure("");
  }, (error) => setFailure(error.message), [id]);
  useEventLoad("manager", load, (detail) => detail.project == null
    || (detail.project === id && (!room || detail.chat === room)), [id]);
  // ^ A tap on a quote whose message is not among the rows (`Quote`, reply.js) reads the chat
  // around it; `back` reads the newest part.
  const jump = (message) => {
    setFinding(false);
    aim({ words: "", around: message });
    load();
  };
  const jumping = useRef(null);
  jumping.current = jump;
  useEffect(() => {
    const on = (event) => jumping.current(event.detail);
    addEventListener("quote-jump", on);
    return () => removeEventListener("quote-jump", on);
  }, []);
  const back = () => {
    aim({ around: null });
    load();
  };
  // ^ A thread's read mark is no entry a read after an id brings, so its root loses the mark here;
  // the next read brings the Threads list without it.
  const seen = (key) => {
    shown.current = shown.current.map((row) => row.key === key ? { ...row, unread: false } : row);
    setChat((now) => now && { ...now, rows: shown.current });
    load();
  };
  // ^ The find's words, as typed: the chat reads again for them.
  const findWords = (words) => {
    search.current.words = words.trim();
    if (search.current.words !== search.current.read) load();
  };
  const { around, readAround, words, read } = search.current;
  return { reread: load, seen, chat, failure, around, aroundRead: around != null && readAround === around, finding, setFinding, cut: cut.current, loading: words !== read, jump, back, findWords };
}

// ^ A read rebuilds every row from the entries it keeps: a row whose fields are the ones it was
// drawn with gives back the same node, which Preact does not render again (docs/web-client-chat.md
// "Long chats"). `context` is what every row reads besides its own fields: a new one starts the
// rows over. Rows that arrive after the first read slide in (`isNew`); the ones of the first read
// and the rows `own` names (the message this device just sent) do not. Returns `show(row)`.
function useRowNodes(rows, { ready, place, own, context, draw }) {
  const known = useRef(null);
  const fresh = useRef(new Set());
  const drawn = useRef(null);
  if (ready) {
    // ^ Another place is a first read: none of its rows slide in.
    if (known.current?.place !== place) {
      known.current = new Set(rows.map((row) => row.key));
      known.current.place = place;
      fresh.current = new Set();
    }
    for (const row of rows) {
      if (known.current.has(row.key)) continue;
      known.current.add(row.key);
      if (!own(row)) fresh.current.add(row.key);
    }
  }
  if (drawn.current?.context !== context || drawn.current.rows.size > rows.length + 200) drawn.current = { context, rows: new Map() };
  return (row) => {
    const isNew = fresh.current.has(row.key);
    const kept = drawn.current.rows.get(row.key);
    if (kept && kept.isNew === isNew && sameFields(kept.row, row)) return kept.node;
    const node = draw(row, isNew);
    drawn.current.rows.set(row.key, { row, isNew, node });
    return node;
  };
}

// The overview a screen shows: the project's own, or a chat's (`api/tasks/<project>?chat=`,
// what that chat owns); the chat's is read again when the project's changes, which a change of
// what any chat owns publishes (wsx-web `watch_overview`).
function useOverview(id, room) {
  const project = useStore().tasks[id];
  const [own, setOwn] = useState(null);
  useEffect(() => {
    if (!room) return undefined;
    let live = true;
    api(`api/tasks/${id}`, { query: { chat: room } }).then((value) => { if (live) setOwn({ room, value }); }, () => {});
    return () => { live = false; };
  }, [id, room, project]);
  return room ? (own?.room === room ? own.value : null) : project;
}

// The project screen with task_view: the manager chat as messages, what is open in the
// reservoir, and with a task or the page in the route its sheet over the chat. With `chat`, another
// chat (#/p/<project>/c/<chat>): the same bubbles without the manager's reservoir, and with its own
// approvals and To check items (docs/web-client-tasks.md "Chats").
export function Manager({ project: id, sheet = null, task = null, item = null, chat: room = null }) {
  const store = useStore();
  const project = store.projects.find((candidate) => candidate.id === id);
  const overview = useOverview(id, room);
  const { reread, seen, chat, failure, around, aroundRead, finding, setFinding, cut, loading, jump, back, findWords } = useManagerLog(id, room);
  // ^ The To check items, each a bubble at the time it was added; read again when the open
  // count changes (a new item, a pass or a fail).
  const [checkItems, setCheckItems] = useState(null);
  // ^ Another chat's rows change when an item comes or goes, as its overview's count does.
  const toCheck = overview?.to_check;
  const roomRows = room ? chat?.rows?.length : null;
  // ^ A reply to a decided item is its note: read again when one more reply names an item.
  const noted = chat?.rows?.filter((row) => row.quoted_check).map((row) => row.id).join();
  // ^ Read once the chat is in: `noted` is unknown before it, and a read at the mount followed by
  // another when the chat arrives asked twice for one list (docs/design/scenario-flakes.md).
  const chatIn = Boolean(chat);
  useEffect(() => {
    if (!chatIn) return undefined;
    let live = true;
    api(`api/tasks/${id}/checks`, { query: room && { chat: room } }).then((value) => { if (live) setCheckItems(value.items); }, () => { if (live) setCheckItems((now) => now ?? []); });
    return () => { live = false; };
  }, [id, room, toCheck, roomRows, noted, chatIn]);
  const ready = Boolean(chat) && checkItems !== null;
  const [sent, setSent] = useState(null);
  const [renaming, setRenaming] = useState(false);
  const place = [`project-${id}`, room && `c-${room}`].filter(Boolean).join("-");
  const { log, node: logNode, away, unread, since, scrolled, toEnd, reveal } = useFollowEnd(place, ready);
  const field = useRef();
  const threadField = useRef();
  const wide = useWide();
  // ^ Reply on a message or a To check item opens its thread with the composer in it: a thread's root
  // is the message, or the thread it is already in (docs/design/task-threads.md); the main composer
  // writes new messages only.
  // ^ A To check item's Reply keeps the item (`aimed`): the words sent in the thread close it as
  // replied (`> check <id>`, wsx-core `checks::item_reply`), whatever the thread's newest row is.
  const focusThread = useRef(false);
  const [aimed, setAimed] = useState(null);
  const rootOf = (key) => everything.find((row) => row.key === key)?.thread ?? key;
  const replyTo = (line, id, key) => {
    const row = everything.find((row) => row.key === key || (row.kind === "check" && row.item.id === id));
    const target = row ? row.thread ?? row.key : key ?? `check-${id}`;
    setAimed(/^c\d+$/.test(id) ? { thread: target, line, check: id } : null);
    // ^ The thread is open already: the route does not change, so the focus goes there at once.
    if (sheet === "thread" && rootOf(item) === target) {
      threadField.current?.focus();
      return;
    }
    focusThread.current = true;
    openThread(target);
  };
  const [logRef, menu] = useReply(replyTo, log);
  // ^ A task's Answer: the composer takes the mention as typed text, so its own input handler
  // keeps the draft (docs/web-client-tasks.md "Project screen").
  const mention = (n, words = "") => {
    const node = field.current;
    const [mentioned, at] = withMention(node.value, n);
    const text = mentioned.slice(0, at) + words + mentioned.slice(at);
    const caret = at + words.length;
    node.focus({ preventScroll: true });
    node.value = text;
    node.setSelectionRange(caret, caret);
    node.dispatchEvent(new Event("input", { bubbles: true }));
  };
  useEffect(() => { if (!overview) loadTasks(id, { missing: true }); }, [id]);
  const newest = () => { toEnd(); back(); };
  // ^ A message of the rows shows in the middle, marked; false when the rows do not hold it.
  const showRow = (messageId) => {
    const node = logNode.current?.querySelector(`[data-id="${messageId}"]`);
    if (!node) return false;
    reveal(node);
    markFound(node);
    return true;
  };
  // ^ The quoted message shows once its part is read.
  useLayoutEffect(() => {
    if (aroundRead) showRow(around);
  }, [around, chat]);
  // Closing the sheet gives the focus back to the composer, in the same commit: after a paint
  // it took the focus from a button tapped in the meantime (a reservoir row's Land).
  const over = SHEETS[sheet];
  // ^ The thread a Reply opened has its composer focused, once the sheet has drawn it.
  useEffect(() => {
    if (sheet !== "thread" || !focusThread.current) return;
    focusThread.current = false;
    threadField.current?.focus();
  }, [sheet, item]);
  useEffect(() => { if (sheet !== "thread") setAimed(null); }, [sheet]);
  const refocus = Boolean(over?.refocus);
  const refocusWas = useRef(refocus);
  useLayoutEffect(() => {
    if (refocusWas.current && !refocus) field.current?.focus({ preventScroll: true });
    refocusWas.current = refocus;
  }, [refocus]);

  // ^ What waits for the owner, one row a thread (docs/web-client-tasks.md "Project screen").
  const waitingForYou = overview?.for_you ?? [];
  const [routineList, setRoutineList] = useRoutines(id, !room && chatIn, chat?.rows?.at(-1)?.key);
  // ^ A chat's Threads list is the server's (wsx-core `thread::listed`), whole in every read.
  const threadRows = chat?.threads ?? [];
  // ^ Opening a thread with a reply not read yet reads it (`wsx chat read-thread`).
  const opened = sheet === "thread" ? (chat?.rows ?? []).find((row) => row.key === item)?.thread ?? item : null;
  const unreadOpened = opened && (chat?.rows ?? []).some((row) => row.key === opened && row.unread);
  useEffect(() => {
    if (unreadOpened) api(`api/tasks/${id}/threads/${opened}/read`, { method: "POST", json: { ...(room && { chat: room }) } }).then(() => seen(opened), () => {});
  }, [unreadOpened, opened]);
  // ^ A task that stops waiting may say nothing in the chat: its row goes with the next read.
  const asked = (overview?.for_you ?? []).map((need) => need.line).join();
  useEffect(() => { if (!room && chat) reread(); }, [asked]);
  const counts = { ...trayCounts(overview, routineList?.counts), threads: threadRows.length, threadsAsk: threadRows.some((row) => row.thread_state === "your_turn") };
  const chatName = room ?? overview?.main_chat;
  const [tray, toggleTray, setTray] = useTray(counts);
  const [look, setLook] = useState(null);
  const showNeed = (approval) => { setTray("you"); setLook(approval); };

  if (!project) {
    return html`
      <div class="page">
        <header class="bar"><${Back} fallback="#/" /></header>
        <p class="empty">${!store.daemon ? "wsx is not running on the host." : store.loaded ? "This project is not available." : "Loading…"}</p>
      </div>`;
  }
  // ^ A message the held manager has not taken waits in the queue above the composer, as a
  // session's does; it joins the conversation once a turn takes it (wsx-core `waiting_ids`).
  const all = chat?.rows ?? [];
  const entries = all.filter((row) => !row.queued);
  const waiting = all.filter((row) => row.queued);
  const items = room ? chat?.approvals ?? [] : overview?.approvals ?? [];
  const words = withChips(id);
  // ^ Another chat holds its own log only: the project's resolutions are the manager's (docs/tasks.md "Chats").
  // ^ The main chat leaves out the rows of threads (threads.js); a thread's sheet draws them.
  const everything = ready ? conversation(entries, room ? [] : overview?.resolutions ?? [], items, checkItems, chat?.asks ?? [], chat?.marks ?? []) : [];
  // The sent message shows until the log has it: one sent in a thread among that thread's rows.
  const pending = sent && !all.some((row) => row.kind === "message" && row.id === sent.id);
  if (pending && sent.thread) {
    const root = everything.find((row) => row.key === sent.thread)?.thread ?? sent.thread;
    everything.push({ kind: "message", key: "sending", author: "owner", name: "You", at: Date.now(), thread: root, pending: true, ...quoteSplit(sent.text) });
  }
  const { main: rows, bars } = threadsOf(everything);
  const openThread = (key) => { location.hash = sheetHash(id, "thread", key); };
  if (pending && !sent.thread) {
    const last = rows.at(-1);
    const grouped = last?.kind === "message" && last.author === "owner";
    if (grouped) last.last = false;
    rows.push({ kind: "message", key: "sending", author: "owner", name: "You", at: Date.now(), first: !grouped, last: true, pending: true, ...quoteSplit(sent.text) });
  }
  const firstNew = since == null ? null : rows.find((row) => row.kind === "message" && row.author !== "owner" && !row.pending && row.at > since);
  const [recent, earlier] = useRecent(place, rows, firstNew, { all: finding || around != null, away });
  const find = () => setFinding(!finding);
  // ^ A phone keeps back, the name and ⋯ in the top row; ⋯ holds the other tools (the Screens board).
  // ^ A question's label: its reply is among the rows and shows marked, else the chat reads
  // around it as a quote jump does (`jump`, a log without it says so in a toast).
  // A line inside a closed fold opens it (`wanted`, read by `Fold`).
  const [wanted, setWanted] = useState(null);
  const goToReply = (replyId) => {
    setWanted(replyId);
    if (!showRow(replyId) && !all.some((row) => row.id === replyId)) jump(replyId);
  };
  useLayoutEffect(() => {
    if (wanted != null && (showRow(wanted) || (aroundRead && around === wanted))) setWanted(null);
  }, [wanted, chat, aroundRead]);
  // ^ The typing bubble leaves in the commit that brings the reply: a bubble that stayed to fade
  // out would move the reply down when it went.
  const typing = Boolean(chat?.busy);
  // ^ The chat's agent, the lead (`manager.name`), is not the chat (`manager.shown`).
  const names = { lead: chat?.manager.name };
  const stopped = chat && !chat.running && entries.at(-1)?.danger;
  // ^ The manager's state only when it matters: typing or stopped (docs/web-client-tasks.md "Project screen").
  const managerWord = typing ? "typing" : stopped ? "stopped" : "";
  // ^ `inThread`: drawn in a thread's sheet, where a root has no bar. A waiting task's row has one
  // once its thread holds more than the ask and its To check items, as the TUI's (`thread_bars`).
  const draw = (row, isNew, inThread = false) => {
    const link = !inThread && html`<${ThreadLink} row=${row} bar=${bars.get(row.key)} onOpen=${openThread} />`;
    return row.kind === "message" ? html`<${Bubble} key=${row.key} project=${id} row=${row} words=${words} fresh=${isNew} onNeed=${room ? null : showNeed} link=${link} />`
    : row.kind === "line" ? html`<${StatusLine} key=${row.key} project=${id} row=${row} fresh=${isNew} />`
    : row.kind === "quiet" ? html`<${QuietReply} key=${row.key} project=${id} row=${row} words=${words} fresh=${isNew} link=${link} />`
    : row.kind === "talk" ? html`<${TalkLine} key=${row.key} project=${id} row=${row} words=${words} all=${finding} />`
    : row.kind === "fold" ? html`<${Fold} key=${row.key} project=${id} row=${row} render=${show} all=${finding} want=${wanted} />`
    : row.kind === "check" ? html`<${CheckBubble} key=${row.key} project=${id} row=${row} names=${names} fresh=${isNew} onReply=${replyTo} link=${link} />`
    : row.kind === "need" ? (inThread ? null : [html`<${NeedLine} key=${row.key} row=${row} fresh=${isNew} onOpen=${openThread} />`, !/^(ask|check)-/.test(bars.get(row.key)?.newest.key) && link])
    : row.kind === "ask" ? html`<${AskBubble} key=${row.key} project=${id} row=${row} words=${words} fresh=${isNew}>
        <${AskActions} project=${id} room=${room} need=${row.turn} onFail=${() => threadField.current?.focus()} /></${AskBubble}>`
    : html`<${Note} key=${row.key} row=${row} />`;
  };
  // ^ What the rows read besides their own fields: a new day (a row's time says its day once it is
  // not today's, lib.js `clock`) and the project names (what `<project> #n` reads, `withChips`).
  const context = `${id} ${finding} ${wanted} ${names.lead} ${store.projects.map((other) => `${other.id}:${other.name}`)} ${new Date().toDateString()}`;
  const show = useRowNodes(rows, { ready, place, own: (row) => (sent && row.id === sent.id) || row.key === "sending", context, draw });
  // ^ A sheet closes to the chat drawn under it: Back only when the entry before is this chat
  // or another of its sheets. A thread opened from For you or Home closed to that screen, so
  // closing it took the chat away too (2026-12-09); Back from the chat still returns there.
  const here = chatName ? chatHash(chatName) : `#/p/${id}`;
  const leave = () => (backTarget("").startsWith(`${here}/`) ? goBack(here) : leaveFor(here));
  // ^ A sheet's Answer goes to this window, also when another screen is under the sheet.
  const answer = (n, words) => { mention(n, words); leaveFor(here); };
  const shown = chat?.manager.shown ?? room;
  const header = html`
    <header class="bar">
      <${Back} fallback=${room ? `#/p/${id}` : "#/"} />
      <div class="bar-title">
        <span class="bar-label">${room ? shown : project.name}</span>${chat?.manager.private ? html`<${PrivateMark} />` : null}
        ${chat && html`<span class="bar-projects">${[room && chat.manager.projects?.join(", "), `${chat.manager.name} (lead)`].filter(Boolean).join(" · ")}</span>`}
        ${!managerWord && chat?.manager.agent && html`<span class="bar-model" title="Model">${agentWords(chat.manager.agent)}</span>`}
        ${managerWord && html`<span class="bar-state" key=${managerWord} data-tone=${typing ? "working" : "danger"}>${typing
          ? html`<span class="typing-dots"><span class="visually-hidden">typing</span><${Dots} /></span>`
          : managerWord}</span>`}
      </div>
      <div class="bar-tools">
        <${FindButton} open=${finding} onClick=${find} />
        ${!room && html`
          <a class="icon-button" href=${sheetHash(id, "page")} aria-label="Overview" title="Overview"><${Icon} name="overview" /></a>
          <${PanelsButton} project=${id} />
          <${ProjectShell} project=${project} />
          <${More} project=${project} manager=${chat?.manager} onRename=${() => setRenaming(true)} />`}
        ${room && can("task_act") && html`<${ChatMore} project=${id} chat=${room} shown=${shown} onRename=${() => setRenaming(true)} />`}
      </div>
    </header>`;
  // ^ The header sits at the bottom, above the composer, when this device chose it (settings.js).
  const low = store.bar === "bottom";
  // ^ The open list is the top of the composer's card; a device that cannot act shows it over the pills.
  const reservoir = html`<${Reservoir} project=${id} open=${tray} onClose=${() => toggleTray(tray)} look=${look} onLooked=${() => setLook(null)} items=${waitingForYou} tasks=${overview?.tasks ?? []} waiting=${overview?.waiting ?? []} threads=${threadRows} onThread=${(key) => { setTray(null); openThread(key); }} routines=${routineList ?? { routines: [] }} onRoutines=${setRoutineList} onReply=${(line, of) => openThread(of)} onShow=${openThread} onRun=${goToReply} onOpenList=${setTray} />`;
  return html`
    <div class="page manager" data-beside=${(wide && sheet === "thread") || undefined}>
      ${!low && header}
      <div class="chat">
        ${finding && html`<${FindBar} log=${logNode} reveal=${reveal} loading=${loading} onQuery=${findWords} onClose=${() => setFinding(false)} />`}
        ${!room && html`<${SinceLine} project=${id} reply=${rows.findLast((row) => row.kind === "message" && row.author !== "owner")?.at} sent=${sent} />`}
        ${around != null && html`<p class="note around" role="status">Showing an earlier part of the conversation. <button class="link-action" type="button" onClick=${newest}>Back to newest</button></p>`}
        <div class="log-wrap">
          <div class="log" ref=${logRef} onScroll=${scrolled} role="log" aria-label=${`Conversation with ${room ?? "the lead"}`} tabindex="0">
            ${cut ? html`<p class="note">Older messages are not shown.</p>` : null}
            ${ready && !rows.length ? html`<p class="empty">${room
              ? `No messages yet. Ask ${room} about its work; it answers from the ledger.`
              : "No messages yet. Ask for a task or a status; the answer comes from the ledger."}</p>` : null}
            ${earlier}
            ${withNewLine(recent, firstNew, show)}
            ${typing && html`<${Typing} name=${names.lead} line=${chat?.activity} joined=${leadSpeaksLast(rows)} />`}
          </div>
          ${away && html`<${JumpButton} unread=${unread} onClick=${around != null ? newest : toEnd} />`}
        </div>
        ${failure && html`<p class="error chat-error" role="alert">${failure}</p>`}
        ${waiting.length > 0 && html`
          <ul class="queue" aria-label=${`Messages waiting for ${room ?? "the lead"}`}>
            ${waiting.map((row) => html`<li key=${row.key} class="queued" data-key=${row.key}><span class="queued-text">${row.text || `${row.attachments?.length ?? 0} files`}</span></li>`)}
          </ul>`}
        ${!can("task_act") && reservoir}
        ${low && header}
        ${!can("task_act") && html`<${Pills} counts=${counts} open=${tray} onToggle=${toggleTray} bar />`}
        ${can("task_act") && html`<${ManagerComposer} project=${id} room=${room} busy=${typing} field=${field}
          pills=${html`<${Pills} counts=${counts} open=${tray} onToggle=${toggleTray} />`} tray=${reservoir}
          onSent=${(message) => { toEnd(); setSent(message); back(); }} />`}
      </div>
      ${menu}
      ${renaming && chat && html`<${RenameSheet} project=${id} chat=${room ?? chat.manager.id} lead=${chat.manager.name}
        fallback=${room ?? project?.name} value=${shown === (room ?? project?.name) ? "" : shown} onDone=${reread} onClose=${() => setRenaming(false)} />`}
      ${over && html`
        <${Sheet} key=${`${sheet}${task ?? ""}`} label=${task != null ? `${over.label} #${task}` : over.label} fit=${over.fit} side=${over.side} onClose=${leave}>
          ${(grip) => html`<${over.Page} project=${id} task=${task} item=${item} onClose=${leave} onMention=${answer} onReply=${replyTo} grip=${grip} room=${room}
            rows=${everything} draw=${draw} composer=${sheet === "thread" && can("task_act") && html`<${ManagerComposer} project=${id} room=${room} thread=${item} busy=${typing}
              field=${threadField} reply=${aimed?.thread === rootOf(item) ? aimed : threadReply(everything, item)}
              onSent=${(message) => { setAimed(null); setSent({ ...message, thread: item }); }} />`} />`}
        </${Sheet}>`}
    </div>`;
}

// A rotation or a stop of the manager, said once.
const Note = ({ row }) => html`<p class="note" data-tone=${row.danger ? "danger" : null}>${row.text}</p>`;
