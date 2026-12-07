// Renders README.md's pictures: the real TUI of target/debug/wsx in a PTY (tui.py) over a fixture
// wsx of its own under .work/items-fold, at 80 and 160 columns.
//   cargo build -p wsx -p wsx-daemon && node docs/design/tui-items-fold/render.mjs now|proposal
// `now`: the build as it is. `proposal`: a build with the fold, which also presses `-`.
// The fixture's task records are written by hand: real ones wait on this machine's load.
// Inside a task boundary Chrome cannot start its own sandbox: point CHROME_BIN at a script that
// adds --no-sandbox.
import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/items-fold");
const fixture = path.join(work, "f");
const wsx = path.join(root, "target/debug/wsx");
const mode = process.argv[2] === "proposal" ? "proposal" : "now";

fs.rmSync(fixture, { recursive: true, force: true });
const home = path.join(fixture, "h"), wsxHome = path.join(fixture, "w"), bin = path.join(fixture, "bin");
const project = path.join(fixture, "wsx");
for (const folder of [fixture, home, bin, project, wsxHome, path.join(wsxHome, "config"), path.join(wsxHome, "state")]) fs.mkdirSync(folder, { recursive: true, mode: 0o700 });
const env = {
  HOME: home, WSX_HOME: wsxHome, WSX_SOCKET: path.join(wsxHome, "state/wsx.sock"), WSX_DAEMON_BIN: path.join(root, "target/debug/wsxd"),
  WSX_EXIT_WITH_PID: String(process.pid), PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`, SHELL: "/bin/sh", TERM: "xterm-256color", LANG: "en_US.UTF-8",
  GIT_CEILING_DIRECTORIES: fixture,
};
// ^ No real agent may start from the fixture.
fs.writeFileSync(path.join(bin, "claude"), "#!/bin/sh\nexit 1\n", { mode: 0o755 });

const git = (...argv) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.invalid", ...argv], { cwd: project, env, encoding: "utf8" });
git("init", "-q", "-b", "main");
fs.writeFileSync(path.join(project, "wsx.config.yml"), "tasks: {}\n");
git("add", ".");
git("commit", "-q", "-m", "start");
const base = git("rev-parse", "HEAD").trim();
fs.writeFileSync(path.join(wsxHome, "config/config-v2.toml"), `resume_agents_on_restore = false\n[[projects]]\nname = "wsx"\npath = ${JSON.stringify(project)}\n`);
const cli = (...argv) => execFileSync(wsx, argv, { cwd: project, env, encoding: "utf8" });
cli("chat", "new", "wsx", "-p", "wsx");
// ^ The lead's name is picked at random: one name for every picture.
const chatFile = path.join(wsxHome, "state/tasks/chats/wsx/chat.json");
fs.writeFileSync(chatFile, JSON.stringify({ ...JSON.parse(fs.readFileSync(chatFile, "utf8")), lead: "Otter" }));

const now = Date.now();
const tasks = path.join(wsxHome, "state/tasks");
const projectId = fs.readdirSync(tasks).find((name) => name.startsWith("wsx-"));
const task = (id, title, minutes, state, waiting) => {
  const folder = path.join(tasks, projectId, String(id));
  fs.mkdirSync(folder, { mode: 0o700 });
  const at = now - minutes * 60_000;
  fs.writeFileSync(path.join(folder, "task.json"), JSON.stringify({
    id, title, project: "wsx", project_id: projectId, project_path: project, default_branch: "main", base, branch: `wsx/t${id}`,
    working_copy: `${project}-t${id}`, pane_id: null, adapter: "claude", model: "opus", effort: "high", checks: [], step: 0, env: {},
    check_timeout_secs: 1200, agent_session: null, state, ...(waiting && { waiting }), revision: state === "working" ? 0 : 1,
    paths: [], paths_total: 0, created_by: "owner", created_unix_ms: at, updated_unix_ms: at, state_unix_ms: at,
  }), { mode: 0o600 });
};
task(1, "Slash skills colored in chat messages", 12, "working");
task(2, "Lead naming: owner names the lead", 40, "ready");
task(3, "Usage screen: cost by agent", 55, "waiting", { on: "owner", reason: "pick the order of the cost columns" });
// ^ 12 open To check items over five landed tasks.
const landed = [
  ["Home rows: one selected block", ["the selected row is one block", "its words keep their colours", "the folder heading stays"]],
  ["Chat sidebar at a wide terminal", ["the sidebar shows beside the chat", "Enter gives the chat the keys", "narrow screens keep one column"]],
  ["Markdown in the TUI chat", ["a table keeps its columns", "a code block is set apart"]],
  ["Working indicator animates", ["the spinner moves in the chat", "the Home row spins too"]],
  ["Wrapped message line", ["a long line wraps", "the cursor stays on its line"]],
];
let count = 0;
const checks = [];
landed.forEach(([title, items], at) => {
  const id = 4 + at;
  task(id, title, 300 - at * 20, "landed");
  for (const check of items) {
    count += 1;
    checks.push({ id: `c${count}`, task: id, revision: 1, commit: base, check, where: "wsx chat", pass_if: "it reads as the words say", state: "open", unix_ms: now - (200 - count) * 60_000 });
  }
});
fs.writeFileSync(path.join(tasks, projectId, "checks.jsonl"), checks.map((item) => `${JSON.stringify(item)}\n`).join(""), { mode: 0o600 });

const owner = (id, text) => ({ kind: "message", id, from: "owner", text });
const reply = (id, to, text) => ({ kind: "reply", id, to: [to], text, quiet: false });
const entries = [];
[
  ["What is left of the chat screen work?", "Five tasks landed today: the Home rows, the wide sidebar, markdown, the working indicator and the wrapped message line. Their To check items wait for you."],
  ["And the lead naming?", "#2 is ready. It names the lead in the chat's name, and its checks passed. Say land, or what to change."],
  ["Is anything still running?", "#1 is working: slash skills get a colour in messages and the message line. I will say when it is ready."],
  ["Usage screen?", "#3 asks one thing: the order of the cost columns."],
].forEach(([asked, said], at) => {
  const id = at * 2 + 1, minutes = 40 - at * 9;
  entries.push([minutes, owner(id, asked)], [minutes, { kind: "delivered", ids: [id] }], [minutes - 2, reply(id + 1, id, said)]);
});
fs.appendFileSync(path.join(tasks, "chats/wsx/log.jsonl"), entries.map(([minutes, entry]) => `${JSON.stringify({ ...entry, unix_ms: now - minutes * 60_000 })}\n`).join(""));

cli("daemon", "recover");
cli("status", "--json");
process.on("exit", () => spawnSync(wsx, ["daemon", "stop", "--force"], { env, timeout: 20_000 }));
execFileSync("python3", ["-B", path.join(here, "tui.py"), mode, wsx, project, work], { env, stdio: "inherit" });

const page = await launch({ captures: here, prefix: "", timeoutSeconds: 120 });
for (const file of fs.readdirSync(work).filter((name) => name.startsWith(`${mode}-`) && name.endsWith(".html")).sort()) {
  await page.viewport(1500, 900, 2);
  await page.send("Page.navigate", { url: `file://${path.join(work, file)}` });
  await page.until(`location.href.endsWith(${JSON.stringify(file)}) && !!document.querySelector('pre')`, "the screen did not load");
  const box = await page.evaluate("(({ width, height }) => ({ width, height }))(document.querySelector('pre').getBoundingClientRect())");
  await page.capture(file.replace(/\.html$/, ""), { x: 0, y: 0, ...box, scale: 1 });
}
await page.cleanup();
process.exit(0);
