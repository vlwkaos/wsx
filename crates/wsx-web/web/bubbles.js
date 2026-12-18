// The manager chat as messages: one bubble per owner message and manager reply, each with its
// author and time, and task changes as muted lines, one each (docs/web-client-tasks.md "Project screen").
import { ago, clock, html, Icon, short, useState } from "./lib.js";
import { Markdown } from "./markdown.js";
import { Attachments } from "./chat.js";
import { Quote } from "./reply.js";
import { calm, TaskChip, withChips } from "./task-words.js";
import { Capture } from "./viewer.js";
import { can, chatPlace, sessionLink, sheetHash, shows, state } from "./store.js";

// Bubbles of one author closer together than this read as one group.
const GROUP_MS = 5 * 60_000;

// ^ A line's leading task: the chip, and the words after it (wsx-core `chat_rows` sets `task`
// only on a line that starts with it).
const leading = (row) => row.task != null && row.text.startsWith(`#${row.task} `) ? row.text.slice(`#${row.task}`.length) : null;

// The conversation in time order: the chat route's rows, which wsx-core `chat_rows` classifies
// (kind, author and name, tag, asks, post, quote), with the
// approvals each reply carries (docs/web-client-tasks.md "Project screen").
// `asks`: the ids of the open questions in the newest read (wsx-core `open_asks`), also for
// rows an earlier read brought.
// `now`: what is whole in the newest read, laid over rows an earlier one brought: each unanswered
// message's state (`states`), the places a running turn holds one in (`reading`, a thread's key
// or null for the main chat) and the open threads.
/**
 * @param {any[]} entries
 * @param {any[]} [approvals]
 * @param {number[]} [asks]
 * @param {import("../web-types/replies").RowView[]} [marks]
 * @param {{ states?: Record<string, string>, reading?: (string | null)[], threads?: import("../web-types/replies").RowView[] }} [now]
 */
export function conversation(entries, approvals = [], asks = [], marks = [], { states = {}, reading = [], threads = [] } = {}) {
  const open = new Map(threads.map((row) => [row.key, row.thread_state]));
  const read = (row) => ({
    ...row, at: row.unix_ms, asks: row.id != null && asks.includes(row.id),
    message_state: row.author === "owner" ? states[row.id] : undefined,
    // ^ A thread that left the list waits for the lead no more.
    thread_state: row.thread_state === "lead_working" ? open.get(row.key) ?? "done" : row.thread_state,
    reading: reading.includes(row.key),
    approvals: row.approvals && approvals.filter((item) => row.approvals.includes(item.approval)),
    // ^ A decided approval changes a row that may not change itself: the row is drawn again.
    decided: row.approvals && approvals.map((item) => row.approvals.includes(item.approval) ? item.done ?? "" : "").join(""),
  });
  const rows = entries.map(read);
  // ^ What is open now, placed by the server (wsx-core `thread::open_now`) and whole in every
  // read, so an answered one goes. A mark has its kind and takes the place of the row of its own
  // key; a task's card (a line, need or post of its `task`, in its topic as `thread`) takes the place of the
  // task's newest line, also one of an earlier read the server's window does not hold: a task has one row.
  for (const mark of marks) {
    const root = (mark.kind === "line" || mark.kind === "need" || mark.post) && (mark.turn || mark.word) && mark.task != null;
    const at = rows.findLastIndex((row) => row.key === mark.key || (root && (row.kind === "line" || row.post) && row.task === mark.task));
    const marked = { ...read(mark), post: false };
    if (at < 0) rows.push(marked); else rows[at] = { ...rows[at], ...marked, at: rows[at].at };
  }
  rows.sort((left, right) => left.at - right.at);
  runs(rows, (row) => row.kind === "message");
  return rows;
}

