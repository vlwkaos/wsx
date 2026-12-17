// Manager mode on a project: the manager chat as messages with short task chips, what needs
// the owner and what runs in pills in the composer row that open lists over it, the `#` task picker, and a
// task's sheet over the chat (docs/web-client-tasks.md). Fixed actions
// go straight to wsx.
import { api, messageOf } from "./api.js";
import { ago, html, Icon, keepIn, Loading, readMap, useCoalescedLoad, useEffect, useFollowEnd, useLayoutEffect, useMemo, useNow, useRef, useState } from "./lib.js";
import { backTarget, can, chatHash, goBack, leaveFor, sheetHash, shows, stackUnder, touch, useEventLoad, useStore } from "./store.js";
import { Back, confirmDialog, MoreMenu, PrivateMark, SheetPage, toast, useWide } from "./ui.js";
import { pageRows, ThreadChips, ThreadLink, ThreadPage } from "./threads.js";
import { threadMark } from "./thread-mark.js";
import { ComposerBox, grow, JumpButton, Suggestions, useDraft, useListKeys, useRecent, withNewLine } from "./chat.js";
import { AskBubble, Bubble, DeployLine, Dot, leadSpeaksLast, LimitLine, managerState, NeedLine, Replying, StatusLine, TalkLine, Typing } from "./bubbles.js";
import { FindBar, FindButton } from "./find.js";
import { markFound, useReply } from "./reply.js";
import { useGesture, useKey } from "./interact.js";
import { copyAct, CopyCard, notApplied } from "./copy.js";
import { MediaPage } from "./media.js";
import { DeployNote, DeployPage } from "./deploy.js";
import { RoutineActions, routineAct, routineRow, useRoutines } from "./routines.js";
import { shownTrays, threadCounts, TRAYS, trayCounts, trayWords, useTray } from "./trays.js";
import { PanelsButton, PanelsPage } from "./panels.js";
import { loadTasks } from "./task-api.js";
import { rootKey } from "./thread-rows.js";
import { Approval, AskActions, asThread, useRowAction } from "./asks.js";
import { agentWords, readSkills, skillCuts, TaskTitle, withChips, WORDS, wordTone } from "./task-words.js";

// A count that ticks: it is a new element when it changes, which plays its entry.
const Tick = ({ value }) => html`<span class="tick" key=${value}>${value}</span>`;

const sameFields = (a, b) => {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((key) => a[key] === b[key]);
};

// Outcomes of actions, by `<project>/<item>`, kept across the cards' re-renders.
// One row of the Threads, Tasks and Routines lists, the same in each (docs/web-client-tasks.md
// "Project screen"): the label, then the task's number after it (small, muted, never cut) or,
// for a row without a task, an icon before it; the one line under it, with its glyph;
// the row's actions in a line of their own. The text opens `href`, or `onOpen` when it is a
// button. `nest` comes from the server's `flow.place` (a task in a chain).
function ListRow({ rowKey, task = null, icon, tone, glyph, label, time, context, href, onOpen, openLabel, actions, error, chips }) {
  const line = [context].flat().map((text, at) => text && html`<span class="row-context" key=${at}>${glyph && html`<span class="row-glyph" data-tone=${tone}><${Icon} name=${glyph} /></span>`}${text}</span>`);
  const title = task != null ? html`<${TaskTitle} title=${label} id=${task} />`
    : html`<span class="row-title"><span class="row-icon" data-tone=${tone}><${Icon} name=${icon} /></span><span class="row-label">${label}</span>${time && html`<span class="time row-time">${time}</span>`}</span>`;
  const body = html`${title}${line}`;
  return html`
    <li class="need" data-key=${rowKey}>
      <div class="row-link list-row">
        ${href ? html`<a class="row-main row-open" href=${href}>${body}</a>`
          : onOpen ? html`<button class="row-main row-open" type="button" aria-label=${openLabel} onClick=${onOpen}>${body}</button>`
          : html`<span class="row-main">${body}</span>`}
        ${actions && html`<span class="row-actions">${actions}</span>`}
      </div>
      ${chips}
      ${error && html`<p class="error need-error" role="alert">${error}</p>`}
    </li>`;
}

// The four lists over the composer and the pills that open them (docs/web-client-tasks.md
// "Project screen"); the trays and which list is open are in trays.js, as Home shows them.

