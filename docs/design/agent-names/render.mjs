// Renders the mockups of README.md: the real web client of target/debug/wsx on a fixture wsx of
// its own under .work/names-mock, at 390 px (2x) and 1280 px. A proxy between the browser and
// `wsx web serve` writes the proposed labels into the served files and API answers in memory; no
// product file changes. Then tui.py captures the real TUI over the same fixture.
//   cargo build -p wsx -p wsx-daemon && node docs/design/agent-names/render.mjs [tui|lists]
// `tui`: only the two TUI captures, from a binary built with the change tui.py names.
// `lists`: only the roomier `@` and `#` pick lists, before and after, light and dark.
// Inside a task boundary Chrome cannot start its own sandbox: point CHROME_BIN at a script that
// adds --no-sandbox.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { animationsEnded, designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/names-mock");
const fixture = path.join(work, "f");
const wsx = path.join(root, "target/debug/wsx");
const onlyTui = process.argv.includes("tui");
const onlyLists = process.argv.includes("lists");

// The proposed lead names, by chat id; a project's first chat has the project's name as its id.
const NAMES = { wsx: "Juniper", "lead-set-limits": "Otter", webapp: "Basalt" };
// One chat has a title, so the room's name, its id and its lead's name all differ.
const TITLES = { "lead-set-limits": "Disk limits" };
const room = (chat) => TITLES[chat] ?? chat;

