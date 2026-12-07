// Renders the pictures of README.md "The owner's two asks": the web client of target/debug/wsx on a
// fixture wsx of its own under .work/names-mock, at 390 px (2x) and 1280 px.
//   cargo build -p wsx -p wsx-daemon && node docs/design/agent-names/render.mjs [home|tui]
// `home`: only the Home rows; `tui`: only the TUI's Home and `@` list (tui.py), from the same fixture.
// Inside a task boundary Chrome cannot start its own sandbox: point CHROME_BIN at a script that
// adds --no-sandbox.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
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
const onlyHome = process.argv.includes("home");

// The lead names, by chat id; a project's first chat has the project's name as its id.
const NAMES = { wsx: "Juniper", "lead-set-limits": "Otter", "web-polish": "Fennel", webapp: "Basalt" };
// One chat has a title, so the chat's name, its id and its lead's name all differ.
const TITLES = { "lead-set-limits": "Disk limits" };
const GOALS = { "lead-set-limits": "Every tuning number is a setting a lead can change", "web-polish": "Make the phone screens calmer to read" };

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
for (const [chat, project] of [["wsx", "wsx"], ["lead-set-limits", "wsx"], ["web-polish", "wsx"], ["webapp", "webapp"]]) cli("chat", "new", chat, "-p", project);
for (const [chat, title] of Object.entries(TITLES)) cli("chat", "rename", chat, title);
// ^ A chat's agent is named by its `chat.json` (wsx_core::task::chats::lead_name): the fixture gives
// the words the pictures use, in place of the picked ones.
// ^ `web-polish` is a private chat (#597): its row carries the lock.
for (const [chat, lead] of Object.entries(NAMES)) {
  const file = path.join(wsxHome, "state/tasks/chats", chat, "chat.json");
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, "utf8")), lead, ...(chat === "web-polish" ? { private: true } : {}) }));
}
for (const [chat, goal] of Object.entries(GOALS)) fs.writeFileSync(path.join(wsxHome, "state/tasks/chats", chat, "goal.md"), goal);

// Each chat's log, oldest first; a message's minutes are before now.
const now = Date.now();
const log = (chat, entries) => fs.appendFileSync(path.join(wsxHome, "state/tasks/chats", chat, "log.jsonl"),
  entries.map(([minutes, entry]) => `${JSON.stringify({ ...entry, unix_ms: now - minutes * 60_000 })}\n`).join(""));
const owner = (id, text) => ({ kind: "message", id, from: "owner", text });
const reply = (id, to, text) => ({ kind: "reply", id, to: [to], text, quiet: false });
const delivered = (id) => ({ kind: "delivered", ids: [id] });
log("webapp", [
  [95, owner(31, "Is the signup page up?")], [95, delivered(31)],
  [92, reply(32, 31, "Yes. The signup page is live and its form check passes; the deploy ran on staging first.")],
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

const freePort = () => new Promise((resolve) => {
  const probe = net.createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); });
});
const port = await freePort();
const origin = `http://127.0.0.1:${port}`;
fs.writeFileSync(path.join(wsxHome, "config/web/mock.toml"), `id = "mock"
name = "wsx"
port = ${port}
public_origin = "${origin}"
panels = ["chat", "files", "terminal"]
theme = "default"

[access]
projects = "all"
capabilities = ["chat_send", "chat_answer", "task_view", "task_act"]
`, { mode: 0o600 });

cli("daemon", "recover");
// ^ `status` brings the config's projects into the new wsxd, which the web lists.
cli("status", "--json");
let server;
const stop = () => {
  server?.kill();
  spawnSync(wsx, ["daemon", "stop"], { env, timeout: 20_000 });
};
process.on("exit", stop);

if (onlyTui) {
  const screens = ["tui-home", "tui-at"].map((name) => ({ name, file: path.join(work, `${name}.html`) }));
  execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, projects[0].folder, ...screens.map((screen) => screen.file)], { env, stdio: "inherit" });
  const page = await launch({ captures: here, prefix: "", timeoutSeconds: 60 });
  await page.viewport(1200, 800, 2);
  for (const { name, file } of screens) {
    await page.send("Page.navigate", { url: `file://${file}` });
    await page.until(`location.href.endsWith("${name}.html") && !!document.querySelector('pre')`, "the screen did not load");
    const box = await page.evaluate("(({ width, height }) => ({ width, height }))(document.querySelector('pre').getBoundingClientRect())");
    await page.capture(name, { x: 0, y: 0, ...box, scale: 1 });
  }
  await page.cleanup();
  process.exit(0);
}