// `bar`: a device that cannot act has no composer, so the pills stand in a bar of their own.
function Pills({ counts, open, onToggle, bar = false }) {
  const shown = shownTrays(counts);
  if (!shown.length) return null;
  return html`
    <div class=${bar ? "pills pill-bar" : "pills"} role="group" aria-label="Tasks, threads, routines">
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
  const [status, doAct] = useRowAction(`${project}/routine-${row.name}`);
  const { tone, message, context } = routineRow(row, now);
  const actions = can("task_act") && html`<${RoutineActions} row=${row} busy=${status.busy} onAct=${(verb) => doAct(async () => onList(await routineAct(project, row.name, verb)))} />`;
  return html`
    <${ListRow} rowKey=${`routine-${row.name}`} icon="routines" tone=${tone} label=${row.name} context=${context}
      onOpen=${message != null ? () => onRun(message) : null} openLabel=${`Show the message of ${row.name}'s last run`}
      actions=${actions} error=${status.error} />`;
}

// One thread in the Threads list: its mark (the state's icon and tone, `thread-mark.js`) and first
// words, the time of its newest message at the end of that line, and under it the state's word and
// what was said last in it (`last`, wsx-core `thread::set_life`).
const ThreadRow = ({ project, row, onThread, onTasks }) => {
  const title = (row.quote ?? row.text).split("\n")[0];
  const { icon, tone, word } = threadMark(row);
  const { last } = row;
  const chips = html`<${ThreadChips} project=${project} tasks=${row.tasks} onMore=${() => onTasks(row.key)} />`;
  return html`
    <${ListRow} rowKey=${row.key} icon=${icon} tone=${tone} label=${title} time=${ago(Date.now() - (last ?? row).unix_ms)} chips=${chips}
      onOpen=${() => onThread(row.key)} openLabel=${`Open the thread: ${title}`} context=${html`<span class="thread-line" data-unread=${row.unread ? "" : null}>
        ${row.unread && html`<span class="visually-hidden">Unread, </span>`}<span class="thread-word" data-tone=${tone}>${word}</span>
        ${last && html`<span class="thread-said">· ${last.who && `${last.who}: `}${last.line}</span>`}</span>`} />`;
};

// A thread's task in its own list: the title and number, the state under it; a tap opens the task's page.
const TaskItem = ({ task, onTask }) => html`
  <${ListRow} rowKey=${`task-${task.id}`} task=${task.id} label=${task.title} tone=${wordTone(task.word)}
    onOpen=${() => onTask(`task-${task.id}`)} openLabel=${`Open #${task.id}: ${task.title}`}
    context=${html`<span class="thread-word" data-tone=${wordTone(task.word)}>${WORDS[task.word] ?? task.word}</span>`} />`;

// The open list, pinned over the composer: Threads (the owner's turn first, then the rest by newest message,
// as the server orders them, and the past ones behind their line) or Routines. A routine's row
// moves the chat to its run. Inside a thread `scope` holds that thread's tasks (`row.tasks`): the Threads pill then
// opens them under the title "Tasks", and a row opens the task's page.
/** @param {{ scope?: import("../web-types/replies").TaskChip[] | null } & Record<string, any>} props */
function Reservoir({ project, open, threads, scope = null, routines, onRoutines, onRun, onThread, onTasks, onClose }) {
  const node = useRef();
  const [past, setPast] = useState(false);
  // ^ A focus inside the list would fall to the body when the list goes: it goes to the open pill.
  const close = () => {
    const pill = (node.current?.closest(".composer") ?? document).querySelector(`.pill[data-kind=${open}]`);
    if (node.current?.contains(document.activeElement) && pill instanceof HTMLElement) pill.focus({ preventScroll: true });
    onClose();
  };
  const now = useNow(open === "routines");
  // ^ Escape closes the list from inside it, from the pills or from the page body (a text field keeps
  // its own Escape). The focus goes to the pill, never to a text field: that opens a phone's keyboard.
  useKey(Boolean(open), (event) => {
    const at = event.target;
    if (event.key !== "Escape" || event.defaultPrevented || !(at === document.body || at.closest?.(".reservoir, .pills"))) return;
    event.preventDefault();
    close();
  });
  if (!open) return null;
  const label = scope && open === "threads" ? "Tasks" : TRAYS.find((tray) => tray.key === open)?.label ?? "";
  const listed = threads.filter((row) => row.life !== "past");
  const older = threads.filter((row) => row.life === "past");
  const rows = (list) => list.map((row) => html`<${ThreadRow} key=${row.key} project=${project} row=${row} onThread=${onThread} onTasks=${onTasks} />`);
  return html`
    <section class="reservoir" ref=${node} aria-label=${label}>
      <div class="reservoir-reveal" key=${open}>
        <div class="reservoir-body" id="reservoir-list">
          <div class="reservoir-head">
            <span class="reservoir-title">${label}</span>
            <button class="icon-button reservoir-close" type="button" aria-label=${`Close ${label}`} title=${`Close ${label}`} onClick=${close}><${Icon} name="down" /></button>
          </div>
          <div class="reservoir-scroll">
            ${open === "threads" && scope ? html`
              <ul class="reservoir-list" aria-label="Tasks">
                ${scope.map((task) => html`<${TaskItem} key=${task.id} task=${task} onTask=${onThread} />`)}
              </ul>` : null}
            ${open === "threads" && !scope ? html`
              <ul class="reservoir-list" aria-label="Threads">
                ${rows(listed)}
                ${older.length > 0 && html`
                  <li class="reservoir-past"><button class="link-action" type="button" aria-expanded=${past} onClick=${() => setPast(!past)}>Past threads · ${older.length}</button></li>`}
                ${past ? rows(older) : null}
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

// The other chats, read once per chat while the page is open.
const mentionLists = new Map();
function loadMentions(project, room) {
  const key = `${project}/${room ?? ""}`;
  if (!mentionLists.has(key)) {
    mentionLists.set(key, api(`api/tasks/${project}/mentions`, { query: room ? { chat: room } : {} }).catch((failure) => {
      mentionLists.delete(key);
      throw failure;
    }));
  }
  return mentionLists.get(key);
}

const LIST_LABELS = { "#": "Tasks", "@": "Chats", "/": "Skills" };
const emptyNote = (mark, tasks, mentions, skills, failed, retry) => mark === "#" ? (tasks.length ? "No task matches that." : "This project has no task yet.")
  : failed ? html`<span class="slash-failed" role="alert">${failed}</span>
    <button class="link-action" type="button" data-keep-focus onClick=${retry}>Retry</button>`
  : mark === "@" ? (!mentions ? "Loading…" : mentions.chats.length ? "No chat matches that." : "There is no other chat.")
  : !skills ? "Loading…"
  : (skills.length ? "No skill matches that." : "You have no skills to lend the agents.");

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

/** @param {{ reply?: { line: string, quote: number } | null } & Record<string, any>} props */
function ManagerComposer({ project, room, thread = null, reply = null, onUnquote, onSent, field, pills, tray }) {
  const store = useStore();
  // ^ Another chat's draft is its own, and so is a thread's (`thread`: its root's key; `reply`: what
  // the owner tapped Reply on, shown over the field until sent or removed).
  const draft = [project, room, thread].filter(Boolean).join("/");
  const [text, setText] = useState(() => readMap(DRAFTS_KEY)[draft] ?? "");
  const [caret, setCaret] = useState(0);
  const { active, setActive, shut, keys } = useListKeys(text);
  const [busy, setBusy] = useState(false);
  // ^ Files to send with the next message; they are lost on leaving the project.
  /** @type {{ attachments: import("../web-types/replies").Attachment[], uploads: unknown[] }} */
  const files = useRef({ attachments: [], uploads: [] }).current;
  const [, renew] = useState(0);
  const filesChanged = () => renew((count) => count + 1);
  const tasks = store.tasks[project]?.tasks ?? [];
  const typed = shut ? null : wordQuery(text, caret);
  /** @type {State<import("../web-types/replies").Mentions | null>} */
  const [mentions, setMentions] = useState(null);
  // ^ A failed read shows its error and a Retry in the list, not "Loading…" for ever.
  const [failed, setFailed] = useState("");
  const [attempt, setAttempt] = useState(0);
  const mark = typed?.mark;
  // ^ The skills are read as the composer opens, so `/` lists them from memory (task-words.js
  // `readSkills`); the other chats are read as `@` is first typed.
  const skills = store.skills[project];
  const [skillsFailed, setSkillsFailed] = useState("");
  const askSkills = (again) => {
    setSkillsFailed("");
    readSkills(project, again).catch((failure) => setSkillsFailed(failure.message));
  };
  useEffect(() => askSkills(false), [project]);
  useEffect(() => {
    if (mark !== "@") return undefined;
    let current = true;
    setFailed("");
    loadMentions(project, room).then((value) => { if (current) setMentions(value); }, (failure) => { if (current) setFailed(failure.message); });
    return () => { current = false; };
  }, [project, mark === "@", attempt]);
  // ^ A status sentence counts minutes, and a wait raises no event: read the tasks as `#` opens.
  useEffect(() => { if (mark === "#") loadTasks(project); }, [project, mark === "#"]);
  // ^ `#` lists tasks, `@` the other projects, `/` the owner's skills the lead can use. A pick
  // reads `/<name>`, as picked: the lead reads the skill by that name (no slash command runs).
  const options = !typed ? null
    : mark === "#" ? taskOptions(tasks, typed.query)
    : mark === "@" ? chatOptions(mentions?.chats ?? [], typed.query, store)
    : within(skills ?? [], typed.query, (skill) => skill.name)
      .map((skill) => ({ key: skill.name, name: `/${skill.name}`, description: skill.description, source: "skill", insert: `/${skill.name} ` }));
  const listOpen = Boolean(options);
  useLayoutEffect(() => { if (listOpen) document.getElementById(`slash-${active}`)?.scrollIntoView({ block: "nearest" }); }, [active, listOpen]);
  // ^ A skill word shows in the accent colour (the overlay behind the transparent field), as typed.
  const cuts = skillCuts(text, skills);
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
    if (!typed) return;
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
      // ^ A say may start the manager first: up to about 40 s (docs/tasks.md "Chat host").
      const answer = await api(`api/tasks/${project}/say`, { method: "POST", json: { text: body, attachments, ...(room ? { chat: room } : {}), ...(reply ? { quote: reply.quote } : {}), ...asThread(thread) }, timeout: 60_000 });
      field.current.value = "";
      files.attachments = [];
      changed();
      onSent({ id: answer.id, text: body, quoted: reply?.line ?? null });
    } catch (failure) {
      // The draft stays in the field; nothing was sent.
      setError(messageOf(failure));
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
    <${ComposerBox} quote=${reply?.line} onQuote=${onUnquote} files=${files} draft=${drafting} pills=${pills} tray=${tray} inputRef=${field}
      mirror=${coloured && cuts.map((part) => typeof part === "string" ? part : html`<span class="composer-token">${part.word}</span>`)}
      list=${listOpen && html`<${Suggestions} label=${LIST_LABELS[mark]} active=${active} onHover=${setActive} onPick=${pick}
        options=${options}
        notes=${[!options.length && emptyNote(mark, tasks, mentions, skills, mark === "/" ? skillsFailed : failed, mark === "/" ? () => askSkills(true) : () => setAttempt((count) => count + 1)), mark === "#" && foldedNote(tasks, typed?.query)]} />`}
      active=${listOpen && options.length ? `slash-${active}` : null}
      field=${{
        "aria-label": `Message to ${room ?? "the lead"}`, placeholder: "Message · # task @ chat / skill",
        onInput: changed, onKeyDown: keydown, onKeyUp: () => setCaret(field.current.selectionStart), onClick: () => setCaret(field.current.selectionStart),
      }}
      send="Send" disabled=${busy || files.uploads.length > 0} onSend=${send} />`;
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
      toast(messageOf(failure), { failure: true });
    }
    setBusy(false);
  };
  return html`<button class="icon-button project-shell" type="button" disabled=${busy} onClick=${open}
    aria-label="Shell" title="Shell"><${Icon} name="terminal" /></button>`;
}

// The top row's ⋯: the project's sessions and media, and the rename of its first
// chat and its agent; the header's tools (find, panels, shell) stay icons at every width.
function More({ project, manager, onRename }) {
  return html`
    <${MoreMenu}>
      <a role="menuitem" href=${`#/p/${project.id}/sessions`}>Sessions</a>
      <a role="menuitem" href=${sheetHash(project.id, "media")}>Media</a>
      ${can("task_act") && manager?.id && html`<button type="button" role="menuitem" onClick=${onRename}>Rename chat and lead</button>`}
    </${MoreMenu}>`;
}

// ^ A chat's ⋯ menu: the owner renames it and its agent (the names Home and the room show; its id,
// its links and `say --to` stay) and closes it (docs/tasks.md "Chats", `chats::close`), after one confirm, and the
// page goes to Home, where its row is gone.
function ChatMore({ project, chat, shown, changes, onRename }) {
  // ^ A private chat with changes in its copy closes only after Apply or Drop.
  const files = changes?.files?.length;
  const close = async () => {
    const sure = await confirmDialog(files
      ? { title: `Close ${shown}?`, text: `${notApplied(files)}. Apply or drop them to close the chat; its log and notes stay.`, confirm: "Apply", alt: "Drop" }
      : { title: `Close ${shown}?`, text: "Its log and notes stay; New chat with the same name opens it again.", confirm: "Close chat" });
    if (!sure) return;
    try {
      if (files) await copyAct(project, chat, sure === "alt" ? "drop" : "apply", changes.seal);
      await api(`api/tasks/${project}/chats/${encodeURIComponent(chat)}/close`, { method: "POST" });
      leaveFor("#/");
    } catch (failure) {
      toast(messageOf(failure), { failure: true });
    }
  };
  return html`
    <${MoreMenu}>
      <button type="button" role="menuitem" onClick=${onRename}>Rename chat and lead</button>
      <button type="button" role="menuitem" onClick=${close}>Close chat</button>
    </${MoreMenu}>`;
}

// ^ The rename sheet, over the chat: the names are posted to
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
      setError(messageOf(failure));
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

// A task or another page over the chat, about 85% of the height (a `fit` sheet only as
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
// props `project`, `task`, `item`, `onClose`, `onReply` and `grip`, and uses the ones it needs.
const SHEETS = {
  panels: { Page: PanelsPage, label: "Panels", fit: true },
  media: { Page: MediaPage, label: "Media" },
  deploy: { Page: DeployPage, label: "Deploy" },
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
  /** @type {State<import("../web-types/replies").ChatPage | null>} */
  const [page, setPage] = useState(null);
  /** @type {State<import("../web-types/replies").ChatHost | null>} */
  const [host, setHost] = useState(null);
  /** @type {State<import("../web-types/replies").ChatChanges | null>} */
  const [changes, setChanges] = useState(null);
  const isPrivate = useRef(false);
  const [failure, setFailure] = useState("");
  const [finding, setFinding] = useState(false);
  const [, renew] = useState(0);
  /** @type {{ current: import("../web-types/replies").RowView[] }} */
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
    const oldest = Math.min(...shown.current.filter((entry) => entry.queued).map((entry) => entry.id ?? Infinity));
    const last = fresh ? null : taken.findLast((entry) => entry.id != null && entry.id < oldest)?.id;
    const next = await api(`api/tasks/${id}/chat`, { query: { ...(last != null && { after: last }), ...(fresh && words && { find: words }), ...(fresh && !words && at != null && { around: at }), ...(room ? { chat: room } : {}) } });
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
      setPage(next);
      if (next.manager.private && !isPrivate.current) {
        isPrivate.current = true;
        copy();
      }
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
    setPage({ ...next, rows: shown.current });
    setFailure("");
  }, (error) => setFailure(error.message), [id]);
  // ^ The log's read waits on no host and no copy (docs/web-client-chat.md "Opening a chat"): the
  // agent's state and a private chat's changes are reads of their own, each drawn when it answers.
  const query = room ? { chat: room } : {};
  const hostRead = useCoalescedLoad(async (current) => {
    const next = await api(`api/tasks/${id}/chat/host`, { query });
    if (current()) setHost(next);
  }, () => {}, [id]);
  const copy = useCoalescedLoad(async (current) => {
    const next = await api(`api/tasks/${id}/chat/changes`, { query });
    if (current()) setChanges(next.changes);
  }, () => {}, [id]);
  const refresh = () => {
    load();
    hostRead();
    if (isPrivate.current) copy();
  };
  // ^ Until the host answers the agent counts as running and idle: no "stopped", no typing.
  const chat = useMemo(() => page && { ...page, running: host?.running ?? true, busy: host?.busy ?? false, activity: host?.activity ?? null, changes }, [page, host, changes]);
  useEventLoad("manager", refresh, (detail) => detail.project == null
    || (detail.project === id && (!room || detail.chat === room)), [id]);
  // ^ A tap on a quote whose message is not among the rows (`Quote`, reply.js) reads the chat
  // around it; `back` reads the newest part.
  const jump = (message) => {
    setFinding(false);
    aim({ words: "", around: message });
    load();
  };
  // ^ A tap on a quote whose bubble is not in its log (`Quote`, reply.js): the page goes to the
  // quoted entry's place (`thread`, none for the main chat), reads the chat around the entry when
  // the rows lack it, and shows it once it is drawn.
  /** @type {State<{ id: number, until: number } | null>} */
  const [wanted, setWanted] = useState(null);
  const jumping = useRef(null);
  jumping.current = ({ id: message, thread }) => {
    if (thread != null) location.hash = sheetHash(id, "thread", thread);
    else if (location.hash.includes("/thread/")) leaveFor(location.hash.replace(/\/thread\/.*$/, ""));
    if (message == null) return;
    if (!chat?.rows?.some((row) => row.id === message)) jump(message);
    // ^ A tap not shown within the read's time is dropped: a later draw must not jump to it.
    setWanted({ id: message, until: Date.now() + 10_000 });
  };
  // ^ A thread older than the rows read (the Threads list holds it, `Window::Threads`) opens on its root: the chat is read
  // around it once, as for a quote that is not among the rows.
  const opened = useRef(null);
  useEffect(() => {
    const key = /\/thread\/((?:reply|message)-(\d+))$/.exec(location.hash);
    if (!key || !chat?.rows || opened.current === key[1]) return;
    opened.current = key[1];
    if (!chat.rows.some((row) => row.key === key[1] || row.thread === key[1])) jump(Number(key[2]));
  });
  useEffect(() => {
    const on = (event) => jumping.current(event.detail);
    addEventListener("quote-jump", on);
    return () => removeEventListener("quote-jump", on);
  }, []);
  useEffect(() => {
    if (wanted == null) return;
    const frame = requestAnimationFrame(() => {
      if (Date.now() > wanted.until) return setWanted(null);
      const place = location.hash.includes("/thread/") ? ".thread-log" : ".log:not(.thread-log)";
      const node = document.querySelector(`${place} [data-id="${wanted.id}"]`);
      if (!node) return;
      dispatchEvent(new CustomEvent("quote-show", { detail: node }));
      markFound(node);
      setWanted(null);
    });
    return () => cancelAnimationFrame(frame);
  });
  const back = () => {
    aim({ around: null });
    load();
  };
  // ^ A thread's read mark is no entry a read after an id brings, so its root loses the mark here;
  // the next read brings the Threads list without it.
  const seen = (key) => {
    shown.current = shown.current.map((row) => row.key === key ? { ...row, unread: false } : row);
    setPage((now) => now && { ...now, rows: shown.current });
    load();
  };
  // ^ The find's words, as typed: the chat reads again for them.
  const findWords = (words) => {
    search.current.words = words.trim();
    if (search.current.words !== search.current.read) load();
  };
  const { around, readAround, words, read } = search.current;
  return { reread: refresh, seen, chat, failure, around, aroundRead: around != null && readAround === around, finding, setFinding, cut: cut.current, loading: words !== read, jump, back, findWords };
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
  /** @type {State<{ room: string | undefined, value: import("../web-types/replies").Overview } | null>} */
  const [own, setOwn] = useState(null);
  useEffect(() => {
    if (!room) return undefined;
    let live = true;
    api(`api/tasks/${id}`, { query: { chat: room } }).then((value) => { if (live) setOwn({ room, value }); }, () => {});
    return () => { live = false; };
  }, [id, room, project]);
  return room ? (own && own.room === room ? own.value : null) : project;
}

// The project screen with task_view: the manager chat as messages, what is open in the
// reservoir, and with a task or the page in the route its sheet over the chat. With `chat`, another
// chat (#/p/<project>/c/<chat>): the same bubbles without the manager's reservoir, and with its own
// approvals (docs/web-client-tasks.md "Chats").
export function Manager({ project: id, sheet = null, task = null, item = null, chat: room = null, tray: linked = null }) {
  const store = useStore();
  const project = store.projects.find((candidate) => candidate.id === id);
  const overview = useOverview(id, room);
  const { reread, seen, chat, failure, around, aroundRead, finding, setFinding, cut, loading, jump, back, findWords } = useManagerLog(id, room);
  const ready = Boolean(chat);
  /** @type {State<{ id: number | null, text: string, quoted: string | null, thread?: string } | null>} */
  const [sent, setSent] = useState(null);
  const place = [`project-${id}`, room && `c-${room}`].filter(Boolean).join("-");
  const { log, node: logNode, away, unread, since, scrolled, toEnd, reveal } = useFollowEnd(place, ready);
  const field = useRef();
  const threadField = useRef();
  const wide = useWide();
  // ^ Reply on a message opens its thread with the composer in it: a thread's root is the message,
  // or the thread it is already in (docs/design/task-threads.md); the main composer writes new
  // messages only.
  const focusThread = useRef(false);
  /** @type {State<{ thread: string, line: string, quote: number } | null>} */
  const [aimed, setAimed] = useState(null);
  const rootOf = (key) => rootKey(everything, key);
  const replyTo = (line, id, key) => {
    const row = everything.find((row) => row.key === key);
    const target = row ? row.thread ?? row.key : key;
    // ^ The Reply quotes the bubble tapped: one entry.
    setAimed(id == null ? null : { thread: target, line, quote: Number(id) });
    // ^ The thread is open already: the route does not change, so the focus goes there at once.
    if (sheet === "thread" && rootOf(item) === target) {
      threadField.current?.focus();
      return;
    }
    focusThread.current = true;
    openThread(target);
  };
  const [logRef, menu] = useReply(replyTo, log);
  useEffect(() => { if (!overview) loadTasks(id, { missing: true }); }, [id]);
  // ^ A running deploy's minutes are counted here; nothing is read for them.
  const now = useNow(Boolean(overview?.deploying), 10_000);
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

  const [routineList, setRoutineList] = useRoutines(id, !room && ready, chat?.rows?.at(-1)?.key);
  // ^ A chat's Threads list is the server's (wsx-core `thread::listed`), whole in every read.
  const threadRows = chat?.threads ?? [];
  // ^ Opening a thread with a reply not read yet reads it (`wsx chat read-thread`).
  const opened = sheet === "thread" ? (chat?.rows ?? []).find((row) => row.key === item)?.thread ?? item : null;
  const unreadOpened = opened && (chat?.rows ?? []).some((row) => row.key === opened && row.unread);
  useEffect(() => {
    if (unreadOpened) api(`api/tasks/${id}/threads/${opened}/read`, { method: "POST", json: { ...(room ? { chat: room } : {}) } }).then(() => seen(opened), () => {});
  }, [unreadOpened, opened]);
  // ^ A task that stops waiting may say nothing in the chat: its row goes with the next read. So
  // does an approved run that ends, whose line then says how.
  const asked = [...(overview?.for_you ?? []).map((need) => need.line), ...(overview?.decisions ?? []).map((each) => `${each.approval} ${each.state} ${each.ran}`)].join();
  useEffect(() => { if (chat) reread(); }, [asked]);
  const states = (state) => threadRows.filter((row) => row.thread_state === state).length;
  const turns = states("your_turn");
  const counts = { ...trayCounts(overview, routineList?.counts), turns, threads: turns + states("lead_working"), listed: threadRows.length };
  const chatName = room ?? overview?.main_chat;
  const [tray, toggleTray, setTray] = useTray(counts, Boolean(chat));
  // ^ The root whose task list is open in its thread (`taskTray`).
  const [scoped, setScoped] = useState(/** @type {string | null} */ (null));
  useEffect(() => { if (sheet !== "thread") setScoped(null); }, [sheet]);
  // ^ A link to `#/c/<chat>/threads` opens the Threads list.
  useEffect(() => { if (linked) setTray(linked); }, [linked]);
  // ^ The system's back goes where a sheet's close does: a sheet opened from outside the chat gets
  // the chat beneath it (store.js `stackUnder`). An older `#/p/` link waits for its chat's route.
  useEffect(() => { if (sheet && chatName && location.hash.startsWith(`${chatHash(chatName)}/`)) stackUnder(chatHash(chatName)); });
  const rename = () => { location.hash = sheetHash(id, "rename"); };

  if (!project) {
    return html`
      <div class="page">
        <header class="bar"><${Back} fallback=${room ? `#/p/${id}` : "#/"} /></header>
        <p class="empty">${!store.daemon ? "wsx is not running on the host." : store.loaded ? "This project is not available." : "Loading…"}</p>
      </div>`;
  }
  const all = chat?.rows ?? [];
  const words = withChips(id);
  // ^ The places the lead's running turn holds an unanswered message in, as the server says
  // them: the typing dots show there.
  const reading = chat?.busy ? chat.reading ?? [] : [];
  const { everything, rows, bars } = pageRows(chat, ready, sent, reading);
  const openThread = (key) => { location.hash = sheetHash(id, "thread", key); };
  const firstNew = since == null ? null : rows.find((row) => row.kind === "message" && row.author !== "owner" && !row.pending && row.at > since);
  const [recent, earlier] = useRecent(place, rows, firstNew, { all: finding || around != null, away });
  const find = () => setFinding(!finding);
  // ^ A phone keeps back, the name and ⋯ in the top row; ⋯ holds the other tools (the Screens board).
  // ^ A question's label: its reply is among the rows and shows marked, else the chat reads
  // around it as a quote jump does (`jump`, a log without it says so in a toast).
  const goToReply = (replyId) => {
    if (!showRow(replyId) && !all.some((row) => row.id === replyId)) jump(replyId);
  };
  // ^ The typing bubble leaves in the commit that brings the reply: a bubble that stayed to fade
  // out would move the reply down when it went.
  const typing = Boolean(chat?.busy);
  // ^ In the main chat for a message of it, and for a turn that holds none (wsx's events).
  const typingHere = typing && (!reading.length || reading.includes(null));
  // ^ The chat's agent, the lead (`manager.name`), is not the chat (`manager.shown`).
  const names = { lead: chat?.manager.name };
  const stopped = chat && !chat.running && all.findLast((row) => !row.queued)?.danger;
  // ^ One state in the header's second line, only while it matters: it takes the model's place, so
  // the line's height never changes (docs/web-client-tasks.md "Project screen"). Colour marks only
  // the owner's turn: danger for a stop.
  const managerWord = managerState(chat, typing, stopped);
  // ^ `inThread`: drawn in a thread's sheet, where a root has no bar. A waiting task's row has one
  // once its thread holds more than the ask, as the TUI's (`thread_bars`).
  const draw = (row, isNew, inThread = false) => {
    const link = !inThread && html`<${ThreadLink} row=${row} bar=${bars.get(row.key)} onOpen=${openThread} />`;
    const asking = row.approvals?.map((asked) => html`<${Approval} key=${asked.approval} project=${id} asked=${asked} />`);
    // ^ A question of no task: its buttons under the reply that asks, in its thread.
    const answers = inThread && row.turn && html`<${AskActions} project=${id} room=${room} need=${row.turn} />`;
    return row.kind === "message" ? html`<${Bubble} key=${row.key} project=${id} row=${row} words=${words} fresh=${isNew} asking=${[asking, answers]} link=${link} limited=${chat?.paused_until} />`
    : row.kind === "line" && asking?.length ? html`<div class="asked-line" key=${row.key} data-key=${row.key} data-at=${row.at}>${asking}</div>`
    : row.kind === "line" ? html`<${StatusLine} key=${row.key} project=${id} row=${row} fresh=${isNew} />`
    : row.kind === "talk" ? html`<${TalkLine} key=${row.key} project=${id} row=${row} words=${words} all=${finding} />`
    : row.kind === "need" ? (inThread ? null : html`<${NeedLine} key=${row.key} row=${row} fresh=${isNew} onOpen=${openThread} />`)
    : row.kind === "ask" ? html`<${AskBubble} key=${row.key} project=${id} row=${row} words=${words} fresh=${isNew}>
        <${AskActions} project=${id} room=${room} need=${row.turn} /></${AskBubble}>`
    : html`<${Note} key=${row.key} project=${id} row=${row} />`;
  };
  // ^ What the rows read besides their own fields: a new day (a row's time says its day once it is
  // not today's, lib.js `clock`) and the project names (what `<project> #n` reads, `withChips`).
  const context = `${id} ${finding} ${names.lead} ${store.projects.map((other) => `${other.id}:${other.name}`)} ${new Date().toDateString()}`;
  const show = useRowNodes(rows, { ready, place, own: (row) => (sent && row.id === sent.id) || row.key === "sending", context, draw });
  // ^ A sheet closes to the chat drawn under it: Back only when the entry before is this chat
  // or another of its sheets. A thread opened from Home closed to that screen, so
  // closing it took the chat away too (2026-12-09); Back from the chat still returns there.
  const here = chatName ? chatHash(chatName) : `#/p/${id}`;
  const leave = () => (backTarget("").startsWith(`${here}/`) ? goBack(here) : leaveFor(here));
  const shown = chat?.manager.shown ?? room;
  const header = html`
    <header class="bar">
      <${Back} fallback=${room ? `#/p/${id}` : "#/"} />
      <div class="bar-title">
        <span class="bar-name"><span class="bar-label">${room ? shown : project.name}</span>${chat?.manager.private ? html`<${PrivateMark} />` : null}${chat?.changes && "files" in chat.changes ? html`<span class="copy-count">${notApplied(chat.changes.files.length)}</span>` : null}</span>
        <span class="bar-line">
          ${chat && html`<span class="bar-projects">${[room && chat.manager.projects?.join(", "), `${chat.manager.name} (lead)`].filter(Boolean).join(" · ")}</span>`}
          ${!managerWord && chat?.manager.agent && html`<span class="bar-model" title="Model">${agentWords(chat.manager.agent)}</span>`}
          ${managerWord && html`<span class="bar-state" key=${managerWord.replace(/ · .*/, "")} data-tone=${typing ? "working" : stopped ? "danger" : null}>${typing
            ? html`<span class="visually-hidden">typing</span><${Dot} />`
            : managerWord}</span>`}
        </span>
      </div>
      <div class="bar-tools">
        <${FindButton} open=${finding} onClick=${find} />
        ${!room && html`
          <${PanelsButton} project=${id} />
          <${ProjectShell} project=${project} />
          <${More} project=${project} manager=${chat?.manager} onRename=${rename} />`}
        ${room && can("task_act") && html`<${ChatMore} project=${id} chat=${room} shown=${shown} changes=${chat?.changes} onRename=${rename} />`}
      </div>
    </header>`;
  // ^ The header sits at the bottom, above the composer, when this device chose it (settings.js).
  const low = store.bar === "bottom";
  // ^ The open list is the top of the composer's card; a device that cannot act shows it over the pills.
  const reservoir = html`<${Reservoir} project=${id} open=${tray} onClose=${() => tray && toggleTray(tray)} threads=${threadRows} onThread=${(key) => { setTray(null); openThread(key); }} onTasks=${(key) => { setTray(null); setScoped(key); openThread(key); }} routines=${routineList ?? { routines: [] }} onRoutines=${setRoutineList} onRun=${goToReply} />`;
  // ^ Inside a thread the Threads pill is that thread's: its count, its tone, its tasks in the list (`scoped`: the root
  // whose list is open). The thread's composer carries them as the chat's does.
  const inThread = sheet === "thread" ? rootOf(item) : null;
  const threadTasks = (inThread && everything.find((row) => row.key === inThread)?.tasks) || [];
  const taskCounts = threadCounts(threadTasks);
  const tasksOpen = scoped === inThread && threadTasks.length > 0;
  const taskTray = html`<${Reservoir} project=${id} open=${tasksOpen ? "threads" : null} scope=${threadTasks} threads=${[]} onClose=${() => setScoped(null)} onThread=${openThread} routines=${{ routines: [] }} />`;
  const taskPills = threadTasks.length > 0 && html`<${Pills} counts=${taskCounts} open=${tasksOpen ? "threads" : null} onToggle=${() => setScoped(tasksOpen ? null : inThread)} />`;
  return html`
    <div class="page manager" data-beside=${(wide && sheet === "thread") || undefined}>
      ${!low && header}
      <div class="chat">
        ${finding && html`<${FindBar} log=${logNode} reveal=${reveal} loading=${loading} onQuery=${findWords} onClose=${() => setFinding(false)} />`}
        ${around != null && html`<p class="note around" role="status">Showing an earlier part of the conversation. <button class="link-action" type="button" onClick=${newest}>Back to newest</button></p>`}
        <div class="log-wrap">
          <div class="log" ref=${logRef} onScroll=${scrolled} role="log" aria-label=${`Conversation with ${room ?? "the lead"}`} tabindex="0">
            ${cut ? html`<p class="note">Older messages are not shown.</p>` : null}
            ${!ready && html`<${Loading} />`}
            ${ready && !rows.length ? html`<p class="empty">${room
              ? `No messages yet. Ask ${room} about its work; it answers from the ledger.`
              : "No messages yet. Ask for a task or a status; the answer comes from the ledger."}</p>` : null}
            ${earlier}
            ${withNewLine(recent, firstNew, show)}
            ${room && chat?.changes && around == null && !finding && html`<${CopyCard} project=${id} chat=${room} lead=${names.lead} changes=${chat.changes} onDone=${reread} />`}
            ${typingHere && html`<${Typing} project=${id} name=${names.lead} line=${chat?.activity} joined=${leadSpeaksLast(rows)} />`}
            ${chat?.replying && (chat.replying.held || (typing && !typingHere)) && html`<${Replying} name=${names.lead} replying=${chat.replying} limited=${chat.paused_until} onOpen=${openThread} />`}
          </div>
          ${away && html`<${JumpButton} unread=${unread} onClick=${around != null ? newest : toEnd} />`}
        </div>
        ${failure && html`<p class="error chat-error" role="alert">${failure}</p>`}
        ${!can("task_act") && reservoir}
        ${low && header}
        ${chat?.limit_line && html`<${LimitLine} text=${chat.limit_line} />`}
        ${overview?.deploying && html`<${DeployLine} running=${overview.deploying} now=${now} />`}
        ${!can("task_act") && html`<${Pills} counts=${counts} open=${tray} onToggle=${toggleTray} bar />`}
        ${can("task_act") && html`<${ManagerComposer} project=${id} room=${room} field=${field}
          pills=${html`<${Pills} counts=${counts} open=${tray} onToggle=${toggleTray} />`} tray=${reservoir}
          onSent=${(message) => { toEnd(); setSent(message); back(); }} />`}
      </div>
      ${menu}
      ${sheet === "rename" && chat && can("task_act") && html`<${RenameSheet} project=${id} chat=${room ?? chat.manager.id} lead=${chat.manager.name}
        fallback=${room ?? project?.name} value=${shown === (room ?? project?.name) ? "" : shown} onDone=${reread} onClose=${leave} />`}
      ${over && html`
        <${Sheet} key=${`${sheet}${task ?? ""}`} label=${task != null ? `${over.label} #${task}` : over.label} fit=${over.fit} side=${over.side} onClose=${leave}>
          ${(grip) => html`<${over.Page} project=${id} task=${task} item=${item} onClose=${leave} onReply=${replyTo} grip=${grip} room=${room}
            rows=${everything} draw=${draw} reading=${reading} limit=${chat?.limit_line} typing=${typing && html`<${Typing} project=${id} name=${names.lead} line=${chat?.activity} joined=${false} />`} composer=${sheet === "thread" && can("task_act") && html`<${ManagerComposer} project=${id} room=${room} thread=${rootOf(item)} pills=${taskPills || null} tray=${taskTray}
              field=${threadField} reply=${aimed?.thread === rootOf(item) ? aimed : null} onUnquote=${() => setAimed(null)}
              onSent=${(message) => { setAimed(null); setSent({ ...message, thread: rootOf(item) }); back(); }} />`} />`}
        </${Sheet}>`}
    </div>`;
}

// A rotation or a stop of the manager, said once.
// A deploy's end (`row.deploy`) links what it put live (deploy.js).
const Note = ({ project, row }) => row.deploy
  ? html`<${DeployNote} project=${project} row=${row} />`
  : html`<p class="note" data-tone=${row.danger ? "danger" : null}>${row.text}</p>`;