fs.rmSync(fixture, { recursive: true, force: true });
const home = path.join(fixture, "h"), wsxHome = path.join(fixture, "w"), bin = path.join(fixture, "bin");
for (const folder of [home, bin, path.join(wsxHome, "config/web"), path.join(wsxHome, "state")]) fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
const env = {
  HOME: home, WSX_HOME: wsxHome, WSX_SOCKET: path.join(wsxHome, "state/wsx.sock"), WSX_DAEMON_BIN: path.join(root, "target/debug/wsxd"),
  WSX_EXIT_WITH_PID: String(process.pid), PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`, SHELL: "/bin/sh", TERM: "xterm-256color", LANG: "en_US.UTF-8",
  GIT_CEILING_DIRECTORIES: fixture,
};
// ^ No real agent may start from the fixture.
fs.writeFileSync(path.join(bin, "claude"), `#!/bin/sh\nexec python3 ${JSON.stringify(path.join(root, "scripts/fake-claude-stream.py"))} "$@"\n`, { mode: 0o755 });

const projects = ["wsx", "webapp"].map((name) => {
  const folder = path.join(fixture, name);
  fs.mkdirSync(folder);
  const git = (...argv) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.invalid", ...argv], { cwd: folder, env });
  git("init", "-q", "-b", "main");
  fs.writeFileSync(path.join(folder, "wsx.config.yml"), "tasks: {}\n");
  git("add", ".");
  git("commit", "-q", "-m", "start");
  return { name, folder };
});
fs.writeFileSync(path.join(wsxHome, "config/config-v2.toml"), "resume_agents_on_restore = false\n" + projects.map((project) => `[[projects]]\nname = "${project.name}"\npath = ${JSON.stringify(project.folder)}\n`).join(""));
const cli = (...argv) => execFileSync(wsx, argv, { cwd: projects[0].folder, env, encoding: "utf8" });
for (const [chat, project] of [["wsx", "wsx"], ["lead-set-limits", "wsx"], ["webapp", "webapp"]]) cli("chat", "new", chat, "-p", project);
if (!onlyLists) for (const [chat, title] of Object.entries(TITLES)) cli("chat", "rename", chat, title);
// ^ The `@` and `#` captures keep their ids.

// Each chat's log, oldest first; a message's minutes are before now.
const now = Date.now();
const log = (chat, entries) => fs.appendFileSync(path.join(wsxHome, "state/tasks/chats", chat, "log.jsonl"),
  entries.map(([minutes, entry]) => `${JSON.stringify({ ...entry, unix_ms: now - minutes * 60_000 })}\n`).join(""));
const owner = (id, text) => ({ kind: "message", id, from: "owner", text });
const reply = (id, to, text) => ({ kind: "reply", id, to: [to], text, quiet: false });
const delivered = (id) => ({ kind: "delivered", ids: [id] });
log("webapp", [
  [95, owner(31, "Is the signup page up?")], [95, delivered(31)],
  [92, reply(32, 31, "Yes. The signup page is live and its form check passes.")],
]);
log("lead-set-limits", [
  [48, owner(11, "Make the free-disk reclaim limit something a lead can change.")], [48, delivered(11)],
  [46, reply(12, 11, "On it. One task: a lead-settable key with a 10 GB default.")],
  [18, { kind: "message", id: 13, from: "chat:wsx", text: "Juniper here: the owner asks where the reclaim limit change is." }], [18, delivered(13)],
  [16, { kind: "sent", to: "wsx", text: "Landed as #571. The default is 10 GB and any lead can change it.", reply: true }],
  [9, owner(14, "Anything left on it?")], [9, delivered(14)],
  [8, reply(15, 14, "Nothing. `tasks.minFreeGb` stays its own key.")],
]);
log("wsx", [
  [30, owner(1, "Can every chat have a name I can remember?")], [30, delivered(1)],
  [28, reply(2, 1, "Yes. Each chat's agent gets a one-word name when the chat is made, and keeps it across restarts.")],
  [20, owner(3, "Where is the disk limit change?")], [20, delivered(3)],
  [18, { kind: "sent", to: "lead-set-limits", text: "Juniper here: the owner asks where the reclaim limit change is." }],
  [16, { kind: "message", id: 4, from: "chat-reply:lead-set-limits", text: "Landed as #571. The default is 10 GB and any lead can change it." }], [16, delivered(4)],
  [15, reply(5, 3, "Otter has it: #571 is landed. The reclaim limit is now a setting any lead can change, 10 GB by default.")],
  [12, { ...reply(6, 4, "Closed my follow-up on the disk limit."), quiet: true }],
]);

// The pick lists need more rows than the names do: two more chats, a goal each, and tasks.
const GOALS = {
  "lead-set-limits": "Every tuning number is a setting a lead can change", "web-polish": "Make the phone screens calmer to read",
  webapp: "", release: "Ship the signup page this week",
};
if (onlyLists) {
  cli("chat", "new", "web-polish", "-p", "wsx");
  cli("chat", "new", "release", "-p", "webapp");
  for (const [chat, goal] of Object.entries(GOALS)) if (goal) fs.writeFileSync(path.join(wsxHome, "state/tasks/chats", chat, "goal.md"), goal);
}
const task = (id, title, state, tone, sentence) => ({ id, title, state, tone, stage: "open", updated_unix_ms: now, status: { sentence } });
const TASKS = [
  task(593, "A name for every chat's agent", "waits for you", "attention", "Asks which Home row to use, 4 minutes ago"),
  task(588, "The @ and # lists in two lines a row", "working", "working", "Building: running the web check for 6 minutes"),
  task(571, "A free-disk limit any lead can change", "ready", "done", "Checks passed; waits for the landing"),
  task(564, "Tasks land fast and show what each does", "failed", "danger", "The web scenario failed in the tasks part"),
  task(551, "One plan for the manager-mode change", "queued", null, "Starts after #564 lands"),
  task(519, "No clipped pill in the chat box", "working", "working", "Planning for 2 minutes"),
];
const STATES = { "lead-set-limits": ["working", "working"], "web-polish": ["waits for you", "attention"], webapp: ["idle"], release: ["idle"] };
// ^ The rows' data only; the list component and its styles are the page's own.
function listsScript(source) {
  const tasks = swap(source, "const taskOptions = (tasks, query) => tasks\n", `const taskOptions = (_, query) => ${JSON.stringify(TASKS)}\n`);
  return swap(tasks, "const [state, tone] = row ? chatState(row) : [];", `const [state, tone] = ${JSON.stringify(STATES)}[other.id] ?? [];`);
}
// The proposed spacing: a row is 16 px taller, its two lines 4 px apart, and a phone's list shows
// 4.5 of the new rows. With the keyboard up the list keeps today's height.
const ROW = "calc(var(--size-control) + var(--space-4))";
const roomy = (source) => `${source}
.slash-option[data-two] { row-gap: var(--space-1); min-height: ${ROW}; padding-block: var(--space-2); }
.app:not([data-wide]) .slash:has([data-two]) { max-height: calc(${ROW} * 4.5); }
`;

const freePort = () => new Promise((resolve) => {
  const probe = net.createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); });
});

