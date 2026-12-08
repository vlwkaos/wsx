// Pictures of README.md "Reply and thread" at 390 px (2x): the web client of target/debug/wsx over
// a fixture wsx under .work/reply-pick. "today": Reply on a main-chat bubble. "after": the thread a
// Reply would open, which is the thread page the build already has (the route of a root's key) with
// the log the proposal would write (a message in a thread carries `thread`, no quote line).
//   cargo build -p wsx -p wsx-daemon && node docs/design/task-threads/reply-pick/render.mjs
// Inside a task boundary Chrome cannot start its own sandbox: CHROME_BIN is a script adding --no-sandbox.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch, pair, pause } from "../../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../../..");
const work = path.join(root, ".work/reply-pick");
const fixture = path.join(work, "f");
const wsx = path.join(root, "target/debug/wsx");
fs.rmSync(fixture, { recursive: true, force: true });
const home = path.join(fixture, "h"), wsxHome = path.join(fixture, "w"), bin = path.join(fixture, "bin");
for (const folder of [home, bin, path.join(wsxHome, "config/web"), path.join(wsxHome, "state")]) fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
const env = {
  HOME: home, WSX_HOME: wsxHome, WSX_SOCKET: path.join(wsxHome, "state/wsx.sock"), WSX_DAEMON_BIN: path.join(root, "target/debug/wsxd"),
  WSX_EXIT_WITH_PID: String(process.pid), PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`, SHELL: "/bin/sh", TERM: "xterm-256color", LANG: "en_US.UTF-8",
  GIT_CEILING_DIRECTORIES: fixture,
};
fs.writeFileSync(path.join(bin, "claude"), `#!/bin/sh\nexec python3 ${JSON.stringify(path.join(root, "scripts/fake-claude-stream.py"))} "$@"\n`, { mode: 0o755 });
const folder = path.join(fixture, "wsx");
fs.mkdirSync(folder);
const git = (...argv) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.invalid", ...argv], { cwd: folder, env });
git("init", "-q", "-b", "main");
fs.writeFileSync(path.join(folder, "wsx.config.yml"), "tasks: {}\n");
git("add", ".");
git("commit", "-q", "-m", "start");
fs.writeFileSync(path.join(wsxHome, "config/config-v2.toml"), `resume_agents_on_restore = false\n[[projects]]\nname = "wsx"\npath = ${JSON.stringify(folder)}\n`);
const cli = (...argv) => execFileSync(wsx, argv, { cwd: folder, env, encoding: "utf8" });
cli("chat", "new", "wsx", "-p", "wsx");
const chatDir = path.join(wsxHome, "state/tasks/chats/wsx");
const file = path.join(chatDir, "log.jsonl");
fs.writeFileSync(path.join(chatDir, "chat.json"), JSON.stringify({ ...JSON.parse(fs.readFileSync(path.join(chatDir, "chat.json"), "utf8")), lead: "Juniper" }));

// The log, oldest first; a message's minutes are before now.
const now = Date.now();
const line = (minutes, entry) => `${JSON.stringify({ ...entry, unix_ms: now - minutes * 60_000 })}\n`;
const owner = (id, text, more = {}) => ({ kind: "message", id, from: "owner", text, ...more });
const reply = (id, to, text, more = {}) => ({ kind: "reply", id, to: [to], text, quiet: false, ...more });
const delivered = (id) => ({ kind: "delivered", ids: [id] });
const ROOT = "Two tasks run: #3 fixes the login redirect and #4 writes the fees CSV.";
const START = [[40, owner(1, "What runs now?")], [40, delivered(1)], [38, reply(2, 1, ROOT)]];
const log = (entries, replace = false) => (replace ? fs.writeFileSync : fs.appendFileSync)(file, entries.map(([minutes, entry]) => line(minutes, entry)).join(""));
const TODAY = [[9, owner(3, `> ${ROOT}\n\nDoes #4 add the totals row?`, { quote: 2 })], [9, delivered(3)], [8, reply(4, 3, "Yes: one totals row per currency, under the fee lines.", { quote: 3 })]];
const AFTER = [[9, owner(3, "Does #4 add the totals row?", { thread: "reply-2" })], [9, delivered(3)], [8, reply(4, 3, "Yes: one totals row per currency, under the fee lines.")]];
const LATER = [[5, owner(5, "What did the morning digest say about disk?")], [5, delivered(5)], [4, reply(6, 5, "Disk is at 61 %; nothing to clean yet.")]];

const port = await new Promise((resolve) => { const probe = net.createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); }); });
const origin = `http://127.0.0.1:${port}`;
fs.writeFileSync(path.join(wsxHome, "config/web/mock.toml"), `id = "mock"\nname = "wsx"\nport = ${port}\npublic_origin = "${origin}"\npanels = ["chat", "files", "terminal"]\ntheme = "default"\n\n[access]\nprojects = "all"\ncapabilities = ["chat_send", "chat_answer", "task_view", "task_act", "terminal_view", "terminal_input"]\n`, { mode: 0o600 });
cli("daemon", "recover");
cli("status", "--json");
const server = spawn(wsx, ["web", "serve", "mock"], { env, stdio: ["ignore", "ignore", "inherit"] });
process.on("exit", () => { server.kill(); spawnSync(wsx, ["daemon", "stop"], { env, timeout: 20_000 }); });
for (let turn = 0; ; turn += 1) {
  if (await fetch(`${origin}/manifest.webmanifest`).then((answer) => answer.ok, () => false)) break;
  if (turn > 60) throw new Error("the web site did not start");
  await pause(250);
}