// Mark the bubbles of `rows` (those `bubble` picks; each has `author` and `at`) for both chats:
// adjacent bubbles of one author group (`first`: the author once), and a time shows once per run
// of one author's bubbles in the same minute, under its `last`, whatever lies between them.
export function runs(rows, bubble) {
  rows.forEach((row, index) => {
    if (!bubble(row)) return;
    const before = rows[index - 1];
    row.first = !(before && bubble(before) && before.author === row.author && Boolean(before.provisional) === Boolean(row.provisional) && row.at - before.at < GROUP_MS);
  });
  // ^ From the end, so each bubble meets the next one of the chat once.
  /** @type {(typeof rows)[number] | null} */
  let next = null;
  for (let at = rows.length - 1; at >= 0; at--) {
    const row = rows[at];
    if (!bubble(row)) continue;
    // ^ A message that stands elsewhere than the next one says so itself.
    row.last = !(next != null && next.author === row.author && Boolean(next.provisional) === Boolean(row.provisional) && next.message_state === row.message_state && Math.floor(next.at / 60_000) === Math.floor(row.at / 60_000));
    next = row;
  }
  return rows;
}

// The bubble a message of either chat sits in: its side and speaker, its place in a run, the
// author line above the box, `head` (tags) and the body in the box, `after` under it and the time
// under the last of a run. `attrs`: the article's other attributes.
export const Frame = ({ side, speaker, first, last, time, author, head, after, attrs, children }) => html`
  <article class="bubble" data-side=${side} data-speaker=${speaker} data-first=${first ? "" : null} data-last=${last ? "" : null} ...${attrs}>
    ${author}
    <div class="bubble-box">${head}${children}</div>
    ${after}
    ${last && time && html`<p class="bubble-time" aria-hidden="true">${time}</p>`}
  </article>`;

// Where an unanswered message of the owner stands (wsx-core `MessageState`); nothing once answered.
// Beside the time it is a check: an outline once sent, filled once the lead has read it.
const MESSAGE_WORDS = { waiting: "Sent", read: "Read", held: "Waits for the lead" };
const MessageMark = ({ state }) => html`
  <svg class="message-mark" data-state=${state} viewBox="0 0 20 20" aria-hidden="true">
    <circle cx="10" cy="10" r="7.5" />
    <path d="M6.5 10.2 9 12.7l4.5-5" />
  </svg>`;

// A held message's mark (wsx-core `MessageState::Held`): a clock and the wait. When the limit ends is said once, in the
// header and the line over the composer. The lead's usage limit holds it where it was written, also after a stand-in answered.
const ClockMark = () => html`<svg class="message-mark" viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="7.5" /><path d="M10 6v4.3l2.7 1.6" /></svg>`;
const Held = () => html`<span class="waits"><${ClockMark} />waits for the lead</span>`;

// ^ Every lead keeps one of the `color-peer-N` colors (docs/web-themes.md "Tokens"), from its
// project: the project's id, so two projects in a row never share one; a name of a chat the site
// has no project for yet is hashed. This chat's lead has its own too; the accent stays the owner's.
const PEER_COLORS = 5;
export const leadColor = (project) => {
  if (typeof project === "number") return project % PEER_COLORS + 1;
  let hash = 0;
  for (const char of String(project)) hash = (hash * 31 + (char.codePointAt(0) ?? 0)) >>> 0;
  return hash % PEER_COLORS + 1;
};
// ^ The color of a message's writer: `peer` is a row's peer key (none for this chat's own lead, of `project`).
export const writerColor = (project, peer) => leadColor(peer ? chatPlace(peerChat(peer) ?? "").id ?? peerChat(peer) ?? peer : project);

// A relative link in a reply opens a page: `files/<path>` (the session news, a manager's message about a routine) the project's files
// page at that file, for a reader who may read files; `session/<id>` (a session that needs the
// owner, docs/tasks.md "Session news") that session. One function per project, so the parse is reused.
const relatives = new Map();
const relativeOf = (project) => {
  if (!relatives.has(project)) {
    relatives.set(project, (href) => {
      if (href.startsWith("files/")) return shows("files") && can("files_read") ? `#/p/${project}/files/${href.slice(6)}` : null;
      const session = /^session\/(\d+)$/.exec(href);
      return session ? sessionLink({ id: Number(session[1]), agent: {} }) : null;
    });
  }
  return relatives.get(project);
};