// What the proxy writes into the served files and answers. `mode`: "today" changes nothing;
// "name" is the proposal: the room is named by its own name, the lead only where it speaks;
// "typing" is the same while the lead's turn runs.
let mode = "today";
const swap = (source, from, to) => {
  if (!source.includes(from)) throw new Error(`the mockup's anchor is gone: ${from}`);
  return source.replace(from, () => to);
};
// Home names rooms only: the main chat's row loses "lead".
const homeScript = (source) => swap(source, "name=${main ? project.name : chat.shown} lead=${main && !chat.goal}", "name=${main ? project.name : chat.shown} lead=${false}");
// The top bar: the room's name, then one muted line: its projects (not under the main chat,
// whose name is the project), the lead and the model.
function tasksScript(source) {
  const from = '<span class="bar-label" data-role=${!room && lead ? "lead" : null}>${room ? chat?.manager.name ?? room : project.name}</span>\n        ${room && chat?.manager.projects && html`<span class="bar-projects">${chat.manager.projects.join(", ")}</span>`}';
  const to = '<span class="bar-label">${room ? chat?.manager.shown ?? room : project.name}</span>\n        ${chat && html`<span class="bar-projects">${[room && chat.manager.projects?.join(", "), `${chat.manager.name} (lead)`].filter(Boolean).join(" · ")}</span>`}';
  return swap(source, from, to);
}
// A talk line's writers are leads: named as speakers, and no link (the head's room name is it).
function bubblesScript(source) {
  const preview = swap(source, '${newest.name !== row.name && html`<span class="talk-writer">${newest.name}</span> `}', '${!newest.peer && html`<span class="talk-writer" data-role="lead">${newest.name}</span> `}');
  return swap(preview, '${said.peer ? html`<${TalkName} name=${said.name} chat=${target} />` : html`<p class="bubble-author">${said.name}</p>`}',
    '${said.peer ? html`<span class="talk-name" data-role="lead">${said.name}</span>` : html`<p class="bubble-author" data-role="lead">${said.name}</p>`}');
}
// "(lead)" stays muted after the lead's name, one word space from it. The top bar takes two lines.
const style = (source) => `${swap(source, ":is(.bubble-author, .row-label, .bar-label)[data-role]::after { content: attr(data-role);", ':is(.bubble-author, .talk-name, .talk-writer)[data-role]::after { content: "(" attr(data-role) ")";')}
:is(.bubble-author, .talk-name, .talk-writer)[data-role]:not(:empty)::after { margin-inline-start: var(--space-1); }
.manager .bar-title { display: grid; grid-template-columns: minmax(0, max-content) max-content; justify-content: start; gap: 0 var(--space-1); align-content: center; line-height: 1.25; }
.manager .bar-title .bar-label { grid-column: 1 / -1; }
.manager .bar-title .bar-projects ~ .bar-model::before { content: "· "; }
`;
// A chat's read: its own rows say its lead's name; a talk line names the other room, and each
// message in it that room's lead.
function chatAnswer(body) {
  const answer = JSON.parse(body);
  if (!answer.manager?.id) return body;
  const id = answer.manager.id;
  answer.manager = { ...answer.manager, shown: room(id), name: NAMES[id], lead: true };
  if (mode === "typing") answer.busy = true;
  for (const row of answer.rows) {
    if (row.author === "manager") row.name = NAMES[id];
    if (row.kind !== "talk") continue;
    const peer = row.author.slice("peer:chat:".length);
    row.tag = row.tag.replace(row.name, room(peer));
    row.name = room(peer);
    for (const said of row.said) said.name = NAMES[said.peer ? said.peer.slice("chat:".length) : id];
  }
  return JSON.stringify(answer);
}
const names = [
  [/\/home\.js$/, homeScript], [/\/tasks\.js$/, tasksScript], [/\/bubbles\.js$/, bubblesScript], [/\/app\.css$/, style],
  [/\/api\/tasks\/[^/]+\/chat$/, chatAnswer],
];
const rewrites = {
  today: [], name: names, typing: names,
  "lists-before": [[/\/tasks\.js$/, listsScript]], "lists-after": [[/\/tasks\.js$/, listsScript], [/\/app\.css$/, roomy]],
};

const front = await freePort(), back = await freePort();
const origin = `http://127.0.0.1:${front}`;
fs.writeFileSync(path.join(wsxHome, "config/web/mock.toml"), `id = "mock"
name = "wsx"
port = ${back}
public_origin = "${origin}"
panels = ["chat", "files", "terminal"]
theme = "default"

[access]
projects = "all"
capabilities = ["chat_send", "chat_answer", "task_view", "task_act"]
`, { mode: 0o600 });

