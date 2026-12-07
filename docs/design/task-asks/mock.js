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
const TaskRow = ({ id, title, state, words, age, mark, running, todo, says }) => html`
  <a class="thread-row" href="#" data-asks=${todo ? "" : null} data-quiet=${todo ? null : ""} data-says=${says ? "" : null}>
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

const Main = ({ children, bare }) => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label" data-role="lead">wsx</span><span class="bar-model">opus</span></div>
      <div class="bar-tools"><button class="icon-button" type="button" aria-label="Overview"><${Icon} name="overview" /></button></div>
    </header>
    <div class="chat">
      <div class="log-wrap"><div class="log" role="log" aria-label="Conversation with wsx" tabindex="0">${children}</div></div>
      ${!bare && html`<${Composer} placeholder="Message wsx" pills />`}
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

// The landed task's report, from the stored results of #589 and #600 (README "Summary report"). `changed` is
// written here as a worker would under the new rule; the rest is what wsx stores (log, ledger, checks).
const REPORTS = {
  589: {
    id: 589, title: "Design: threads from the owner's ping-pong problem", landed: "01:38", commit: "a7969e13", span: "10 commits · 59 files · +1258 −470",
    live: "Live since 08:18 · deploy 28738643, after 3 failed deploys", talk: 3,
    changed: [
      "A reply or an ask opens a thread; a task shows as one row.",
      "A thread opens beside the chat on a wide page and over it on a phone, with its own box.",
      "An open question shows last in the chat; For you, the tray and pushes open its thread.",
      "The TUI does the same: a row's bar opens the thread and Esc goes back.",
    ],
    checks: ["4 checks passed", "fmt, build, clippy, tests"],
    proof: [["TUI: a reload keeps scroll and link, opening a thread resets them", "cargo nextest run -p wsx a_roots_bar_opens: 1 passed"],
      ["Web chat journey after the routine and ask handler split", "python3 -B scripts/test-web-client.py --part chat: exit 0"]],
    proofMore: 2,
    left: ["Not covered by a test: tapping a routine in the tray to move the chat to its run.", "A `message <id>` mention is not drawn as a thread chip, the TUI has no To check thread, and there is no TUI capture."],
  },
  600: {
    id: 600, title: "Fix two load-timing test flakes", landed: "07:35", commit: "28738643", span: "2 commits · 4 files · +136 −23",
    live: "Live since 08:18 · deploy 28738643", talk: 2,
    changed: [
      "Two test flakes fixed at their cause; the third has none found yet.",
      "A cleanup pass no longer removes the copy of a task that is being created (the \"cannot start claude\" error).",
      "The cold-start scenario no longer races the keep-warm timer.",
      "The next failure of the 30 s detached-run timeout prints what is needed to trace it.",
    ],
    checks: ["4 checks passed", "fmt, build, clippy, tests"],
    proof: [["The task scenario on 28738643", "python3 -B scripts/scenario.py task: exit 0"]],
    proofMore: 0,
    left: ["The 30 s detached-run timeout in task_deploy_records.rs: cause unknown.", "The new-inode first-start delay on macOS (about 1.2 to 13.7 s) is an unproven hazard.",
      "Smoke failed on f322378f (\"the TUI asked no project question\"); not in this change.", "Checks 1-4 have no answer on 28738643; check 4 passed on f322378f."],
  },
};
const Fold = ({ title, note, children }) => html`
  <details class="task-section task-fold"><summary class="task-heading fold-head"><${Icon} name="chevron" />${title}${note && html`<span class="fold-note"> · ${note}</span>`}</summary>${children}</details>`;
// The sheet of a report: a short bar (number and state word, never cut), the whole title as the heading, then the blocks.
const ReportSheet = ({ id, title, state, tone, children }) => {
  const dialog = useRef();
  useEffect(() => { dialog.current.showModal(); document.activeElement.blur(); dialog.current.querySelector(".scroll").scrollTop = 0; }, []);
  return html`
    <dialog class="task-sheet" ref=${dialog} aria-label=${`#${id} ${title}`}>
      <div class="task-sheet-top"><span class="sheet-grip" aria-hidden="true"></span></div>
      <div class="page task-page">
        <${SheetBar}><span class="bar-label">#${id}</span><span class="bar-state" data-tone=${tone}>${state}</span><//>
        <div class="scroll">${children}</div>
      </div>
    </dialog>`;
};
// The top of the task sheet for a landed task: four blocks open, Messages and History folded.
const Report = ({ id }) => {
  const r = REPORTS[id];
  const shown = id === 600 ? 2 : r.left.length;
  return html`
    <${ReportSheet} id=${r.id} title=${r.title} state="Landed" tone="done">
    <section class="story" aria-label="Where this task stands">
      <h1 class="report-title">${r.title}</h1>
      <p class="story-state"><span class="mark" data-tone="done" aria-hidden="true"></span><span class="progress-health" data-tone="done">Landed</span> · <span class="progress-age">${r.landed}</span></p>
      <p class="report-facts"><code>${r.commit}</code> · ${r.span}</p>
      <p class="report-live"><${Icon} name="pass" />${r.live}</p>
    </section>
    <section class="task-section" aria-label="What changed">
      <h2 class="task-heading">What changed</h2>
      <ul class="report-list">${r.changed.map((line) => html`<li key=${line}>${line}</li>`)}</ul>
    </section>
    <section class="task-section" aria-label="Proof">
      <h2 class="task-heading">Proof</h2>
      <ul class="report-list report-proof">
        <li class="report-ok"><${Icon} name="pass" /><span><b>${r.checks[0]}</b><span class="fold-note"> · ${r.checks[1]}</span></span></li>
        ${r.proof.map(([check, command]) => html`<li key=${check}><${Icon} name="pass" /><a class="report-link" href="#" title=${command}>${check}</a></li>`)}
      </ul>
      ${r.proofMore > 0 && html`<p class="report-more">${r.proofMore} more proofs</p>`}
    </section>
    <section class="task-section" aria-label="Left open">
      <h2 class="task-heading">Left open<span class="fold-note"> · ${r.left.length}</span></h2>
      <ul class="report-list">${r.left.slice(0, shown).map((line) => html`<li key=${line}>${line}</li>`)}</ul>
      ${r.left.length > shown && html`<p class="report-more">${r.left.length - shown} more</p>`}
    </section>
    <${Fold} title="Messages" note=${r.talk} />
    <${Fold} title="History" />
    <//>`;
};

