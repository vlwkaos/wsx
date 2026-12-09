// Mockups of docs/design/private-copy/README.md, in the client's own CSS and components, with fixture words.
// ?screen=home|chat|refused|applied|close, &wide for the rail layout. Run by render.mjs (private-chats') with this folder.
import { html, Icon, render, useEffect, useRef } from "../../../crates/wsx-web/web/lib.js";
import { Frame } from "../../../crates/wsx-web/web/bubbles.js";
import { ComposerBox } from "../../../crates/wsx-web/web/chat.js";
import { Markdown } from "../../../crates/wsx-web/web/markdown.js";
import { update } from "../../../crates/wsx-web/web/store.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "chat";
const wide = query.has("wide");
update({ site: { name: "wsx", capabilities: ["task_view", "task_act", "chat_send"], panels: ["chat"] }, projects: [{ id: "wsx", name: "wsx" }] });

const Lock = () => html`
  <svg class="icon" viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor"
    stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5.5 9h9v7h-9zM7.5 9V6.5a2.5 2.5 0 0 1 5 0V9" /></svg>`;
const Mark = () => html`<span class="private-mark" role="img" aria-label="Private chat"><${Lock} />Private</span>`;

const FILES = [
  ["M", "crates/wsx-core/src/task/chats.rs", "+30 −2"],
  ["A", "docs/notes/appointments.md", "+12"],
  ["D", "scratch/old-plan.txt", "−5"],
];
const Card = ({ refused }) => html`
  <div class="check-item" data-state="open">
    <div class="check-line">
      <div class="check-words">
        <p class="check-task">3 files changed in diary's copy · +42 −7</p>
        <ul class="copy-files" aria-label="Files">
          ${FILES.map(([kind, path, stat]) => html`<li key=${path}><span class="copy-kind">${kind}</span><span class="copy-path">${path}</span><span class="copy-stat">${stat}</span></li>`)}
        </ul>
        ${refused
          ? html`<p class="error need-error" role="alert">Not applied: main changed crates/wsx-core/src/task/chats.rs since this copy was made. Nothing in your checkout was touched. Tell diary to bring its copy up to date, or drop it.</p>`
          : html`<p class="check-state">Your checkout has not changed. Apply puts these 3 files in it, uncommitted.</p>`}
      </div>
      <span class="check-acts copy-acts">
        <button class="button button-sm" type="button" data-tone="danger">Drop</button>
        <button class="button button-sm button-primary" type="button">Apply</button>
      </span>
    </div>
  </div>`;
const Applied = () => html`
  <div class="check-item" data-state="passed">
    <div class="check-line"><div class="check-words">
      <p class="check-task">3 files applied to main · +42 −7</p>
      <p class="check-state">They are in your checkout as uncommitted changes. diary's copy is removed. Other agents can read them now.</p>
    </div></div>
  </div>`;

const Bubble = ({ who, author, tag, time, text, children }) => html`
  <${Frame} side=${who === "owner" ? "out" : "in"} speaker=${who} first last time=${time}
    attrs=${{ "data-in": "", "aria-label": `${author ?? "You"}, ${time}` }}
    author=${who !== "owner" && html`<p class="bubble-author" aria-hidden="true">${author}</p>`}
    head=${tag && html`<p class="bubble-tag">${tag}</p>`}>
    ${children ?? html`<div class="bubble-body"><${Markdown} text=${text} prose /></div>`}
  <//>`;
const draft = { error: "", upload() {}, focusField() {}, remove() {}, inline() {} };
const Composer = () => {
  const field = useRef();
  return html`<${ComposerBox} draft=${draft} files=${{ attachments: [], uploads: [] }} inputRef=${field} send="Send"
    field=${{ placeholder: "Message diary", value: "", "aria-label": "Message diary" }} />`;
};

const Close = () => {
  const dialog = useRef();
  useEffect(() => { dialog.current.showModal(); document.activeElement.blur(); }, []);
  return html`
    <dialog class="sheet" ref=${dialog} aria-labelledby="close-title">
      <h2 class="sheet-title" id="close-title">Close diary?</h2>
      <p class="field-note">3 files in diary's copy are not applied. Closing keeps no copy: apply them or drop them.</p>
      <div class="actions sheet-actions">
        <button class="button" type="button">Cancel</button>
        <button class="button" type="button" data-tone="danger">Drop</button>
        <button class="button button-primary" type="button">Apply</button>
      </div>
    </dialog>`;
};

const Chat = () => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label">diary</span><${Mark} />${screen !== "applied" && html`<span class="copy-count">3 files not applied</span>`}</div>
    </header>
    <div class="chat">
      <div class="log-wrap"><div class="log" role="log" aria-label="Conversation with diary" tabindex="0">
        <p class="status-line">Private: this chat's text stays on this Mac</p>
        <${Bubble} who="owner" time="21:02" text="Write the Thursday appointment into the notes and drop the old plan." />
        <${Bubble} who="manager" author="diary" time="21:04" text="Done in my copy of wsx: the notes file is new, the old plan is gone, and chats.rs has the reminder. Apply when you have looked." />
        <${Bubble} who="manager" author="diary" tag=${screen === "applied" ? "Applied" : "Changes"} time="21:04">
          ${screen === "applied" ? html`<${Applied} />` : html`<${Card} refused=${screen === "refused"} />`}
        <//>
      </div></div>
      <${Composer} />
    </div>
    ${screen === "close" && html`<${Close} />`}
  </div>`;

const ROWS = [
  { name: "wsx", lead: true, line: "Two tasks. Each one's messages stay under its row.", age: "2m" },
  { name: "diary", private: true, projects: "wsx", line: screen === "applied" ? "Applied 3 files to main" : "3 files not applied", age: "4m", news: true },
  { name: "research", projects: "wsx", line: "Compared the two parsers; the second is faster.", age: "1h" },
];
const Row = ({ row, current }) => html`
  <li class="row" key=${row.name}>
    <a class=${row.lead ? "row-link list-row home-row" : "row-link list-row chat-row"} href="#" aria-current=${current ? "page" : null}>
      <span class="row-main">
        <span class="row-head">
          <span class="row-work">
            ${row.news && html`<span class="news-mark" role="img" aria-label="New message"></span>`}<span class="row-label" data-role=${row.lead ? "lead" : null}>${row.name}${row.private && html`<${Mark} />`}</span>
          </span>
          <span class="time">${row.age}</span>
        </span>
        ${row.projects && html`<span class="row-projects">${row.projects}</span>`}
        <span class="row-context">${row.line}</span>
      </span>
    </a>
  </li>`;
const Rows = ({ current }) => html`<ul class="rows home-rows list" aria-label="Chats">${ROWS.map((row) => html`<${Row} row=${row} current=${row.name === current} />`)}</ul>`;
const Home = () => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Home</h1>
      <button class="icon-button new-chat" type="button" aria-label="New chat"><${Icon} name="plus" /></button></div>
    <div class="scroll"><${Rows} /></div>
  </div>`;
const Rail = () => html`
  <aside class="rail">
    <div class="rail-head"><span class="rail-name">Home</span></div>
    <div class="rail-body"><${Rows} current="diary" /></div>
  </aside>`;

const body = () => (screen === "home" && !wide ? html`<${Home} />` : html`<${Chat} />`);
const App = () => {
  useEffect(() => { window.mockReady = true; }, []);
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage"><main class="screen" id="main">${body()}</main></div></div>`
    : html`<div class="app"><main class="screen" id="main">${body()}</main></div>`;
};
render(html`<${App} />`, document.getElementById("app"));
