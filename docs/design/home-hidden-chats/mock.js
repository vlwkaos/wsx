// Mockups of docs/design/home-hidden-chats/README.md, in the client's own CSS and row markup, with fixture words.
// ?screen=new|sheet|home|hidden|name. Run by render.mjs.
import { html, Icon, render, useEffect, useRef } from "../../../crates/wsx-web/web/lib.js";
import { Suggestions } from "../../../crates/wsx-web/web/chat.js";
import { update } from "../../../crates/wsx-web/web/store.js";

const screen = new URLSearchParams(location.search).get("screen") ?? "home";
update({ site: { name: "wsx", capabilities: ["task_view", "task_act", "chat_send"], panels: ["chat"] }, projects: [{ id: "dgv3", name: "dgv3" }] });

// ^ `Suggestions` as the composer's `@` list uses it: two lines, the name and its age, then a boxed word and the path.
const PROJECTS = [
  { name: "dgv3", age: "2m", chats: "5 chats", path: "~/ws/dgv3" },
  { name: "wsx", age: "1h", chats: "9 chats", path: "~/ws/wsx" },
  { name: "webapp", age: "3d", chats: "2 chats", path: "~/ws/webapp" },
  { name: "dgv-tools", age: "9d", chats: "1 chat", path: "~/ws/dgv-tools" },
  { name: "docs-site", age: "3w", chats: "1 chat", path: "~/ws/docs-site" },
  { name: "notes", age: "2mo", chats: "1 chat", path: "~/notes" },
];
const option = (project) => ({ key: project.name, name: project.name, state: project.age, handle: project.chats, description: project.path });
const ADD = { key: "add", name: "Add project…" };

const Row = ({ name, project, age, line, news, main }) => html`
  <li class="row" key=${name}>
    <a class=${main ? "row-link list-row home-row" : "row-link list-row chat-row"} href="#">
      <span class="row-main">
        <span class="row-head">
          <span class="row-work">${news && html`<span class="news-mark" role="img" aria-label="New message"></span>`}<span class="row-label"><span class="row-name">${name}${project && html`<span class="row-proj"> · ${project}</span>`}</span></span></span>
          <span class="time">${age}</span>
        </span>
        <span class="row-context" data-news=${news ? "" : null}>${line}</span>
      </span>
    </a>
  </li>`;
const HiddenRow = ({ name, project, hid, line }) => html`
  <li class="row hidden-row" key=${name}>
    <div class="row-link list-row chat-row">
      <span class="row-main">
        <span class="row-head"><span class="row-work"><span class="row-label"><span class="row-name">${name}<span class="row-proj"> · ${project}</span></span></span></span></span>
        <span class="row-context">${hid} · ${line}</span>
      </span>
      <span class="row-actions">
        <button class="button button-sm" type="button" aria-label=${`Open chat ${name}`}>Open</button>
        <button class="button button-sm button-quiet" type="button" aria-label=${`Close chat ${name} for good`}>Close</button>
      </span>
    </div>
  </li>`;

const Fold = ({ open }) => html`
  <li class="row folder-head"><button class="folder-toggle" type="button" aria-expanded=${open}>
    <${Icon} name="chevron" /><span class="folder-name">Hidden (3)</span></button></li>`;

