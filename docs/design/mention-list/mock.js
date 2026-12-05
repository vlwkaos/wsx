// The markup of ComposerBox and Suggestions (crates/wsx-web/web/chat.js), by hand, with made-up data.
const query = new URLSearchParams(location.search);
const [variant, list] = [query.get("v") ?? "now", query.get("list") ?? "chats"];
if (query.has("light")) document.documentElement.dataset.scheme = "light";
if (variant !== "now") document.head.insertAdjacentHTML("beforeend", '<link rel="stylesheet" href="variants.css">');

const ICONS = {
  back: "M12.5 4.5 7 10l5.5 5.5", attach: "M14.5 9.5 9 15a3 3 0 0 1-4.2-4.2l6-6a2 2 0 0 1 2.8 2.8l-5.7 5.7a1 1 0 0 1-1.4-1.4L11 7.4",
  send: "M10 16V4M5 9l5-5 5 5", more: "M5 10h.01M10 10h.01M15 10h.01",
  unchecked: "M10 3 18 17H2ZM10 8.5v3.5M10 14.5h.01", play: "M7 4.5v11l8.5-5.5z",
  routines: "M10 4.5a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11ZM10 7v3.2l2 1.3",
};
const icon = (name) => `<svg class="icon" viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${ICONS[name]}"/></svg>`;

