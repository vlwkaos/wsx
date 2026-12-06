// Mockups of docs/design/private-chats/README.md, in the client's own CSS and row markup, with fixture words.
// ?screen=new|remote|home|chat, &wide for the rail layout. Run by render.mjs.
import { html, Icon, render, useEffect, useRef } from "../../../crates/wsx-web/web/lib.js";
import { Frame } from "../../../crates/wsx-web/web/bubbles.js";
import { ComposerBox } from "../../../crates/wsx-web/web/chat.js";
import { Markdown } from "../../../crates/wsx-web/web/markdown.js";
import { update } from "../../../crates/wsx-web/web/store.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "home";
const wide = query.has("wide");
update({ site: { name: "wsx", capabilities: ["task_view", "task_act", "chat_send"], panels: ["chat"] }, projects: [{ id: "wsx", name: "wsx" }] });

// ^ The one new icon (`ICONS.lock` of lib.js once built).
const Lock = () => html`
  <svg class="icon" viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor"
    stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5.5 9h9v7h-9zM7.5 9V6.5a2.5 2.5 0 0 1 5 0V9" /></svg>`;
const Mark = () => html`<span class="private-mark" role="img" aria-label="Private chat"><${Lock} />Private</span>`;

const ROWS = [
  { name: "wsx", lead: true, line: "Two tasks. Each one's messages stay under its row.", age: "2m" },
  { name: "diary", private: true, projects: "wsx", line: "Nothing needs you", age: "9m", news: true },
  { name: "research", projects: "wsx", line: "Compared the two parsers; the second is faster.", age: "1h" },
  { name: "wsx-ui", projects: "wsx", line: "Quiet since 11:20", age: "3h" },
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

const Home = ({ sheet }) => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Home</h1>
      <button class="icon-button new-chat" type="button" aria-label="New chat"><${Icon} name="plus" /></button></div>
    <div class="scroll"><${Rows} /></div>
    ${sheet}
  </div>`;

const NewChat = ({ remote }) => {
  const dialog = useRef();
  useEffect(() => { dialog.current.showModal(); document.activeElement.blur(); }, []);
  return html`
    <dialog class="sheet" ref=${dialog} aria-labelledby="new-chat-title">
      <form noValidate onSubmit=${(event) => event.preventDefault()}>
        <h2 class="sheet-title" id="new-chat-title">New chat</h2>
        <label class="field">Project
          <select class="input" name="project"><option>wsx</option></select>
        </label>
        <label class="field">Name
          <input class="input" type="text" name="name" value="diary" maxlength="24" autocomplete="off" />
          <span class="field-note">Lower case, a space becomes -.</span>
        </label>
        <label class="field">Goal (optional)
          <textarea class="input" name="goal" rows="2" placeholder="What the chat is for"></textarea>
        </label>
        <label class="field">Agent
          <select class="input" name="agent" value=${remote ? "" : "local"}>
            <option value="">Default (Claude Opus)</option>
            <option value="local" selected=${!remote}>local-model · llama-wsx/lfm3-1.7b</option>
          </select>
        </label>
        <div class="options">
          <label class="option option-row">
            <span class="option-text">Private<span class="option-hint">${remote
              ? "Needs a local agent: pick one above. This chat would send its text to a remote model."
              : "Runs on this Mac only. No other chat, search, memory, note or push shows its text, and it can message no chat. Cannot be turned off."}</span></span>
            <input type="checkbox" role="switch" name="private" checked=${!remote} disabled=${remote} />
          </label>
        </div>
        <p class="error" role="alert"></p>
        <div class="actions sheet-actions">
          <button class="button" type="button">Cancel</button>
          <button class="button button-primary" type="submit">Create</button>
        </div>
      </form>
    </dialog>`;
};

const Bubble = ({ who, author, time, text }) => html`
  <${Frame} side=${who === "owner" ? "out" : "in"} speaker=${who} first last time=${time}
    attrs=${{ "data-in": "", "aria-label": `${author ?? "You"}, ${time}` }}
    author=${who !== "owner" && html`<p class="bubble-author" aria-hidden="true">${author}</p>`}>
    <div class="bubble-body"><${Markdown} text=${text} prose /></div>
  <//>`;
const draft = { error: "", upload() {}, focusField() {}, remove() {}, inline() {} };
const Composer = () => {
  const field = useRef();
  return html`<${ComposerBox} draft=${draft} files=${{ attachments: [], uploads: [] }} inputRef=${field} send="Send"
    field=${{ placeholder: "Message diary", value: "", "aria-label": "Message diary" }} />`;
};
const Chat = () => html`
  <div class="page manager">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to home"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label">diary</span><${Mark} /><span class="bar-model">local-model</span></div>
    </header>
    <div class="chat">
      <div class="log-wrap"><div class="log" role="log" aria-label="Conversation with diary" tabindex="0">
        <p class="status-line">Private: this chat's text stays on this Mac</p>
        <${Bubble} who="owner" time="21:02" text="Note for myself: the appointment is on Thursday, not Friday." />
        <${Bubble} who="manager" author="diary" time="21:02" text="Noted: Thursday. I'll remind you Wednesday evening." />
      </div></div>
      <${Composer} />
    </div>
  </div>`;

const Rail = () => html`
  <aside class="rail">
    <div class="rail-head"><span class="rail-name">Home</span></div>
    <div class="rail-body"><${Rows} current="diary" /></div>
  </aside>`;

const body = () => {
  if (screen === "chat") return html`<${Chat} />`;
  if (screen === "new" || screen === "remote") return html`<${Home} sheet=${html`<${NewChat} remote=${screen === "remote"} />`} />`;
  return wide ? html`<${Chat} />` : html`<${Home} />`;
};
const App = () => {
  useEffect(() => { window.mockReady = true; }, []);
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage"><main class="screen" id="main">${body()}</main></div></div>`
    : html`<div class="app"><main class="screen" id="main">${body()}</main></div>`;
};
render(html`<${App} />`, document.getElementById("app"));
