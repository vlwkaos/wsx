// Mockups of docs/design/task-asks/README.md, with the client's own components and fixture words.
// ?screen=chat|thread|check|foryou, &wide for the two-pane layout. Run by render.mjs.
import { html, Icon, render, useEffect, useRef } from "../../../crates/wsx-web/web/lib.js";
import { Frame } from "../../../crates/wsx-web/web/bubbles.js";
import { ComposerBox } from "../../../crates/wsx-web/web/chat.js";
import { Markdown } from "../../../crates/wsx-web/web/markdown.js";
import { update } from "../../../crates/wsx-web/web/store.js";
import { withChips } from "../../../crates/wsx-web/web/task-words.js";
import { SheetBar } from "../../../crates/wsx-web/web/ui.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "chat";
const wide = query.has("wide");
const PROJECT = "wsx";
const LAYOUTS = [
  ["A", "layout-a.svg", "One column, groups as tabs"],
  ["B", "layout-b.svg", "One list, group names as headers"],
  ["C", "layout-c.svg", "Cards in a grid"],
  ["D", "layout-d.svg", "Side menu and one pane"],
];
const SHOTS = [["layout-a.svg", "Now"], ["layout-b.svg", "Proposed, light and dark"], ["layout-d.svg", "Proposed, wide"]];

update({
  site: { name: "wsx", capabilities: ["task_view", "task_act", "chat_send"], panels: ["chat"] },
  projects: [{ id: PROJECT, name: "wsx" }],
  tasks: { [PROJECT]: { tasks: [] } },
});

const chips = withChips(PROJECT);
const Bubble = ({ who, author, time, lead, children }) => html`
  <${Frame} side=${who === "owner" ? "out" : "in"} speaker=${who} first last time=${time}
    attrs=${{ "data-in": "", "aria-label": `${author ?? "You"}, ${time}` }}
    author=${who !== "owner" && html`<p class="bubble-author" aria-hidden="true" data-role=${lead ? "lead" : null}>${author}</p>`}>
    ${children}
  <//>`;
const Words = (props) => html`<${Bubble} ...${props}><div class="bubble-body"><${Markdown} text=${props.text} words=${chips} prose /></div><//>`;

// One row per task. Quiet: the title, the state, nothing to do. Asks: what to do first, for which task.
const TaskRow = ({ id, title, state, words, age, mark, running, todo }) => html`
  <a class="thread-row" href="#" data-asks=${todo ? "" : null} data-quiet=${todo ? null : ""}>
    <span class="thread-main">
      ${todo
        ? html`<span class="thread-title thread-do"><${Icon} name="reply" /><span>#${id}: ${todo}</span></span>
            <span class="thread-line">${title}<b> · ${state}</b></span>`
        : html`<span class="thread-title"><span class="mark" data-tone=${mark} data-running=${running ? "" : null} aria-hidden="true"></span><span>${title} #${id}</span></span>
            <span class="thread-line"><b>${state}</b>${words && ` · ${words}`}</span>`}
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

// The chat: the lead says only what the rows cannot; quiet rows stay where the task began;
// the rows that need the owner are at the end, the newest ask last.
const Chat = () => html`
  <${Main}>
    <${Words} who="owner" time="09:40" text="What is left on the settings work?" />
    <${Words} who="manager" author="wsx" lead time="09:41" text="Two tasks need you, #598 and #601. My pick is in the thread of #598." />
    <${TaskRow} id=${581} title="Lead chat: one row per task" mark="working" running state="Working" words="build" age="now" />
    <${TaskRow} id=${579} title="Open at the first unread" mark="done" state="Live" words="all checked" age="9m" />
    <${TaskRow} id=${601} title="Settings mockups" state="asks you" age="2h" todo="look at the settings mockups" />
    <${TaskRow} id=${598} title="Settings page layout" state="asks you" age="5m" todo="pick 4 layout choices" />
  <//>`;

// A task's thread: the ask whole (words, pictures, options), the lead's one line, one box to answer in.
const Sheet = ({ label, state, children, placeholder }) => {
  const dialog = useRef();
  useEffect(() => {
    dialog.current.showModal();
    document.activeElement.blur();
    dialog.current.querySelector(".log").scrollTop = 0;
  }, []);
  return html`
    <dialog class="task-sheet" ref=${dialog} aria-label=${label}>
      <div class="task-sheet-top"><span class="sheet-grip" aria-hidden="true"></span></div>
      <div class="page task-page">
        <${SheetBar}><span class="bar-label">${label}</span><span class="bar-state" data-tone="attention">${state}</span><//>
        <div class="chat">
          <div class="log-wrap"><div class="log" role="log" aria-label=${label} tabindex="0">${children}</div></div>
          <${Composer} placeholder=${placeholder} />
        </div>
      </div>
    </dialog>`;
};