// ^ The chat of a row's peer key as wsx-core's `Party::from_key` reads it: `chat:<name>`.
const peerChat = (peer) => peer?.startsWith("chat:") ? peer.slice(5) : null;

// How a message of `peer` (a row's peer key, none for this chat's own manager) reads: `home` turns
// its text runs into task chips; a chat of another project reads its bare `#n` as that project's
// task and its name is a link, only for a project the site lists; else the words are plain text.
function speakerWords(project, peer, home) {
  const chat = peerChat(peer);
  const place = chat ? chatPlace(chat) : {};
  const elsewhere = place.id != null && place.id !== project;
  const listed = elsewhere ? state.projects.find((other) => other.id === place.id) : null;
  return { words: elsewhere ? withChips(project, listed?.name ?? `#${place.id}`) : home, target: listed ? chat : null };
}

// A message's author above its box. A chat of another project is a link to that chat, the route a Home row opens
// (docs/web-client-tasks.md "Project screen").
// ^ The name is a chat's agent's (the lead's): the stylesheet draws "(lead)" after it; the bubble's
// own label says it, so the author's text stays the name.
// ^ A stand-in's reply names itself in words, "Stand-in · <model>" (wsx-core `ChatRow::name`), and is no lead.
const Author = ({ name, target, standIn }) => target
  ? html`<a class="bubble-author" href=${`#/c/${encodeURIComponent(target)}`} aria-label=${`Open chat ${target}`} data-role="lead"><span>${name}</span></a>`
  : html`<p class="bubble-author" aria-hidden="true" data-role=${standIn ? null : "lead"}>${name}</p>`;

// One picture of a look, opening the viewer with the others of the bubble (wsx-core `Short::pictures`).
function Shot({ project, row, name }) {
  const href = `api/tasks/${project}/t/${row.task}/pictures/${name.split("/").pop()}`;
  const video = name.endsWith(".mp4");
  const slot = row.pictures.indexOf(name);
  return html`<${Capture} href=${href} download=${`${href}?download=1`} video=${video}
    label=${`${video ? "Video" : "Picture"} ${row.pictures.length > 1 ? `${slot + 1} of ${row.pictures.length} ` : ""}from #${row.task}`} />`;
}

// A look stored before parts: its pictures under its words.
function Pictures({ project, row }) {
  if (!row.pictures?.length) return null;
  return html`
    <div class="check-strip" data-gallery>
      ${row.pictures.map((name) => html`<${Shot} key=${name} project=${project} row=${row} name=${name} />`)}
    </div>`;
}

// A look's words and pictures in the order its stored `parts` give: each picture right after the
// paragraph it goes with (wsx-core `pictures::parts`).
// ^ Pictures next to each other are one run, so they share a strip that wraps; each text part is its own run.
const pictureRuns = (parts) => parts.reduce((all, part, at) => {
  const last = all.at(-1);
  if (part.kind === "picture" && last?.[0].part.kind === "picture") last.push({ part, at });
  else all.push([{ part, at }]);
  return all;
}, []);

export function LookParts({ project, row, id, quoted, linked, words }) {
  return html`
    <div class="bubble-body" id=${id} data-parts data-gallery>${quoted}
      ${pictureRuns(row.parts).map((run) => run[0].part.kind === "picture"
        ? html`<div class="check-strip" key=${run[0].at}>${run.map(({ part, at }) => html`<${Shot} key=${at} project=${project} row=${row} name=${part.name} />`)}</div>`
        : html`<${Markdown} key=${run[0].at} text=${run[0].part.text} files=${row.attachments} words=${words} relative=${relativeOf(project)} prose />`)}
      ${linked}
    </div>`;
}

// A stand-in's reply the lead has answered is one line; a tap opens it (wsx-core `ChatRow::superseded_by`).
// ^ What a pointer's thread is about: the place its words name (`Answered in <root's first words>: ...`), "Thread" when the root is out of the log.
const pointedAt = (quoted) => {
  const place = /^Answered in ([^:]+): /.exec(quoted)?.[1];
  return place && place !== "a thread" ? place : "Thread";
};