const proxy = http.createServer((request, response) => {
  const headers = { ...request.headers };
  delete headers["accept-encoding"];
  delete headers["if-none-match"];
  const up = http.request({ host: "127.0.0.1", port: back, method: request.method, path: request.url, headers }, (answer) => {
    const rewrite = answer.statusCode === 200 && rewrites[mode].find(([path]) => path.test(new URL(request.url, origin).pathname))?.[1];
    if (!rewrite) {
      response.writeHead(answer.statusCode, answer.headers);
      answer.pipe(response);
      return;
    }
    const chunks = [];
    answer.on("data", (chunk) => chunks.push(chunk));
    answer.on("end", () => {
      let body;
      try { body = rewrite(Buffer.concat(chunks).toString("utf8")); }
      catch (error) { console.error(error.message); process.exitCode = 1; body = ""; }
      const sent = { ...answer.headers, "cache-control": "no-store" };
      delete sent.etag;
      response.writeHead(200, { ...sent, "content-length": Buffer.byteLength(body) });
      response.end(body);
    });
  });
  up.on("error", () => response.destroy());
  request.pipe(up);
});

cli("daemon", "recover");
// ^ `status` brings the config's projects into the new wsxd, which the web lists.
cli("status", "--json");
let server;
const stop = () => {
  server?.kill();
  proxy.closeAllConnections?.();
  proxy.close();
  spawnSync(wsx, ["daemon", "stop"], { env, timeout: 20_000 });
};
process.on("exit", stop);

if (onlyTui) {
  const screens = ["tui-main", "tui-chat"], files = screens.map((name) => path.join(work, `${name}.html`));
  execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, projects[0].folder, ...files], { env, stdio: "inherit" });
  const page = await launch({ captures: here, prefix: "", timeoutSeconds: 60 });
  await page.viewport(1200, 800, 2);
  for (const [at, name] of screens.entries()) {
    await page.send("Page.navigate", { url: `file://${files[at]}` });
    await page.until("!!document.querySelector('pre')", "the screen did not load");
    const box = await page.evaluate("(({ width, height }) => ({ width, height }))(document.querySelector('pre').getBoundingClientRect())");
    await page.capture(name, { x: 0, y: 0, ...box, scale: 1 });
  }
  await page.cleanup();
  process.exit(0);
}

await new Promise((resolve) => proxy.listen(front, "127.0.0.1", resolve));
server = spawn(wsx, ["web", "serve", "mock"], { env, stdio: ["ignore", "ignore", "inherit"] });
for (let turn = 0; ; turn += 1) {
  if (await fetch(`${origin}/manifest.webmanifest`).then((answer) => answer.ok, () => false)) break;
  if (turn > 60) throw new Error("the web site did not start");
  await pause(250);
}

