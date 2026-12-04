// Mockups of docs/design/task-threads.md, with the client's own components and fixture words.
// ?screen=chat|thread|mention|foryou, &wide for the two-pane layout. Run by render.mjs.
import { html, Icon, render, useEffect, useRef } from "../../../crates/wsx-web/web/lib.js";
import { Frame } from "../../../crates/wsx-web/web/bubbles.js";
import { ComposerBox } from "../../../crates/wsx-web/web/chat.js";
import { Markdown } from "../../../crates/wsx-web/web/markdown.js";
import { update } from "../../../crates/wsx-web/web/store.js";
import { TaskChip, TaskTitle, withChips } from "../../../crates/wsx-web/web/task-words.js";
import { CheckingRow, NeedRow } from "../../../crates/wsx-web/web/tasks.js";
import { SheetBar } from "../../../crates/wsx-web/web/ui.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "chat";
const wide = query.has("wide");
const PROJECT = "wsx";
const ASK = "Push settings: keep the switch per device, or remove it? I recommend removing it: the chat's own switch covers it.";
const FOLLOW = "Done: #582 builds it. Settings keeps one line that links to the chat's switch. Remove that line too?";

const CHECK = {
  id: "c171", task: 579, revision: 1, state: "open", did: "A chat opens at the first unread",
  check: "On your phone, a chat opens at the first unread message",
  where: "the live site on your phone, a chat with unread messages",
  pass_if: "It opens there without jumping",
  captures: ["after.png"], capture_sizes: [[780, 520]],
};

update({
  site: { name: "wsx", capabilities: ["task_view", "task_act", "chat_send"], panels: ["chat"] },
  projects: [{ id: PROJECT, name: "wsx" }],
  tasks: {
    [PROJECT]: {
      tasks: [
        { id: 578, title: "Double tap on a bubble", stage: "done" },
        { id: 579, title: "Open at the first unread", stage: "done" },
        { id: 581, title: "Lead chat: one row per task", stage: "working", status: { waits_on: { kind: "host" } } },
        { id: 582, title: "Push: one switch per chat", stage: "needs_you" },
      ],
    },
  },
});

const chips = withChips(PROJECT);
const Bubble = ({ who, author, tag, time, asks, found, lead, children }) => html`
  <${Frame} side=${who === "owner" ? "out" : "in"} speaker=${who} first last time=${time}
    attrs=${{ "data-asks": asks ? "" : null, "data-found": found ? "" : null, "data-in": "", "aria-label": `${author ?? "You"}, ${time}` }}
    author=${who !== "owner" && html`<p class="bubble-author" aria-hidden="true" data-role=${lead ? "lead" : null}>${author}</p>`}
    head=${tag && html`<p class="bubble-tag">${tag}</p>`}>
    ${children}
  <//>`;
const Words = (props) => html`<${Bubble} ...${props}><div class="bubble-body"><${Markdown} text=${props.text} words=${chips} prose /></div><//>`;
const Lead = (props) => html`<${Words} who="manager" author="wsx" lead ...${props} />`;
const Line = ({ children }) => html`<p class="status-line">${children}</p>`;

// A thread, under the row it grew from: how many replies, the newest words, their age.
const ThreadBar = ({ count, words, age }) => html`
  <a class="thread-bar" href="#" aria-label=${`${count} replies, open the thread`}>
    <${Icon} name="reply" /><b>${count} replies</b><span>${words}</span><span class="thread-age">${age}</span>
  </a>`;
// A thread in words (a `message <id>` mention): the first words of the row it grew from.
const ThreadChip = ({ words }) => html`<a class="task-chip thread-chip" href="#" aria-label=${`Thread: ${words}`}><${Icon} name="reply" />${words}</a>`;

// One row at the end of the chat: a thread or a task that asks the owner, or a task's folded
// event lines. A thread's row moves to the end when it asks again, and goes when answered.
const Row = ({ id, title, mark, running, state, words, age, asks, closed }) => html`
  <a class="thread-row" href="#" data-asks=${asks ? "" : null} data-closed=${closed ? "" : null}>
    <span class="thread-main">
      <span class="thread-title">
        ${id ? html`<span class="mark" data-tone=${mark} data-running=${running ? "" : null} aria-hidden="true"></span><${TaskTitle} title=${title} id=${id} />`
          : html`<${Icon} name="reply" /><span>${title}</span>`}
      </span>
      <span class="thread-line"><b>${state}</b>${words && ` · ${words}`}</span>
    </span>
    <span class="thread-age">${age}</span>
    <${Icon} name="chevron" />
  </a>`;

const draft = { error: "", upload() {}, focusField() {}, remove() {}, inline() {} };
const Composer = ({ placeholder, pills }) => {
  const field = useRef();
  return html`<${ComposerBox} draft=${draft} files=${{ attachments: [], uploads: [] }} inputRef=${field} send="Send" field=${{ placeholder, value: "", "aria-label": placeholder }}
    pills=${pills && html`
      <div class="pills" role="group" aria-label="For you, tasks">
        <button class="pill" type="button" data-kind="you" aria-label="3 for you"><${Icon} name="unchecked" /><span class="pill-count">3</span><span class="pill-label">For you</span></button>
        <button class="pill" type="button" data-kind="tasks" aria-label="2 tasks"><${Icon} name="play" /><span class="pill-count">2</span><span class="pill-label">Tasks</span></button>
      </div>`} />`;
};