function Fold({ props }) {
  const [open, setOpen] = useState(false);
  const row = props.row;
  return open ? html`<${Bubble} ...${props} row=${{ ...row, superseded_by: null }} />`
    : html`<button class="stand-in-fold" type="button" data-key=${row.key} data-at=${row.at} onClick=${() => setOpen(true)} aria-label=${`${row.name}, answered by the lead: show it`}>
      <b>${row.name}</b><span>answered by the lead</span><span aria-hidden="true">›</span></button>`;
}

// One message. `home` turns its text runs into task chips; a message of another project's chat
// reads its bare `#n` as that project's task.
export function Bubble(props) {
  const { project, row, words: home, fresh, asking, link } = props;
  const out = row.author === "owner";
  const own = row.author === "manager";
  const peer = row.author.startsWith("peer:") ? row.author.slice(5) : null;
  const { words, target } = speakerWords(project, peer, home);
  const id = `bubble-${row.key}`;
  const stands = MESSAGE_WORDS[row.message_state];
  // ^ A post with a level (`wsx task post --level warn|bad`) says it in its tag (docs/web-client-tasks.md "Task notifications").
  const tag = row.level ? (row.level === "bad" ? "Bad" : "Warn") : row.tag;
  const standIn = Boolean(row.provisional);
  // ^ A message quotes an earlier one in the owner's format (docs/tasks.md "Chat host").
  const quoted = row.quoted != null && html`<${Quote} quote=${row.quoted} id=${row.quoted_id} thread=${row.quoted_id != null ? row.quoted_thread : row.thread} />`;
  // ^ A pointer is the stored link to where the lead answered (wsx-core `Reply::see`): a card
  // that opens that thread (docs/design/chat-places.md).
  const card = row.pointer && row.quoted_thread != null && html`
    <a class="thread-card" href=${sheetHash(project, "thread", row.quoted_thread)}>
      <span class="thread-card-where">${pointedAt(row.quoted)}</span>
      <span class="thread-card-words">${row.quoted.replace(/^Answered in [^:]+: /, "")}</span>
    </a>`;
  // ^ The same card under words about a thread they are not in (`Reply::about`).
  const linked = row.about && html`
    <a class="thread-card" href=${sheetHash(project, "thread", row.about.thread)}>
      <span class="thread-card-where">Thread</span>
      <span class="thread-card-words">${row.about.words ?? "Open thread"}</span>
    </a>`;
  if (row.superseded_by != null) return html`<${Fold} props=${props} />`;
  const body = card ? html`<div class="bubble-body" id=${id}>${card}</div>${asking}`
    : out
    ? html`<div class="bubble-body" id=${id}>${quoted}${row.text && html`<p class="prose">${words ? words(row.text) : row.text}</p>`}</div><${Attachments} files=${row.attachments} />`
    : html`${row.parts?.length
        ? html`<${LookParts} project=${project} row=${row} id=${id} quoted=${quoted} linked=${linked} words=${words} />`
        : html`<div class="bubble-body" id=${id}>${quoted}<${Markdown} text=${row.text} files=${row.attachments} words=${words} relative=${relativeOf(project)} prose />${linked}</div>
      <${Pictures} project=${project} row=${row} />`}
      <${Attachments} files=${row.attachments} />
      ${asking}`;
  // ^ `link`: a thread root's bar, or the way into the thread of an open ask (threads.js `ThreadLink`).
  const attrs = {
    "data-peer": (own && !standIn) || peer ? writerColor(project, peer) : null, "data-stand-in": standIn ? "" : null, "data-fresh": fresh ? "" : null,
    "data-at": row.pending ? null : row.at, "data-key": row.key, "data-in": out || row.pending ? null : "",
    "data-quote": row.quote ?? null, "data-id": row.quote != null ? row.id ?? null : null,
    "data-pending": row.pending ? "" : null, "data-asks": row.asks ? "" : null, "data-routine": row.post ? "" : null, "data-level": row.level ?? null,
    "aria-label": `${row.name}${own ? ", lead" : ""}, ${clock(row.at)}${stands ? `, ${stands}` : ""}${row.asks ? ", Your turn" : row.level ? `, ${tag}` : row.post ? ", Routine" : ""}`,
  };
  return html`
    <${Frame} side=${out ? "out" : "in"} speaker=${peer == null ? row.author : "peer"} first=${row.first} last=${row.last}
      time=${row.pending ? "Sending…" : html`${clock(row.at)}${row.message_state === "held" ? html` · <${Held} />` : stands && html`<${MessageMark} state=${row.message_state} />`}`} attrs=${attrs}
      author=${!out && (row.first || target) && html`<${Author} name=${row.name} target=${target} standIn=${standIn} />`}
      head=${tag && html`<p class="bubble-tag">${tag}</p>`}>
      ${body}${link}
    <//>`;
}

