// The manager chat as messages: one bubble per owner message and manager reply, each with its
// author and time, task changes as muted lines, one each, and the manager's replies to them as
// lines under its name (docs/web-client-tasks.md "Project screen").
import { ago, clock, html, Icon, short, useState } from "./lib.js";
import { Markdown } from "./markdown.js";
import { Attachments } from "./chat.js";
import { Quote } from "./reply.js";
import { TaskChip, withChips } from "./task-words.js";
import { checkQuote, CheckRow } from "./checks.js";
import { can, chatPlace, sessionLink, shows, state } from "./store.js";

// Bubbles of one author closer together than this read as one group.
const GROUP_MS = 5 * 60_000;

// ^ A line's leading task: the chip, and the words after it (wsx-core `chat_rows` sets `task`
// only on a line that starts with it).
const leading = (row) => row.task != null && row.text.startsWith(`#${row.task} `) ? row.text.slice(`#${row.task}`.length) : null;

// The conversation in time order: the chat route's rows, which wsx-core `chat_rows` classifies
// (kind, author and name, tag, quiet replies, asks, post, quote), with the
// To check items at the time each was added and the pending approvals each reply carries
// (docs/web-client-tasks.md "Project screen").
// `asks`: the ids of the open questions in the newest read (wsx-core `open_asks`), also for
// rows an earlier read brought.
// `now`: what is whole in the newest read, laid over rows an earlier one brought: each unanswered
// message's state (`states`), the places a running turn holds one in (`reading`, a thread's key
// or null for the main chat) and the open threads.
export function conversation(entries, approvals = [], checks = [], asks = [], marks = [], { states = {}, reading = [], threads = [] } = {}) {
  const open = new Map(threads.map((row) => [row.key, row.thread_state]));
  const read = (row) => ({
    ...row, at: row.unix_ms, asks: row.id != null && asks.includes(row.id),
    message_state: row.author === "owner" ? states[row.id] : undefined,
    // ^ A thread that left the list waits for the lead no more.
    thread_state: row.thread_state === "lead_working" ? open.get(row.key) ?? "done" : row.thread_state,
    reading: reading.includes(row.key),
    approvals: row.approvals && approvals.filter((item) => row.approvals.includes(item.approval)),
  });
  const rows = entries.map(read);
  // ^ What is open now, placed by the server (wsx-core `thread::open_now`) and whole in every
  // read, so an answered one goes. A mark takes the place of the row it names.
  const items = new Map(checks.map((item) => [item.id, item]));
  for (const mark of marks) {
    if (mark.check_item) {
      const item = items.get(mark.check_item);
      if (item) rows.push({ ...mark, kind: "check", at: item.added_unix_ms, item });
      continue;
    }
    // ^ A task has one row: its root takes the place of the task's newest line.
    const root = mark.turn && !mark.thread;
    const at = rows.findLastIndex((row) => row.key === mark.key || (mark.id != null && row.id === mark.id && row.thread === mark.thread)
      || (root && (row.kind === "line" || row.post) && row.task === mark.task));
    const marked = { ...read(mark), kind: !mark.turn ? mark.kind : root ? "need" : "ask", post: false };
    if (at < 0) rows.push(marked); else rows[at] = { ...rows[at], ...marked, at: rows[at].at };
  }
  rows.sort((left, right) => left.at - right.at);
  // ^ Quiet replies in a row name the manager once.
  rows.forEach((row, index) => {
    const before = rows[index - 1];
    if (row.kind === "quiet") row.first = !(before?.kind === "quiet" && row.at - before.at < GROUP_MS);
  });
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
    row.first = !(before && bubble(before) && before.author === row.author && row.at - before.at < GROUP_MS);
  });
  // ^ From the end, so each bubble meets the next one of the chat once.
  let next = null;
  for (let at = rows.length - 1; at >= 0; at--) {
    const row = rows[at];
    if (!bubble(row)) continue;
    // ^ A message that stands elsewhere than the next one says so itself.
    row.last = !(next?.author === row.author && next.message_state === row.message_state && Math.floor(next.at / 60_000) === Math.floor(row.at / 60_000));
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
const MESSAGE_WORDS = { waiting: "Sent", read: "Read" };
const MessageMark = ({ state }) => html`
  <svg class="message-mark" data-state=${state} viewBox="0 0 20 20" aria-hidden="true">
    <circle cx="10" cy="10" r="7.5" />
    <path d="M6.5 10.2 9 12.7l4.5-5" />
  </svg>`;

// ^ Another project's manager keeps one of the `color-peer-N` colors, from its project
// (docs/web-themes.md "Tokens").
const PEER_COLORS = 4;
const peerColor = (project) => {
  let hash = 0;
  for (const char of project) hash = (hash * 31 + char.codePointAt(0)) >>> 0;
  return hash % PEER_COLORS + 1;
};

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

// The approvals a manager reply asked for, as one small tag each under the bubble: it opens the
// For you list at that approval's row (docs/web-client-tasks.md
// "Project screen"). A decided approval is no longer in `items`, so its tag goes.
const NeedTags = ({ items, onShow }) => items.map((item) => html`
  <button class="bubble-need" type="button" key=${item.approval} onClick=${() => onShow(item.approval)} aria-label=${`Show in For you: ${item.label}`}>
    <span>Your turn: ${item.label}</span>
  </button>`);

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
const Author = ({ name, target }) => target
  ? html`<a class="bubble-author" href=${`#/c/${encodeURIComponent(target)}`} aria-label=${`Open chat ${target}`}>${name}</a>`
  : html`<p class="bubble-author" aria-hidden="true" data-role="lead">${name}</p>`;

// One message. `home` turns its text runs into task chips; a message of another project's chat
// reads its bare `#n` as that project's task.
export function Bubble({ project, row, words: home, fresh, onNeed, link }) {
  const out = row.author === "owner";
  const own = row.author === "manager";
  const peer = row.author.startsWith("peer:") ? row.author.slice(5) : null;
  const { words, target } = speakerWords(project, peer, home);
  const id = `bubble-${row.key}`;
  const stands = MESSAGE_WORDS[row.message_state];
  // ^ A post with a level (`wsx task post --level warn|bad`) says it in its tag (docs/web-client-tasks.md "Task notifications").
  const tag = row.level ? (row.level === "bad" ? "Bad" : "Warn") : row.tag;
  // ^ In a chat's small space the stand-in mark is an icon; an asking reply is set off by its border, and its words are in the aria-label.
  const mark = row.provisional ? ["unchecked", "Stand-in, not checked"] : null;
  // ^ A message quotes an earlier one in the owner's format (docs/tasks.md "Chat host").
  const quoted = row.quoted != null && html`<${Quote} quote=${row.quoted} id=${row.quoted_id} check=${row.quoted_check} project=${project} />`;
  const body = out
    ? html`<div class="bubble-body" id=${id}>${quoted}${row.text && html`<p class="prose">${words ? words(row.text) : row.text}</p>`}</div><${Attachments} files=${row.attachments} />`
    : html`<div class="bubble-body" id=${id}>${quoted}<${Markdown} text=${row.text} files=${row.attachments} words=${words} relative=${relativeOf(project)} prose /></div>
      <${Attachments} files=${row.attachments} />
      ${onNeed && row.approvals?.length > 0 && html`<${NeedTags} items=${row.approvals} onShow=${onNeed} />`}`;
  // ^ `link`: a thread root's bar, or the way into the thread of an open ask (threads.js `ThreadLink`).
  const attrs = {
    "data-peer": peer == null ? null : peerColor(peer), "data-fresh": fresh ? "" : null,
    "data-at": row.pending ? null : row.at, "data-key": row.key, "data-in": out || row.pending ? null : "",
    "data-quote": row.quote ?? null, "data-id": row.quote != null ? row.id ?? null : null,
    "data-pending": row.pending ? "" : null, "data-asks": row.asks ? "" : null, "data-routine": row.post ? "" : null, "data-level": row.level ?? null,
    "aria-label": `${row.name}${own ? ", lead" : ""}, ${clock(row.at)}${stands ? `, ${stands}` : ""}${row.asks ? ", Your turn" : row.level ? `, ${tag}` : row.post ? ", Routine" : ""}`,
  };
  return html`
    <${Frame} side=${out ? "out" : "in"} speaker=${peer == null ? row.author : "peer"} first=${row.first} last=${row.last}
      time=${row.pending ? "Sending…" : html`${clock(row.at)}${stands && html`<${MessageMark} state=${row.message_state} />`}`} attrs=${attrs}
      author=${!out && (row.first || target) && html`<${Author} name=${row.name} target=${target} />`}
      head=${html`${mark && html`<p class="bubble-tag" role="img" aria-label=${mark[1]} title=${mark[1]}><${Icon} name=${mark[0]} /></p>`}${tag && html`<p class="bubble-tag">${tag}</p>`}`}>
      ${body}${link}
    <//>`;
}

// A To check item in the chat: from the manager, with what to check, its capture and Try, Fail,
// Skip and Pass, or its result once decided (checks.js `CheckRow`). It counts as a new message.
export function CheckBubble({ project, row, names, fresh, onReply, link }) {
  const attrs = {
    class: "bubble check-bubble", "data-fresh": fresh ? "" : null, "data-at": row.at, "data-key": row.key, "data-in": "",
    "data-quote": checkQuote(row.item), "data-id": row.item.id, "aria-label": `${names.lead}, lead, to check, ${clock(row.at)}`,
  };
  return html`
    <${Frame} side="in" speaker="manager" first last time=${clock(row.at)} attrs=${attrs}
      author=${html`<p class="bubble-author" aria-hidden="true" data-role="lead">${names.lead}</p>`} head=${html`<p class="bubble-tag">To check</p>`}>
      <${CheckRow} project=${project} item=${row.item} onReply=${onReply} tag="div" />${link}
    <//>`;
}

// Whether the lead's own bubble is the last row of the chat, with no other speaker's row after
// it: the typing bubble then joins it and leaves out the name (an owner message, even one still
// sending, puts the name back).
// The header's second line while the lead is stopped or typing, a deploy or release runs
// (`running`, wsx-core `ledger::running_deploy`) or a usage limit pauses the lead
// (`chat::paused_until`); nothing otherwise.
export const managerState = (chat, typing, stopped, running, now) => (typing ? "typing" : stopped ? "stopped" : running ? runningWords(running, now)
  : chat?.paused_until ? `paused until ${chat.paused_until}` : "");

// "deploying 7f1d963c · 7m"; the minutes from the first full one (the TUI's `deploy_words`).
function runningWords({ kind, commit, since_unix_ms }, now) {
  const minutes = Math.floor((now - since_unix_ms) / 60_000);
  return `${kind === "release" ? "releasing" : "deploying"} ${short(commit)}${minutes > 0 ? ` · ${minutes}m` : ""}`;
}
export const leadSpeaksLast = (rows) => rows.at(-1)?.kind === "message" && rows.at(-1).author === "manager";

// The manager writes: three dots, still where the user asked for less motion. `line` is the last
// line it wrote this turn (`activity` of the chat, not a tool step), one muted line before the
// dots. `joined`: its last bubble is right above, so the name is not said again.
export const Dots = () => html`<span class="typing-dot" aria-hidden="true"></span><span class="typing-dot" aria-hidden="true"></span><span class="typing-dot" aria-hidden="true"></span>`;
export const Typing = ({ name, line, joined }) => html`
  <article class="bubble" data-side="in" data-speaker="manager" data-first=${joined ? null : ""} data-last="" role="status">
    ${!joined && html`<${Author} name=${name} />`}
    <div class="bubble-box typing"><span class="visually-hidden">${name} is typing</span>${line && html`<span class="typing-line">${line}</span>`}<${Dots} /></div>
  </article>`;

// A task's marks in a muted row (wsx-core `Token`): its `#n` link, its new state as a status chip
// in the tone `status::tone` names, and how many checks passed. Built by wsx-core from the
// event's facts: this only draws them.
export const Tokens = ({ project, tokens }) => tokens.map((token) => html`
  <span class="token" key=${token.task}>
    <${TaskChip} project=${project} id=${token.task} />
    ${token.state && html`${" "}<span class="state-chip" data-tone=${token.tone ?? null}>${token.state}</span>`}
    ${token.checks && html`${" "}<span class="state-chip" data-tone=${token.checks[0] < token.checks[1] ? "danger" : null}>${token.checks[0]} of ${token.checks[1]} checks</span>`}
  </span>`);

// One task change in a muted line: its marks when the event says the new state (the task's link
// and its status chip), else its task's chip and its words as plain text ("#2 stalled",
// "Approved land #3").
export function StatusLine({ project, row, fresh }) {
  const rest = leading(row);
  const body = row.tokens?.length > 0 ? html`<${Tokens} project=${project} tokens=${row.tokens} />`
    : rest != null ? html`<${TaskChip} project=${project} id=${row.task} />${rest}` : row.text;
  // ^ A landed task says what changed (wsx-core `note_landed`).
  return html`<p class="status-line" data-id=${row.id ?? null} data-fresh=${fresh ? "" : null}>${body}${row.note && html` <span class="status-note">${row.note}</span>`}</p>`;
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
  const attrs = { class: "bubble ask-bubble", "data-fresh": fresh ? "" : null, "data-at": row.at, "data-key": row.key, "data-in": "", "aria-label": `${row.name}, your turn, ${clock(row.at)}` };
  return html`
    <${Frame} side="in" speaker="manager" first last time=${clock(row.at)} attrs=${attrs}
      author=${html`<p class="bubble-author" aria-hidden="true">${row.name}</p>`} head=${html`<p class="bubble-tag">Your turn</p>`}>
      <div class="bubble-body"><${Markdown} text=${row.turn.text || row.turn.line} files=${row.attachments} words=${words} relative=${relativeOf(project)} prose /></div>
      <${Attachments} files=${row.attachments} />
      ${children}
    <//>`;
}

// The manager's reply to events or to another chat: a muted line under its name, the marks of the
// events it answers first, then its words in full when it is one sentence, else its first
// sentence and More.
export function QuietReply({ project, row, words, fresh, link }) {
  const [open, setOpen] = useState(false);
  // ^ Its first sentence (wsx-core `first_sentence`, none when that is all of it), never cut inside.
  const whole = open || row.first_sentence == null;
  return html`
    <article class="reply-line" data-speaker="manager" data-fresh=${fresh ? "" : null} data-key=${row.key} data-at=${row.at} aria-label=${`${row.name}, lead, ${clock(row.at)}`}>
      ${row.first && html`<${Author} name=${row.name} />`}
      ${row.tokens?.length > 0 && html`<p class="reply-tokens"><${Tokens} project=${project} tokens=${row.tokens} /></p>`}
      ${open
        ? html`<div class="reply-text reply-open"><${Markdown} text=${row.text} words=${words} relative=${relativeOf(project)} prose /></div>`
        : html`<p class="reply-text">${whole ? row.text : row.first_sentence}${!whole && html` <button class="link-action" type="button" onClick=${() => setOpen(true)}>More</button>`}</p>`}
      ${link}
    </article>`;
}

// The other chat's name, on the card's head and over its open messages: a link to `chat`, plain without one.
const TalkName = ({ name, chat }) => chat
  ? html`<a class="talk-name" href=${`#/c/${encodeURIComponent(chat)}`} aria-label=${`Open chat ${chat}`}>${name}</a>`
  : html`<span class="talk-name">${name}</span>`;

// What the lead and another chat said to each other: a rounded card under the bubbles and over the
// muted lines, "Talked to <chat>" with the chat's name in its color, the time and a chevron, then the
// newest message's first line; a tap on the name opens that chat, a tap anywhere else on the card
// shows each message under its writer's name (`row.said`), another closes them.
// ^ The name is a link, so it sits beside the toggle, not in it; the toggle's area covers the card.
export function TalkLine({ project, row, words: home, all = false }) {
  const [opened, setOpen] = useState(false);
  const open = opened || all;
  const newest = row.said.at(-1);
  const peer = row.author?.startsWith("peer:") ? row.author.slice(5) : null;
  const chat = peerChat(peer);
  const cut = row.name ? row.tag.lastIndexOf(row.name) : -1;
  const tag = cut < 0 ? row.tag : html`${row.tag.slice(0, cut)}<${TalkName} name=${row.name} chat=${chat} />${row.tag.slice(cut + row.name.length)}`;
  return html`
    <div class="fold talk" data-talk data-peer=${peer ? peerColor(peer) : null} data-key=${row.key} data-at=${row.at}>
      <div class="talk-bar">
        <span class="talk-head"><span class="fold-count">${tag}</span><span class="talk-time">${clock(row.at)}</span></span>
        <span class="talk-open" aria-hidden="true"><${Icon} name="chevron" /></span>
        <button class="fold-toggle" type="button" aria-expanded=${open} aria-label=${`${open ? "Hide" : "Show"} the messages with ${row.name}`} onClick=${() => setOpen(!open)}>
          ${!open && html`<span class="talk-preview">${!newest.peer && html`<span class="talk-writer" data-role="lead">${newest.name}</span> `}${newest.text.split("\n").find((line) => line.trim())}</span>`}
        </button>
      </div>
      ${open && row.said.map((said, index) => {
        const { words } = speakerWords(project, said.peer, home);
        return html`<div class="reply-text reply-open" key=${index}>
          ${said.peer ? html`<span class="talk-name" data-role="lead">${said.name}</span>` : html`<p class="bubble-author" data-role="lead">${said.name}</p>`}
          <${Markdown} text=${said.text} words=${words} relative=${relativeOf(project)} prose />
        </div>`;
      })}
    </div>`;
}