const Main = ({ children }) => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label" data-role="lead">wsx</span><span class="bar-model">opus</span></div>
      <div class="bar-tools"><button class="icon-button" type="button" aria-label="Overview"><${Icon} name="overview" /></button></div>
    </header>
    <div class="chat">
      <div class="log-wrap"><div class="log" role="log" aria-label="Conversation with wsx" tabindex="0">${children}</div></div>
      <${Composer} placeholder="Message wsx" pills />
    </div>
  </div>`;

const Surfaced = () => html`<${Row} title="Push settings" state="wsx asks" words="Remove that line too?" age="1m" asks />`;

// The owner replied to the lead's question: the reply and the lead's answer went under it.
const Replied = () => html`
  <${Main}>
    <${Row} id=${579} title="Open at the first unread" mark="attention" state="Live" words="1 to check" age="9m" asks />
    <${Words} who="owner" time="13:02" text="Make the push settings simpler." />
    <${Lead} time="13:05" text=${ASK} />
    <${ThreadBar} count=${2} words="wsx: Done: #582 builds it. Remove that line too?" age="1m" />
    <${Row} id=${581} title="Lead chat: one row per task" mark="working" running state="Working" words="build · editing bubbles.js" age="now" />
    <${Line}>deploy of 3f2c1a90 succeeded: #579 live<//>
    <${Surfaced} />
  <//>`;

const Mention = () => html`
  <${Main}>
    <${Lead} time="13:05" text=${ASK} />
    <${ThreadBar} count=${2} words="wsx: Done: #582 builds it. Remove that line too?" age="9m" />
    <${Row} id=${581} title="Lead chat: one row per task" mark="working" running state="Working" words="build · editing bubbles.js" age="now" />
    <${Words} who="owner" time="13:34" text="What is left before the release?" />
    <${Bubble} who="manager" author="wsx" lead time="13:35"><div class="bubble-body"><p class="prose">
      Two answers from you: <${TaskChip} project=${PROJECT} id=${579} /> waits on your check, and <${ThreadChip} words="Push settings" /> asks one more question. I release when both are in.
    </p></div><//>
    <${Surfaced} />
  <//>`;

// A thread's sheet: the row it grew from on top, its replies, and a box that answers in it.
const Thread = () => {
  const dialog = useRef();
  useEffect(() => {
    dialog.current.showModal();
    document.activeElement.blur();
    dialog.current.querySelector(".log").scrollTop = 1e6;
  }, []);
  return html`
    <dialog class="task-sheet" ref=${dialog} aria-label="Thread: Push settings">
      <div class="task-sheet-top"><span class="sheet-grip" aria-hidden="true"></span></div>
      <div class="page task-page">
        <${SheetBar}><span class="bar-label">Push settings</span><span class="bar-state" data-tone="attention">asks you</span><//>
        <div class="chat">
          <div class="log-wrap"><div class="log" role="log" aria-label="Thread: Push settings" tabindex="0">
            <${Lead} time="13:05" text=${ASK} />
            <${Line}>2 replies<//>
            <${Words} who="owner" time="13:24" text="Remove it. One switch per chat is enough." />
            <${Lead} time="13:25" asks found text=${FOLLOW} />
          </div></div>
          <${Composer} placeholder="Reply in thread" />
        </div>
      </div>
    </dialog>`;
};

const none = () => {};
const ForYou = () => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label">For you</span><span class="bar-state">3 items</span></div>
    </header>
    <div class="scroll"><div class="reservoir foryou"><ul class="reservoir-list" aria-label="For you">
      <li class="reservoir-band" data-band="chat">wsx › wsx lead</li>
      <${NeedRow} project=${PROJECT} item=${{ kind: "ask", id: 6431, label: "Push settings: remove that line too?" }} index=${0} onActing=${none} onFailed=${none} onMention=${none} onReply=${none} onShow=${none} />
      <${CheckingRow} project=${PROJECT} item=${CHECK} index=${1} onActing=${none} onFailed=${none} onReply=${none} />
      <${NeedRow} project=${PROJECT} item=${{ kind: "ask", id: 6402, label: "Release 0.45 today?" }} index=${2} onActing=${none} onFailed=${none} onMention=${none} onReply=${none} onShow=${none} />
    </ul></div></div>
  </div>`;

const Rail = () => html`
  <aside class="rail">
    <div class="rail-head"><span class="rail-name">wsx</span></div>
    <div class="rail-body"><ul class="reservoir-list" aria-label="Home">
      ${[["For you", "3 items", screen === "foryou"], ["wsx", "wsx asks: Remove that line too?", screen !== "foryou"], ["wsx-ui", "Quiet since 11:20", false]].map(([name, words, current]) => html`
        <li class="need" key=${name}><div class="row-link list-row" aria-current=${current ? "page" : null}><span class="row-main"><span class="row-title"><span class="row-label">${name}</span></span><span class="row-context">${words}</span></span></div></li>`)}
    </ul></div>
  </aside>`;

const SCREENS = { chat: Replied, thread: Replied, mention: Mention, foryou: ForYou };
const body = () => html`
  <main class="screen" id="main">${html`<${SCREENS[screen]} />`}</main>
  ${screen === "thread" && html`<${Thread} />`}`;

const App = () => {
  // ^ The tapped For you row, marked as the client marks a row it was asked for.
  useEffect(() => {
    if (screen === "foryou") document.querySelector(".reservoir-list .need[data-key] .row-link")?.setAttribute("aria-current", "page");
    window.mockReady = true;
  }, []);
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body()}</div></div>` : html`<div class="app">${body()}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