// Whether the lead's own bubble is the last row of the chat, with no other speaker's row after
// it: the typing bubble then joins it and leaves out the name (an owner message, even one still
// sending, puts the name back).
// The header's second line while the lead is stopped or typing, or a usage limit pauses it
// (`chat::paused_until`); nothing otherwise. A running deploy is `DeployLine`, over the composer.
export const managerState = (chat, typing, stopped) => (typing ? "typing" : stopped ? "stopped"
  : chat?.paused_until ? `limited until ${chat.paused_until}` : "");

// "deploying 7f1d963c · 7m"; the minutes from the first full one (the TUI's `deploy_words`).
export function deployWords({ kind, commit, since_unix_ms }, now) {
  const minutes = Math.floor((now - since_unix_ms) / 60_000);
  return `${kind === "release" ? "releasing" : "deploying"} ${short(commit)}${minutes > 0 ? ` · ${minutes}m` : ""}`;
}

// A running deploy or release (`overview.deploying`): one quiet line between two hairlines as wide
// as the composer's card, just over it. Only the terminal's prompt symbol is the accent, and it
// pulses while the run goes on (still under reduced motion). Gone when the run ends: its end is a
// note in the chat (`Note`).
export function DeployLine({ running, now }) {
  const [doing, commit, ...minutes] = deployWords(running, now).split(" ");
  const terminal = "font-family: var(--font-terminal)";
  const pulse = calm() ? "" : "; animation: pulse calc(var(--motion-duration) * 8) ease-in-out infinite";
  return html`
    <p class="deploy-line" role="status" style="display: flex; align-items: baseline; gap: var(--space-2); margin: 0 calc(var(--column-inset) - var(--space-2)) var(--space-2); padding: var(--space-1) var(--space-2); border-block: var(--border-width) solid var(--color-hairline); font-size: var(--font-size-sm); color: var(--color-muted)">
      <span aria-hidden="true" style=${`${terminal}; color: var(--color-accent)${pulse}`}>${">"}</span>
      ${" "}<span>${doing}</span>${" "}<span style=${terminal}>${commit}</span>${minutes.length > 0 && html`${" "}<span>${minutes.join(" ")}</span>`}
    </p>`;
}
// The lead's usage limit, one line over the composer (wsx-core `chat::limit_line`): who is limited and until when
// in the accent, what answers meanwhile after it muted. The line wraps; the technical cause is in the log's note.
export function LimitLine({ text }) {
  const [first, ...rest] = text.split(" · ");
  return html`<p class="limit-line" role="status"><b>${first}</b>${rest.length > 0 && html`<span>· ${rest.join(" · ")}</span>`}</p>`;
}
export const leadSpeaksLast = (rows) => rows.at(-1)?.kind === "message" && rows.at(-1).author === "manager";

