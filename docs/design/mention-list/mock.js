// The markup of ComposerBox and Suggestions (crates/wsx-web/web/chat.js), by hand, with made-up chats.
const query = new URLSearchParams(location.search);
const [proposed, wide, list] = [query.has("new"), query.has("wide"), query.get("list") ?? "chats"];
if (query.has("light")) document.documentElement.dataset.scheme = "light";
if (proposed) document.head.insertAdjacentHTML("beforeend", '<link rel="stylesheet" href="proposal.css">');

const ICONS = {
  back: "M12.5 4.5 7 10l5.5 5.5", attach: "M14.5 9.5 9 15a3 3 0 0 1-4.2-4.2l6-6a2 2 0 0 1 2.8 2.8l-5.7 5.7a1 1 0 0 1-1.4-1.4L11 7.4",
  send: "M10 16V4M5 9l5-5 5 5", more: "M5 10h.01M10 10h.01M15 10h.01",
  unchecked: "M10 3 18 17H2ZM10 8.5v3.5M10 14.5h.01", play: "M7 4.5v11l8.5-5.5z",
  routines: "M10 4.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM10 7v3.2l2 1.3",
};
const icon = (name) => `<svg class="icon" viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${ICONS[name]}"/></svg>`;

// id: what a pick inserts as @id; name: the shown name (a chat's title, else its project or id).
const CHATS = [
  { id: "wsx", name: "wsx", project: "wsx", goal: "Build wsx: the daemon, the TUI and the web client the owner works from" },
  { id: "wsx-ui", name: "wsx-ui", project: "wsx", goal: "웹 클라이언트 화면을 휴대폰에서 먼저 다듬는다" },
  { id: "boost-one", name: "boost-one", project: "boost-one", goal: "Ship the work board and keep its MCP tools stable" },
  { id: "wsx-2", name: "Lead set limits", project: "wsx", goal: "Make every tuning number a setting a lead can change" },
  { id: "dotfiles", name: "dotfiles", project: "dotfiles", goal: "" },
];
// [name, number, description, source, tone] as tasks.js gives them today.
const rows = {
  chats: CHATS.map((chat) => proposed
    ? { name: chat.name, description: chat.goal, source: chat.project === chat.name ? "" : chat.project }
    : { name: chat.name, number: `@${chat.id}`, description: chat.goal, source: chat.project }),
  skills: [
    { name: "/develop", description: "The engineering loop for any code implementation job", source: "skill" },
    { name: "/recall", description: "Loads broad project context", source: "skill" },
  ],
  tasks: [
    { name: "The @ list wastes space on a phone", number: "#588", source: "working" },
    { name: "Lead-settable tuning numbers", number: "#571", source: "ready" },
  ],
}[list];
const inline = proposed && list === "chats";
const option = (row, index) => `<li class="slash-option list-row" role="option" aria-selected="${index === 0}">
  <span class="slash-name"${row.number ? " data-title" : ""}>${row.name}</span>${row.number ? `<span class="task-number">${row.number}</span>` : ""}
  <span class="slash-description">${row.description ?? ""}</span><span class="slash-source">${row.source}</span></li>`;
const pill = (kind, name, count, label) => `<button class="pill" type="button" data-kind="${kind}">${icon(name)}<span class="pill-count">${count}</span><span class="pill-label">${label}</span></button>`;
const typed = { chats: "@", skills: "/", tasks: "#" }[list];
const page = `<main class="screen" id="main"><div class="page manager">
  <header class="bar"><button class="icon-button" type="button" aria-label="Back">${icon("back")}</button>
    <div class="bar-title"><span class="bar-label">payments</span><span class="bar-state">lead</span></div>
    <div class="bar-tools"><button class="icon-button" type="button" aria-label="More">${icon("more")}</button></div></header>
  <div class="chat"><div class="log-wrap"><div class="log"></div></div>
    <div class="composer">
      <div class="slash list-box"${inline ? " data-inline" : ""}><ul class="slash-list" role="listbox">${rows.map(option).join("")}</ul></div>
      <div class="composer-row"><button class="icon-button" type="button" aria-label="Attach files">${icon("attach")}</button>
        <div class="pills">${pill("you", "unchecked", 2, "For you")}${pill("tasks", "play", 3, "Tasks")}${pill("routines", "routines", 1, "Routines")}</div>
        <div class="composer-input"><textarea class="composer-field" rows="1">${typed}</textarea></div>
        <button class="button button-primary composer-send" type="button" aria-label="Send"><span class="send-mark">${icon("send")}</span><span class="send-text">Send</span></button></div>
    </div></div></div></main>`;
document.querySelector("#app").outerHTML = wide
  ? `<div id="app"><div class="app" data-wide><aside class="rail"><div class="rail-head"><span class="rail-name">wsx</span></div><div class="rail-body"></div></aside><div class="stage">${page}</div></div></div>`
  : `<div id="app"><div class="app">${page}</div></div>`;
const field = document.querySelector(".composer-field");
field.focus();
field.setSelectionRange(1, 1);
