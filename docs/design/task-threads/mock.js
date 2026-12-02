// Mockups of docs/design/task-threads.md, with the client's own components and fixture words.
// ?screen=chat|thread|foryou|asked, &wide for the two-pane layout. Run by render.mjs.
import { html, Icon, render, useEffect, useRef } from "../../../crates/wsx-web/web/lib.js";
import { Frame } from "../../../crates/wsx-web/web/bubbles.js";
import { ComposerBox } from "../../../crates/wsx-web/web/chat.js";
import { CheckRow } from "../../../crates/wsx-web/web/checks.js";
import { Markdown } from "../../../crates/wsx-web/web/markdown.js";
import { update } from "../../../crates/wsx-web/web/store.js";
import { TaskTitle } from "../../../crates/wsx-web/web/task-words.js";
import { CheckingRow, NeedRow } from "../../../crates/wsx-web/web/tasks.js";
import { SheetBar } from "../../../crates/wsx-web/web/ui.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "chat";
const wide = query.has("wide");
const PROJECT = "wsx";
const QUESTION = "Settings also has a push switch per device. Keep it, or remove it?\n\nI recommend removing it: the chat's switch covers the same case.";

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

const Bubble = ({ who, author, tag, time, asks, found, lead, children }) => html`
  <${Frame} side=${who === "owner" ? "out" : "in"} speaker=${who} first last time=${time}
    attrs=${{ "data-asks": asks ? "" : null, "data-found": found ? "" : null, "data-in": "", "aria-label": `${author ?? "You"}, ${time}` }}
    author=${who !== "owner" && html`<p class="bubble-author" aria-hidden="true" data-role=${lead ? "lead" : null}>${author}</p>`}
    head=${tag && html`<p class="bubble-tag">${tag}</p>`}>
    ${children}
  <//>`;
const Words = (props) => html`<${Bubble} ...${props}><div class="bubble-body"><${Markdown} text=${props.text} prose /></div><//>`;
const Line = ({ children }) => html`<p class="status-line">${children}</p>`;

// A thread folded to its row, where the task started: the state, then the newest words.
const ThreadRow = ({ id, title, mark, running, state, words, age, asks, closed }) => html`
  <a class="thread-row" href="#" data-asks=${asks ? "" : null} data-closed=${closed ? "" : null}>
    <span class="thread-main">
      <span class="thread-title"><span class="mark" data-tone=${mark} data-running=${running ? "" : null} aria-hidden="true"></span><${TaskTitle} title=${title} id=${id} /></span>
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
        <button class="pill" type="button" data-kind="you" aria-label="2 for you"><${Icon} name="unchecked" /><span class="pill-count">2</span><span class="pill-label">For you</span></button>
        <button class="pill" type="button" data-kind="tasks" aria-label="2 tasks"><${Icon} name="play" /><span class="pill-count">2</span><span class="pill-label">Tasks</span></button>
      </div>`} />`;
};

const LeadChat = () => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label" data-role="lead">wsx</span><span class="bar-model">opus</span></div>
      <div class="bar-tools"><button class="icon-button" type="button" aria-label="Overview"><${Icon} name="overview" /></button></div>
    </header>
    <div class="chat">
      <div class="log-wrap"><div class="log" role="log" aria-label="Conversation with wsx" tabindex="0">
        <${ThreadRow} id=${578} title="Double tap on a bubble" mark="muted" state="Done" words="landed, checks passed" age="3h" closed />
        <${Words} who="owner" time="13:02" text="A chat should open where I left off." />
        <${ThreadRow} id=${579} title="Open at the first unread" mark="attention" state="Live" words="1 to check" age="9m" asks />
        <${Words} who="owner" time="13:40" text="Make the lead chat easier to follow. And the push settings have too many switches." />
        <${Words} who="manager" author="wsx" lead time="13:41" text="Two tasks. Each one's messages stay under its row." />
        <${ThreadRow} id=${581} title="Lead chat: one row per task" mark="working" running state="Working" words="build · editing bubbles.js" age="now" />
        <${ThreadRow} id=${582} title="Push: one switch per chat" mark="attention" state="Asks you" words="Keep the per-device switch, or remove it?" age="4m" asks />
        <${Line}>deploy of 3f2c1a90 succeeded: #579 live<//>
      </div></div>
      <${Composer} placeholder="Message wsx" pills />
    </div>
  </div>`;

// The task's sheet is its thread: the same bar and actions, then the task's log as messages, and
// a composer that writes to the task while it is open.
const Sheet = ({ label, children }) => {
  const dialog = useRef();
  useEffect(() => {
    dialog.current.showModal();
    document.activeElement.blur();
    dialog.current.querySelector(".log").scrollTop = 1e6;
  }, []);
  return html`
    <dialog class="task-sheet" ref=${dialog} aria-label=${label}>
      <div class="task-sheet-top"><span class="sheet-grip" aria-hidden="true"></span></div>
      <div class="page task-page">${children}</div>
    </dialog>`;
};
const Bar = ({ title, id, state, tone }) => html`
  <${SheetBar}>
    <span class="bar-label">${title}</span><span class="bar-model">#${id}</span><span class="bar-state" data-tone=${tone}>${state}</span>
  <//>`;