// The manager writes: three dots, still where the user asked for less motion. `line` is the last
// line it wrote this turn (`activity` of the chat, not a tool step), one muted line before the
// dots. `joined`: its last bubble is right above, so the name is not said again.
export const Dots = () => html`<span class="typing-dot" aria-hidden="true"></span><span class="typing-dot" aria-hidden="true"></span><span class="typing-dot" aria-hidden="true"></span>`;
// ^ Where the words already say who works (the header, a thread's bar, the replying line) the mark is one dot, a character wide.
export const Dot = () => html`<span class="typing-dot" aria-hidden="true"></span>`;
export const Typing = ({ project, name, line, joined }) => html`
  <article class="bubble" data-side="in" data-speaker="manager" data-peer=${leadColor(project)} data-first=${joined ? null : ""} data-last="" role="status">
    ${!joined && html`<${Author} name=${name} />`}
    <div class="bubble-box typing"><span class="visually-hidden">${name} is typing</span>${line && html`<span class="typing-line">${line}</span>`}<${Dots} /></div>
  </article>`;

// The lead's turn answers in threads and not here (`replying`, wsx-core `thread::replying`): one
// line at the main chat's end, `↩ Rowan · in thread “title” ··· ›`; a tap opens that thread, where
// the typing bubble is.
// A thread the usage limit holds (`held`) is named the same way, with the wait in place of the dot.
export const Replying = ({ name, replying: { thread, title, more, held }, onOpen }) => html`
  <div role="status">
    <button class="replying" type="button" data-held=${held ? "" : null} onClick=${() => onOpen(thread)}
      aria-label=${held ? `${name} will answer in the thread ${title}${more > 0 ? ` and ${more} more` : ""} when its limit ends: open it` : `${name} is replying in the thread ${title}${more > 0 ? ` and ${more} more` : ""}: open it`}>
      ${held ? html`<${ClockMark} />` : html`<${Icon} name="reply" />`}<span class="replying-words">${held ? `${name} · waits in thread “${title}”` : `${name} · in thread “${title}”`}</span>${more > 0 && html`<span>+${more}</span>`}${!held && html`<${Dot} />`}<span aria-hidden="true">›</span>
    </button>
  </div>`;

// One muted line: a task's change, as its chip and words ("#2 stalled", "Approved land #3"), or a
// host's quiet post ("Skipped: <check>").
export function StatusLine({ project, row, fresh }) {
  const rest = leading(row);
  // ^ The line a press left says when (wsx-core `thread::DONE_KEY`).
  const said = row.key?.startsWith("done-") ? `${row.text} · ${clock(row.at)}` : row.text;
  const body = rest != null ? html`<${TaskChip} project=${project} id=${row.task} />${rest}` : said;
  return html`<p class="status-line" data-id=${row.id ?? null} data-fresh=${fresh ? "" : null}>${body}</p>`;
}

// The row of a task that waits for the owner: what to do first, what to check, then what lands, its
// title and how long it has waited. A tap opens its thread, where the ask is whole.
export function NeedLine({ row, fresh, onOpen }) {
  const { line, check, lands, title, since_unix_ms: since } = row.turn;
  return html`
    <button class="need-line" type="button" data-key=${row.key} data-at=${row.at} data-fresh=${fresh ? "" : null} onClick=${() => onOpen(row.key)}>
      <span class="need-what">${line}</span>
      ${check && html`<span class="need-check">${check}</span>`}
      <span class="need-sub"><b>Your turn</b>${lands && ` · ${lands}`} · ${title} · ${ago(Date.now() - since)}</span>
    </button>`;
}

// A waiting task's ask, first in its thread: its words and pictures, then `children`, its buttons.
export function AskBubble({ project, row, words, fresh, children }) {
  const attrs = { class: "bubble ask-bubble", "data-peer": leadColor(project), "data-fresh": fresh ? "" : null, "data-at": row.at, "data-key": row.key, "data-in": "", "aria-label": `${row.name}, your turn, ${clock(row.at)}` };
  return html`
    <${Frame} side="in" speaker="manager" first last time=${clock(row.at)} attrs=${attrs}
      author=${html`<p class="bubble-author" aria-hidden="true">${row.name}</p>`} head=${html`<p class="bubble-tag">Your turn</p>`}>
      <div class="bubble-body"><${Markdown} text=${row.turn.text || row.turn.line} files=${row.attachments} words=${words} relative=${relativeOf(project)} prose /></div>
      <${Attachments} files=${row.attachments} />
      ${children}
    <//>`;
}