const page = await launch({ captures: here, prefix: "", timeoutSeconds: 180 });
const { send, evaluate, until, go, capture } = page;
await page.viewport(390, 844, 2);
await pair(page, `${origin}/`, cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1));
const touch = async (at, hold = 0) => {
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
  if (hold) await pause(hold);
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
};
const open = async (route, wait) => {
  await go("#/");
  await pause(300);
  await go(route);
  await until(wait, `${route}: not shown`);
  await pause(700);
};
const chatLog = (route) => open(route, "document.querySelectorAll('.log article').length >= 2");
const words = (what) => evaluate(`(() => { const row = [...document.querySelectorAll('.log article')].find((node) => node.textContent.includes(${JSON.stringify(what)})); return row && { x: Math.round(row.getBoundingClientRect().left + 40), y: Math.round(row.querySelector('.prose, .markdown, p').getBoundingClientRect().top + 8) }; })()`);

// Today: a double tap on a main-chat bubble, Reply, the quote over the composer, the sent message.
log(START, true);
await chatLog("#/c/wsx");
let point = await words("Two tasks run");
for (let attempt = 0; attempt < 5 && !(await evaluate("!!document.querySelector('.reply-menu')")); attempt += 1) { await touch(point, 30); await touch(point, 30); await pause(300); }
await until("!!document.querySelector('.reply-menu')", "the double tap opened no menu");
await capture("today-1-menu");
await evaluate("[...document.querySelectorAll('.reply-menu button')].find((node) => node.textContent.trim() === 'Reply').click()");
await until("!!document.querySelector('.composer .reply-quote-text')", "Reply put no quote over the composer");
await send("Input.insertText", { text: "Does #4 add the totals row?" });
await pause(400);
await capture("today-2-reply");
// ^ Sent: the page takes a new read, with no draft and no quote.
await evaluate("(() => { const field = document.querySelector('.composer textarea'); field.focus(); field.select(); document.execCommand('delete'); })()");
log(TODAY);
await send("Page.reload");
await pause(1500);
await chatLog("#/c/wsx");
await capture("today-3-main");

// After: the thread opens with the composer in it; what is written there stays there.
log(START, true);
await open("#/c/wsx/thread/reply-2", "!!document.querySelector('.thread-page .thread-log article') && !!document.querySelector('.thread-page textarea')");
await evaluate("document.querySelector('.thread-page textarea').focus()");
await send("Input.insertText", { text: "Does #4 add the totals row?" });
await pause(400);
await capture("after-1-thread");
await evaluate("(() => { const field = document.querySelector('.thread-page textarea'); field.select(); document.execCommand('delete'); })()");
log(AFTER);
await open("#/c/wsx/thread/reply-2", "document.querySelectorAll('.thread-page .thread-log article').length >= 3");
await capture("after-2-thread");
log(LATER);
await chatLog("#/c/wsx");
await until("!!document.querySelector('.thread-bar')", "the main chat shows no thread bar");
await capture("after-3-main");

// The terminal's screens, written as pages of painted cells by tui.py from the same fixture.
execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, fixture, work], { env, stdio: "inherit" });
await page.viewport(900, 520, 2);
for (const name of ["today-r", "after-thread", "after-main"]) {
  await send("Page.navigate", { url: `file://${path.join(work, `tui-${name}.html`)}` });
  await until(`location.href.endsWith("tui-${name}.html") && !!document.querySelector('pre')`, "the screen did not load");
  const box = await evaluate("(({ width, height }) => ({ width, height }))(document.querySelector('pre').getBoundingClientRect())");
  await capture(`tui-${name}`, { x: 0, y: 0, ...box, scale: 1 });
}
console.log(`captured into ${here}`);
await page.cleanup();
process.exit(0);