const Question = () => html`
  <${Sheet} label="#598 Settings page layout" state="pick one" placeholder="Reply in thread">
    <${Bubble} who="manager" author="#598" time="09:30">
      <div class="bubble-body">
        <p class="prose">Four layouts for the settings page. Pick one; the build starts at once.</p>
        <div class="ask-options" role="group" aria-label="Options">${LAYOUTS.map(([key]) => html`<button type="button" key=${key}>${key}</button>`)}</div>
        <div class="ask-pics">${LAYOUTS.map(([key, file, words]) => html`
          <figure key=${key}><img src=${file} alt=${`Layout ${key}`} /><figcaption><b>${key}</b> ${words}</figcaption></figure>`)}</div>
      </div>
    <//>
    <${Words} who="manager" author="wsx" lead time="09:41" text="I recommend B: the group names are enough, and it fits a phone." />
  <//>`;

const Look = () => html`
  <${Sheet} label="#601 Settings mockups" state="to check" placeholder="Reply in thread">
    <${Bubble} who="manager" author="#601" time="07:55">
      <div class="bubble-body">
        <p class="prose">Look at the three settings mockups, then pass, fail or reply on each.</p>
        <div class="ask-item">
          <p>The settings page reads as one list on a phone</p>
          <div class="ask-pics">${SHOTS.slice(0, 2).map(([file, words]) => html`<figure key=${file}><img src=${file} alt=${words} /><figcaption>${words}</figcaption></figure>`)}</div>
          <p class="pass-if">Passes if no setting needs a sideways scroll</p>
          <div class="ask-do"><button type="button">Reply</button><button type="button" data-tone="danger">Fail</button><button type="button" data-tone="accent">Pass</button></div>
        </div>
        <div class="ask-item">
          <p>The wide page keeps the groups visible</p>
          <div class="ask-pics">${SHOTS.slice(2).map(([file, words]) => html`<figure key=${file}><img src=${file} alt=${words} /><figcaption>${words}</figcaption></figure>`)}</div>
          <p class="pass-if">Passes if every group name shows without a tap</p>
          <div class="ask-do"><button type="button">Reply</button><button type="button" data-tone="danger">Fail</button><button type="button" data-tone="accent">Pass</button></div>
        </div>
      </div>
    <//>
  <//>`;

// For you: one row per task that needs the owner, its first words what to do; a tap opens its thread.
const ForYou = () => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label">For you</span><span class="bar-state">3 tasks</span></div>
    </header>
    <div class="scroll"><div class="reservoir foryou"><ul class="reservoir-list" aria-label="For you">
      <li class="reservoir-band" data-band="chat">wsx › wsx lead</li>
      ${[["#598: pick 4 layout choices", "Settings page layout · 5m"], ["#601: look at the settings mockups", "2 to check · 2h"], ["#483: approve the release", "Release 0.45 · 1 d"]].map(([label, words]) => html`
        <li class="need" key=${label}><a class="row-link list-row" href="#"><span class="row-main"><span class="row-title"><span class="row-label">${label}</span></span><span class="row-context">${words}</span></span></a></li>`)}
    </ul></div></div>
  </div>`;

const Rail = () => html`
  <aside class="rail">
    <div class="rail-head"><span class="rail-name">wsx</span></div>
    <div class="rail-body"><ul class="reservoir-list" aria-label="Home">
      ${[["For you", "3 tasks", screen === "foryou"], ["wsx", "#598: pick 4 layout choices", screen !== "foryou"], ["wsx-ui", "Quiet since 11:20", false]].map(([name, words, current]) => html`
        <li class="need" key=${name}><div class="row-link list-row" aria-current=${current ? "page" : null}><span class="row-main"><span class="row-title"><span class="row-label">${name}</span></span><span class="row-context">${words}</span></span></div></li>`)}
    </ul></div>
  </aside>`;

const SCREENS = { chat: Chat, thread: Chat, check: Chat, foryou: ForYou };
const SHEETS = { thread: Question, check: Look };
const body = () => html`
  <main class="screen" id="main">${html`<${SCREENS[screen]} />`}</main>
  ${SHEETS[screen] && html`<${SHEETS[screen]} />`}`;

const App = () => {
  useEffect(() => { window.mockReady = true; }, []);
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body()}</div></div>` : html`<div class="app">${body()}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