// id: what a pick inserts as @id; name: the shown name (a chat's title, else its project or id).
// state: Home's facts of the chat (`busy`; `first`, `asks` or `counts.needs`: it waits for the owner).
const CHATS = [
  { id: "boost-one", name: "boost-one", project: "boost-one", state: "waits", goal: "Ship the work board and keep its MCP tools stable" },
  { id: "wsx-2", name: "Lead set limits", project: "wsx", state: "working", goal: "Make every tuning number a setting a lead can change" },
  { id: "boost-one-14", name: "Release notes for the October train", project: "boost-one", state: "waits", goal: "Write what changed since the last release in plain words" },
  { id: "wsx-ui", name: "wsx-ui", project: "wsx", state: "working", goal: "웹 클라이언트 화면을 휴대폰에서 먼저 다듬는다" },
  { id: "manager-chat", name: "dotfiles", project: "dotfiles", state: "idle", goal: "" },
  { id: "notes", name: "notes", project: "notes", state: "idle", goal: "Keep the session vault tidy" },
];
const CHAT_STATES = { working: ["working", "working"], waits: ["waits for you", "attention"], idle: ["idle", "faint"] };
// state and tone: the task's state word and `status::tone`; line: its `status.sentence`; today: `taskStage`.
const TASKS = [
  { id: 588, title: "The @ list wastes space on a phone", state: "waiting", tone: "attention", today: "needs you", line: "Waiting for your answer for 4 min: which row should the @ list take?" },
  { id: 591, title: "Lead-settable tuning numbers", state: "working", tone: "working", today: "working", line: "Working for 12 min: build 2/3, running its tests." },
  { id: 579, title: "화면 전환에서 스크롤이 튄다", state: "checking", tone: "working", today: "working", line: "Checking for 2 min: its scenario tests run now, 1 task ahead." },
  { id: 571, title: "Chat host logs a turn's messages before the agent gets them", state: "ready", tone: "attention", today: "needs you", line: "Ready for 1 h: lands when you say." },
  { id: 560, title: "Fixture links its own wsx and wsxd", state: "failed", tone: "danger", today: "needs you", line: "Failed 20 min ago: cargo build -p wsx failed in the checks." },
  { id: 552, title: "Weekly-run wait fits the line ceiling", state: "landed", tone: "accent", today: "done", line: "Landed 3 h ago." },
];
const chatRow = (chat) => {
  const [state, tone] = CHAT_STATES[chat.state];
  return { name: chat.name, project: chat.project === chat.name ? "" : chat.project, state, tone,
    line: chat.goal || "No goal yet", handle: `@${chat.id}`, same: chat.id === chat.name };
};
const taskRow = (task) => ({ name: task.title, project: "", state: task.state, tone: task.tone, line: task.line, handle: `#${task.id}`, same: false });
const rows = (list === "chats" ? CHATS.map(chatRow) : TASKS.map(taskRow));
const toned = (kind, row, text) => `<span class="${kind}" data-tone="${row.tone}">${text}</span>`;
const project = (row) => row.project ? `<span class="m-project">${row.project}</span>` : "";
const ROWS = {
  // Today: what Suggestions and tasks.js give now.
  now: (row, index) => `<span class="slash-name" data-title>${row.name}</span><span class="task-number">${row.handle}</span>
    <span class="slash-description">${list === "chats" ? CHATS[index].goal : ""}</span>
    <span class="slash-source"${list === "chats" ? "" : ` data-tone="${row.tone}"`}>${list === "chats" ? CHATS[index].project : TASKS[index].today}</span>`,
  // A, two columns: the state over what a pick types, at the right edge.
  a: (row) => list === "chats"
    ? `<span class="m-name">${row.name}</span><span class="m-end">${project(row)}${toned("m-state", row, row.state)}</span>
       <span class="m-line">${row.line}</span><span class="m-handle">${row.handle}</span>`
    : `<span class="m-name">${row.name}</span><span class="m-end"><span class="m-handle">${row.handle}</span>${toned("m-state", row, row.state)}</span>
       <span class="m-line">${row.line}</span>`,
  // B, a state dot rail; an id that is the name types as the name with a faint "@", a titled chat's id opens line 2.
  b: (row) => `<span class="mark" data-tone="${row.tone}"></span>
    <span class="m-name">${list === "chats" && row.same ? `<span class="m-at">@</span>` : ""}${row.name}</span>
    <span class="m-end">${list === "chats" ? project(row) : `<span class="m-handle">${row.handle}</span>`}${toned("m-state", row, row.state)}</span>
    <span class="m-second">${list === "chats" && !row.same ? `<span class="m-handle">${row.handle}</span>` : ""}<span class="m-line">${row.line}</span></span>`,
  // C, a state chip at the right; line 2 opens with what a pick types, as a key.
  c: (row) => `<span class="m-name">${row.name}</span>
    <span class="m-end">${project(row)}${toned("tag m-chip", row, row.state)}</span>
    <span class="m-second"><span class="tag m-key">${row.handle}</span><span class="m-line">${row.line}</span></span>`,
};
const option = (row, index) => `<li class="slash-option list-row" role="option" aria-selected="${index === 0}">${ROWS[variant](row, index)}</li>`;
const pill = (kind, name, count, label) => `<button class="pill" type="button" data-kind="${kind}">${icon(name)}<span class="pill-count">${count}</span><span class="pill-label">${label}</span></button>`;
const typed = list === "chats" ? "@" : "#";
const page = `<main class="screen" id="main"><div class="page manager">
  <header class="bar"><button class="icon-button" type="button" aria-label="Back">${icon("back")}</button>
    <div class="bar-title"><span class="bar-label">payments</span><span class="bar-state">lead</span></div>
    <div class="bar-tools"><button class="icon-button" type="button" aria-label="More">${icon("more")}</button></div></header>
  <div class="chat"><div class="log-wrap"><div class="log"></div></div>
    <div class="composer">
      <div class="slash list-box" data-variant="${variant}"><ul class="slash-list" role="listbox">${rows.map(option).join("")}</ul></div>
      <div class="composer-row"><button class="icon-button" type="button" aria-label="Attach files">${icon("attach")}</button>
        <div class="pills">${pill("you", "unchecked", 2, "For you")}${pill("tasks", "play", 3, "Tasks")}${pill("routines", "routines", 1, "Routines")}</div>
        <div class="composer-input"><textarea class="composer-field" rows="1">${typed}</textarea></div>
        <button class="button button-primary composer-send" type="button" aria-label="Send"><span class="send-mark">${icon("send")}</span><span class="send-text">Send</span></button></div>
    </div></div></div></main>`;
document.querySelector("#app").outerHTML = `<div id="app"><div class="app">${page}</div></div>`;
const field = document.querySelector(".composer-field");
field.focus();
field.setSelectionRange(1, 1);