// One board per scheme: `@` and `#` side by side, today above the proposal, each the lower part of
// a 390x844 phone.
async function pickLists() {
  const shown = 480, shots = {}, measured = {};
  for (const when of ["before", "after"]) {
    mode = `lists-${when}`;
    const page = await launch({ captures: work, prefix: "", timeoutSeconds: 120 });
    await page.viewport(390, 844, 2);
    await pair(page, `${origin}/`, cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1));
    const linter = designLint({ evaluate: page.evaluate, captures: work, file: mode });
    for (const scheme of ["light", "dark"]) {
      for (const [mark, list] of [["@", "at"], ["#", "hash"]]) {
        await page.go("#/");
        await page.until("!!document.querySelector('.home-rows .row-link')", "Home did not show");
        await page.go("#/c/wsx");
        await page.until("!!document.querySelector('.composer textarea')", "the chat did not show");
        await page.evaluate(`document.documentElement.dataset.scheme = "${scheme}"; (() => { const field = document.querySelector('.composer textarea');
          field.value = ""; field.dispatchEvent(new Event("input", { bubbles: true })); field.focus(); })()`);
        await page.send("Input.insertText", { text: mark });
        await page.until(`document.querySelectorAll('.slash-option[data-two]').length >= 4`, `the ${mark} list did not show`);
        await animationsEnded(page.until);
        await pause(600);
        measured[`${when} ${mark}`] = await page.evaluate(`(() => { const list = document.querySelector('.composer .slash'), rows = [...list.querySelectorAll('.slash-option')];
          const height = rows[0].getBoundingClientRect().height;
          return { row: [...new Set(rows.map((row) => row.getBoundingClientRect().height))], list: list.getBoundingClientRect().height, rowsShown: Math.round(list.clientHeight / height * 10) / 10, rows: rows.length }; })()`);
        await linter.lint(`${list}-${when}-${scheme}`);
        shots[`${list}-${when}-${scheme}`] = (await page.capture(`${list}-${when}-${scheme}`, { x: 0, y: 844 - shown, width: 390, height: shown, scale: 1 })).toString("base64");
        if (mark === "#" && scheme === "dark") {
          await page.keyboard(508);
          await page.until("document.body.hasAttribute('data-short')", "the keyboard did not shorten the page");
          await pause(600);
          measured[`${when} # with keyboard`] = await page.evaluate(`(() => { const list = document.querySelector('.composer .slash');
            return { list: list.getBoundingClientRect().height, rowsShown: Math.round(list.clientHeight / list.querySelector('.slash-option').getBoundingClientRect().height * 10) / 10 }; })()`);
          await page.keyboard(null);
        }
      }
    }
    await linter.finish(async (message) => console.log(message));
    if (page.problems.length) console.log(page.problems.join("\n"));
    await page.cleanup();
  }
  console.log(JSON.stringify(measured));
  const board = await launch({ captures: work, prefix: "", timeoutSeconds: 60 });
  for (const scheme of ["light", "dark"]) {
    const cell = (list, when) => `<figure><figcaption>${when === "before" ? "Before" : "After"} · ${list === "at" ? "@ chats" : "# tasks"} · ${measured[`${when} ${list === "at" ? "@" : "#"}`].row.join("/")} px rows</figcaption><img src="data:image/png;base64,${shots[`${list}-${when}-${scheme}`]}"></figure>`;
    const html = `<!doctype html><meta charset="utf-8"><body style="margin:0;background:#8a8f98;font:600 15px -apple-system,sans-serif;color:#000">
      <style>main{display:grid;grid-template-columns:390px 390px;gap:12px;padding:12px;width:792px}figure{margin:0}figcaption{padding:0 0 6px}img{display:block;width:390px;height:${shown}px}</style>
      <main>${cell("at", "before")}${cell("hash", "before")}${cell("at", "after")}${cell("hash", "after")}</main>`;
    const file = path.join(work, `board-${scheme}.html`);
    fs.writeFileSync(file, html);
    await board.viewport(816, 1100, 2);
    await board.send("Page.navigate", { url: `file://${file}` });
    await board.until("[...document.images].length === 4 && [...document.images].every((image) => image.complete)", "the board did not load");
    const height = await board.evaluate("document.querySelector('main').getBoundingClientRect().height");
    fs.writeFileSync(path.join(here, `lists-${scheme}.png`), await board.capture(`lists-${scheme}`, { x: 0, y: 0, width: 816, height, scale: 1 }));
    console.log(`lists-${scheme}.png`);
  }
  await board.cleanup();
}
if (onlyLists) {
  await pickLists();
  process.exit(process.exitCode ?? 0);
}

const sizes = [["390", 390, 844, 2], ["1280", 1280, 800, 1]];
const shots = [
  ["today", sizes, [["today-main", "#/c/wsx"], ["today-home", "#/"]]],
  ["name", sizes, [["main", "#/c/wsx"], ["home", "#/"], ["chat", "#/c/lead-set-limits"]]],
  ["typing", sizes.slice(0, 1), [["main-typing", "#/c/wsx"]]],
];
for (const [wanted, shownAt, list] of shots) {
  mode = wanted;
  // ^ A browser of its own per mode: no file of another mode stays in its cache.
  const page = await launch({ captures: here, prefix: "", timeoutSeconds: 120 });
  await page.viewport(390, 844, 2);
  const code = cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1);
  await pair(page, `${origin}/`, code);
  const linter = designLint({ evaluate: page.evaluate, captures: work, file: wanted });
  for (const [size, width, height, scale] of shownAt) {
    await page.viewport(width, height, scale);
    for (const [name, hash] of list) {
      await page.go(hash);
      await page.until(hash === "#/"
        ? "document.querySelectorAll('.home-rows .row-link').length === 3"
        : "!!document.querySelector('.log .bubble-body') && !!document.querySelector('.bar-label')", `${name} did not show`);
      // The named chat's talk line is shown open: its messages are where the leads speak.
      if (name === "chat") {
        await page.evaluate("document.querySelector('.talk .fold-toggle[aria-expanded=false]')?.click()");
        await page.until("!!document.querySelector('.talk .reply-open')", "the talk line did not open");
      }
      if (wanted === "typing") await page.until("!!document.querySelector('.log .typing')", "the typing bubble did not show");
      await animationsEnded(page.until);
      await pause(600);
      await linter.lint(`${name}-${size}`);
      await page.capture(`${name}-${size}`);
      console.log(`${name}-${size}.png`);
    }
  }
  await linter.finish(async (message) => console.log(message));
  if (page.problems.length) console.log(page.problems.join("\n"));
  await page.cleanup();
}
process.exit(process.exitCode ?? 0);