// The other chat's name on the card's head: a link to `chat`, plain without one.
const TalkName = ({ name, chat }) => chat
  ? html`<a class="talk-name" href=${`#/c/${encodeURIComponent(chat)}`} aria-label=${`Open chat ${chat}`}>${name}</a>`
  : html`<span class="talk-name">${name}</span>`;

// One message of a talk, `Name: text` with the name in its lead's color: the first line cut (`first`, the folded
// card's preview) or the whole text (the opened card's line, its words as a chat's) with its way under it,
// `to <chat>` when the lead wrote, `from <chat>` when that chat did, and its time (`with`, the chat's name).
export const TalkSaid = ({ project, said, home, first = false, with: chat }) => {
  const name = html`<span class="talk-writer" data-peer=${writerColor(project, said.peer)}>${said.name}:</span>`;
  if (first) return html`<span class="talk-preview">${name} ${said.text.split("\n").find((line) => line.trim())}</span>`;
  const { words } = speakerWords(project, said.peer, home);
  const way = chat == null ? null : `${said.peer ? "from" : "to"} ${chat} · ${clock(said.unix_ms)}`;
  return html`<div class="talk-said">${name}<${Markdown} text=${said.text} words=${words} relative=${relativeOf(project)} prose />${way && html`<p class="talk-way">${way}</p>`}</div>`;
};

// The head's time: the exchange's first and last message, `17:07–19:27`; one time for a single message.
// The date (`clock` adds it before today) shows once, on the first, when both are of one day.
export const talkSpan = (said) => {
  const [start, end] = [said[0].unix_ms, said.at(-1).unix_ms];
  const [first, last] = [clock(start), clock(end)];
  if (first === last) return last;
  const oneDay = new Date(start).toDateString() === new Date(end).toDateString();
  const time = new Date(end).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return `${first}–${oneDay ? time : last}`;
};

// What the lead and another chat said to each other: a rounded card under the bubbles and over the
// muted lines, "with <chat>" (one card for an exchange, both ways) with the chat's name in its color, how many
// messages, the time and a chevron, then the newest message, `Name: text` with the name in its lead's color; a tap on the name opens that chat, a tap anywhere else on the card
// opens the card to every message (`row.said`) in that form, whole, another closes them.
// ^ The name is a link, so it sits beside the toggle, not in it; the toggle's area covers the card.
export function TalkLine({ project, row, words: home, all = false }) {
  const [opened, setOpen] = useState(false);
  const open = opened || all;
  const peer = row.author?.startsWith("peer:") ? row.author.slice(5) : null;
  const chat = peerChat(peer);
  const cut = row.name ? row.tag.lastIndexOf(row.name) : -1;
  const tag = cut < 0 ? row.tag : html`${row.tag.slice(0, cut)}<${TalkName} name=${row.name} chat=${chat} />${row.tag.slice(cut + row.name.length)}`;
  return html`
    <div class="fold talk" data-talk data-peer=${peer ? writerColor(project, peer) : null} data-key=${row.key} data-at=${row.at}>
      <div class="talk-bar">
        <span class="talk-head"><span class="fold-count">${tag} · <span class="talk-count">${row.said.length} ${row.said.length === 1 ? "message" : "messages"}</span></span><span class="talk-time">${talkSpan(row.said)}</span></span>
        <span class="talk-open" aria-hidden="true"><${Icon} name="chevron" /></span>
        <button class="fold-toggle" type="button" aria-expanded=${open} aria-label=${`${open ? "Hide" : "Show"} the messages ${row.tag}`} onClick=${() => setOpen(!open)}>
          ${!open && html`<${TalkSaid} project=${project} said=${row.said.at(-1)} first />`}
        </button>
      </div>
      ${open && row.said.map((said, index) => html`<${TalkSaid} key=${index} project=${project} said=${said} home=${home} with=${row.name} />`)}
    </div>`;
}