const Thread = () => html`
  <${Sheet} label="Task #582">
    <${Bar} title="Push: one switch per chat" id=${582} state="asks you" tone="attention" />
    <div class="chat">
      <div class="actions thread-actions"><button class="button" type="button">Take over</button></div>
      <div class="log-wrap"><div class="log" role="log" aria-label="Task #582" tabindex="0">
        <${Words} who="manager" author="wsx" lead tag="Task" time="13:41" text="The push settings have too many switches: give each chat one switch." />
        <${Words} who="peer" author="Worker" time="13:48" text="Plan: one switch in the chat's ⋯ menu; Settings keeps one line that links to it." />
        <${Words} who="owner" time="13:52" text="Go. One tap to turn a chat off." />
        <${Line}>build started<//>
        <${Words} who="peer" author="Worker" time="13:55" text="The switch is in the ⋯ menu and turns a chat off in one tap." />
        <${Words} who="peer" author="Worker" time="13:58" asks found text=${QUESTION} />
      </div></div>
      <${Composer} placeholder="Reply to #582" />
    </div>
  <//>`;

const Asked = () => html`
  <${Sheet} label="Task #579">
    <${Bar} title="Open at the first unread" id=${579} state="1 to check" tone="attention" />
    <div class="chat">
      <div class="log-wrap"><div class="log" role="log" aria-label="Task #579" tabindex="0">
        <${Words} who="peer" author="Worker" time="13:20" text="A chat now opens at the first unread message. The capture is below; the jump needs your phone." />
        <${Line}>4 of 4 checks passed · landed at 3f2c1a90<//>
        <${Line}>deploy of 3f2c1a90 succeeded: #579 live<//>
        <${Frame} side="in" speaker="manager" first last time="14:12" attrs=${{ class: "bubble check-bubble", "data-in": "", "aria-label": "To check, 14:12" }}
          head=${html`<p class="bubble-tag">To check</p>`}>
          <${CheckRow} project=${PROJECT} item=${CHECK} onReply=${() => {}} tag="div" />
        <//>
      </div></div>
    </div>
  <//>`;

const none = () => {};
const ForYou = () => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label">For you</span><span class="bar-state">3 items</span></div>
    </header>
    <div class="scroll"><div class="reservoir foryou"><ul class="reservoir-list" aria-label="For you">
      <li class="reservoir-band" data-band="chat">wsx › wsx lead</li>
      <${NeedRow} project=${PROJECT} item=${{ kind: "waiting", task: 582, title: "Push: one switch per chat", status: { label: "Asks you" }, flow: { phrase: "Keep the per-device switch, or remove it?" } }} index=${0} onActing=${none} onFailed=${none} onMention=${none} onReply=${none} onShow=${none} />
      <${NeedRow} project=${PROJECT} item=${{ kind: "ask", id: 6402, label: "Release 0.45 today?" }} index=${1} onActing=${none} onFailed=${none} onMention=${none} onReply=${none} onShow=${none} />
      <${CheckingRow} project=${PROJECT} item=${CHECK} index=${2} onActing=${none} onFailed=${none} onReply=${none} />
    </ul></div></div>
  </div>`;

const Rail = () => html`
  <aside class="rail">
    <div class="rail-head"><span class="rail-name">wsx</span></div>
    <div class="rail-body"><ul class="reservoir-list" aria-label="Home">
      ${[["For you", "3 items", screen === "foryou"], ["wsx", "Two tasks. Each one's messages stay under its row.", screen !== "foryou"], ["wsx-ui", "Quiet since 11:20", false]].map(([name, words, current]) => html`
        <li class="need" key=${name}><div class="row-link list-row" aria-current=${current ? "page" : null}><span class="row-main"><span class="row-title"><span class="row-label">${name}</span></span><span class="row-context">${words}</span></span></div></li>`)}
    </ul></div>
  </aside>`;

const body = () => html`
  <main class="screen" id="main">${screen === "foryou" ? html`<${ForYou} />` : html`<${LeadChat} />`}</main>
  ${screen === "thread" && html`<${Thread} />`}${screen === "asked" && html`<${Asked} />`}`;

const App = () => {
  // ^ The tapped For you row, marked as the client marks a row it was asked for.
  useEffect(() => {
    if (screen === "foryou") document.querySelector(".reservoir-list .need[data-key] .row-link")?.setAttribute("aria-current", "page");
    window.mockReady = true;
  }, []);
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body()}</div></div>` : html`<div class="app">${body()}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