// A running task's sheet, #600 at 07:16 while its worker ran its own check-run (README "Running task").
// The label is task::status `working`; the log lines are the stored ones; the plan's lines are written here as the plan step would.
const RUN = {
  id: 600, title: "Fix two load-timing test flakes", label: "Working on build (2 of 3)", ago: "5 s ago", steps: ["plan", "build", "review"], step: 1,
  now: "wsx task check-run 1 2 3 4 2>&1 | tail -6", waits: "Its own check run: checks 1-4, then the task scenario. Its result comes after.",
  will: ["Stop the cold-start scenario racing the keep-warm timer.", "Find why a task being created loses its copy (the \"cannot start claude\" error).",
    "Name the cause of the 30 s detached-run timeout, or make its next failure name it."],
  checks: ["5 of 6 check runs passed", "the 06:56 run failed; it passed at 07:06"], talk: 2,
};
const Running = () => {
  return html`
    <${ReportSheet} id=${RUN.id} title=${RUN.title} state="Working" tone="running">
    <section class="story" aria-label="Where this task stands">
      <h1 class="report-title">${RUN.title}</h1>
      <p class="story-state"><span class="mark" data-tone="working" data-running="" aria-hidden="true"></span><span class="progress-health" data-tone="working">${RUN.label}</span> · <span class="progress-age">${RUN.ago}</span></p>
      <ol class="progress-steps" aria-label="Workflow steps">${RUN.steps.map((name, index) => html`
        <li key=${name} data-done=${index < RUN.step ? "" : null} aria-current=${index === RUN.step ? "step" : null}>${index < RUN.step && html`<${Icon} name="pass" />`}${name}</li>`)}</ol>
      <p class="progress-now">running ${RUN.now}</p>
    </section>
    <section class="task-section" aria-label="Waiting on">
      <h2 class="task-heading">Waiting on</h2>
      <p class="report-text">${RUN.waits}</p>
    </section>
    <section class="task-section" aria-label="Will deliver">
      <h2 class="task-heading">Will deliver</h2>
      <ul class="report-list">${RUN.will.map((line) => html`<li key=${line}>${line}</li>`)}</ul>
    </section>
    <section class="task-section" aria-label="Checks so far">
      <h2 class="task-heading">Checks so far</h2>
      <ul class="report-list report-proof"><li class="report-ok"><${Icon} name="pass" /><span><b>${RUN.checks[0]}</b><span class="fold-note"> · ${RUN.checks[1]}</span></span></li></ul>
    </section>
    <${Fold} title="Messages" note=${RUN.talk} />
    <${Fold} title="History" />
    <//>`;
};

// The chat after both landed: a landed task keeps its one row, its line the first line of "What changed".
const Landed = () => html`
  <${Main} bare=${screen !== "landed"}>
    <${Words} who="owner" time="08:20" text="What landed since the morning?" />
    <${Words} who="manager" author="wsx" lead time="08:21" text="Both are live. Open a row for its report." />
    <${TaskRow} id=${589} title="Design: threads from the owner's ping-pong problem" mark="done" state="Live" says words=${REPORTS[589].changed[0]} age="08:18" />
    <${TaskRow} id=${600} title="Fix two load-timing test flakes" mark="done" state="Live" says words=${REPORTS[600].changed[0]} age="08:18" />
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

const SCREENS = { chat: Chat, thread: Chat, check: Chat, foryou: ForYou, landed: Landed, report: Landed, report600: Landed, running: Landed };
const SHEETS = { thread: Question, check: Look, report: () => html`<${Report} id=${589} />`, report600: () => html`<${Report} id=${600} />`, running: Running };
const body = () => html`
  <main class="screen" id="main">${html`<${SCREENS[screen]} />`}</main>
  ${SHEETS[screen] && html`<${SHEETS[screen]} />`}`;

const App = () => {
  useEffect(() => { window.mockReady = true; }, []);
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body()}</div></div>` : html`<div class="app">${body()}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