const Home = ({ open }) => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Home</h1>
      <button class="icon-button new-chat" type="button" aria-label="New chat"><${Icon} name="plus" /></button></div>
    <div class="scroll"><ul class="rows home-rows list" aria-label="Chats">
      <${Row} main name="dgv3" age="2m" news line="The import finished; 3 rows need a look." />
      <${Row} name="research" project="dgv3" age="1h" line="Compared the two parsers; the second is faster." />
      <${Row} name="wsx-ui" project="wsx" age="3h" line="Quiet since 11:20" />
      <${Fold} open=${open} />
      ${open && html`
        <${HiddenRow} name="private-brain" project="dgv3" hid="3h" line="Noted: Thursday." />
        <${HiddenRow} name="old-benchmarks" project="wsx" hid="2d" line="The run is saved under bench/." />
        <${HiddenRow} name="release-notes" project="dgv3" hid="5d" line="Draft is in the notes." />`}
    </ul></div>
  </div>`;

const Dialog = ({ id, title, children, kind }) => {
  const dialog = useRef();
  useEffect(() => { dialog.current.showModal(); document.activeElement.blur(); }, []);
  return html`<dialog class=${kind ? `sheet ${kind}` : "sheet"} ref=${dialog} aria-labelledby=${id}><h2 class="sheet-title" id=${id}>${title}</h2>${children}</dialog>`;
};

const NewChatForm = ({ name, note, create }) => html`
  <form noValidate onSubmit=${(event) => event.preventDefault()}>
    <label class="field">Project
      <button class="input field-pick" type="button" aria-haspopup="dialog">dgv3<${Icon} name="chevron" /></button>
    </label>
    <label class="field">Name
      <input class="input" type="text" name="name" value=${name} placeholder="research" maxlength="24" autocomplete="off" />
      <span class="field-note" data-tone=${note ? "accent" : null}>${note ?? "a-z, 0-9 and -, up to 24"}</span>
    </label>
    <label class="field">Goal (optional)
      <textarea class="input" name="goal" rows="2" placeholder="What the chat is for"></textarea>
    </label>
    <p class="error" role="alert"></p>
    <div class="actions sheet-actions">
      <button class="button" type="button">Cancel</button>
      <button class="button button-primary" type="submit">${create}</button>
    </div>
  </form>`;
const NewChat = ({ name = "", note, create = "Create", children }) => html`
  <${Dialog} id="new-chat-title" title="New chat"><${NewChatForm} name=${name} note=${note} create=${create} /><//>${children}`;

const ProjectSheet = () => html`
  <${Dialog} id="project-title" title="Project" kind="pick-sheet">
    <label class="field">Search
      <input class="input" type="search" value="dg" autocomplete="off" role="combobox" aria-expanded="true" />
    </label>
    <p class="label pick-group">Recent</p>
    <${Suggestions} inline=${false} label="Recent projects" options=${[option(PROJECTS[0])]} active=${0} onHover=${() => {}} onPick=${() => {}} notes=${[]} />
    <p class="label pick-group">All projects</p>
    <${Suggestions} label="Projects" options=${[option(PROJECTS[3]), ADD]} active=${-1} onHover=${() => {}} onPick=${() => {}} notes=${[]} />
  <//>`;

// ^ Today's `@` list, for the picture beside the project sheet: the same component with chat options.
const AtList = () => html`
  <div class="page"><div class="scroll" style="padding-top: var(--space-6)">
    <${Suggestions} label="Chats" active=${0} onHover=${() => {}} onPick=${() => {}} notes=${[]}
      options=${[{ key: "research", name: "research", project: "dgv3", state: "idle", handle: "@research", description: "Compared the two parsers" },
        { key: "wsx-ui", name: "wsx-ui", project: "wsx", state: "idle", handle: "@wsx-ui", description: "Quiet since 11:20" }]} />
  </div></div>`;

const body = () => {
  if (screen === "at") return html`<${AtList} />`;
  if (screen === "new") return html`<${Home} /><${NewChat} name="research" />`;
  if (screen === "sheet") return html`<${Home} /><${NewChat} name="research"><${ProjectSheet} /><//>`;
  if (screen === "hidden") return html`<${Home} open />`;
  if (screen === "name") return html`<${Home} /><${NewChat} name="private-brain" note="private-brain is hidden: New chat brings it back" create="Bring back" />`;
  return html`<${Home} />`;
};
const App = () => {
  useEffect(() => { window.mockReady = true; }, []);
  return html`<div class="app"><main class="screen" id="main">${body()}</main></div>`;
};
render(html`<${App} />`, document.getElementById("app"));