server = spawn(wsx, ["web", "serve", "mock"], { env, stdio: ["ignore", "ignore", "inherit"] });
for (let turn = 0; ; turn += 1) {
  if (await fetch(`${origin}/manifest.webmanifest`).then((answer) => answer.ok, () => false)) break;
  if (turn > 60) throw new Error("the web site did not start");
  await pause(250);
}

// Home at both widths; the Rename sheet, the main chat's menu and sheet, and the `@` list at
// 390 px (the lower part of the phone for the list).
const shots = [
  ["home", [["390", 390, 844, 2], ["1280", 1280, 800, 1]]],
  // ^ The side list with a chat open: its row is the selected one.
  ["home-open", [["1280", 1280, 800, 1]]],
  ["rename", [["390", 390, 844, 2]]],
  ["main-menu", [["390", 390, 844, 2]]],
  ["main-rename", [["390", 390, 844, 2]]],
  ["at", [["390", 390, 844, 2]]],
];
const page = await launch({ captures: here, prefix: "", timeoutSeconds: 120 });
await page.viewport(390, 844, 2);
await pair(page, `${origin}/`, cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1));
const linter = designLint({ evaluate: page.evaluate, captures: work, file: "names" });
for (const [kind, sizes] of shots) {
  if (onlyHome && !kind.startsWith("home")) continue;
  for (const [size, width, height, scale] of sizes) {
    await page.viewport(width, height, scale);
    // ^ A change of width lays the app out again, which would close a menu opened during it.
    await pause(600);
    if (kind === "home") {
      await page.go("#/");
      await page.until("document.querySelectorAll('.home-rows .row-link').length >= 4", "Home did not show");
    } else if (kind === "home-open") {
      await page.go("#/c/lead-set-limits");
      await page.until("!!document.querySelector('.home-rows .row-link[aria-current=page]')", "the open chat's row is not marked");
    } else if (kind !== "at") {
      // ^ `wsx` is its project's main chat: its sheet has the lead's name alone.
      // ^ From Home: the route may be the one already shown, with the menu of the shot before it open.
      await page.go("#/");
      await page.go(kind === "rename" ? "#/c/lead-set-limits" : "#/c/wsx");
      await page.until("!!document.querySelector('.bar .more-button')", "the chat has no ⋯ menu");
      await page.evaluate("document.querySelector('.bar .more-button').click()");
      await page.until("[...document.querySelectorAll('[role=menuitem]')].some((node) => node.textContent === 'Rename chat')", "the menu did not open");
      if (kind !== "main-menu") {
        await page.evaluate("[...document.querySelectorAll('[role=menuitem]')].find((node) => node.textContent === 'Rename chat').click()");
        await page.until("!!document.querySelector('dialog[open] input[name=lead]')", "the sheet did not open");
        if (kind === "main-rename" && await page.evaluate("!!document.querySelector('dialog[open] input[name=title]')")) throw new Error("the main chat's sheet asks for a name of the chat");
      }
    } else {
      await page.go("#/");
      await page.go("#/c/wsx");
      await page.until("!!document.querySelector('.composer textarea')", "the chat did not show");
      await page.evaluate("(() => { const field = document.querySelector('.composer textarea'); field.focus(); })()");
      await page.send("Input.insertText", { text: "@" });
      await page.until("document.querySelectorAll('.slash-option[data-two]').length >= 3", "the @ list did not show");
    }
    await animationsEnded(page.until);
    await pause(600);
    const name = `${kind}-lead-${size}`;
    await linter.lint(name);
    await (kind === "at" ? page.capture(name, { x: 0, y: 844 - 420, width: 390, height: 420, scale: 1 }) : page.capture(name));
    console.log(`${name}.png`);
  }
}
await linter.finish(async (message) => console.log(message));
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
process.exit(process.exitCode ?? 0);
