// The pictures of README.md: two chats of a fixture wsx under .work/chat-timeline, drawn by
// target/debug/wsx. `today` is the built web and TUI as they are. `after` is the same chats
// without the entries marked `gone` below, with the paused header written into the drawn screen:
// a mockup, no product code changed.
//   cargo build -p wsx -p wsx-daemon && node docs/design/chat-timeline/render.mjs
// Inside a task boundary Chrome cannot start its own sandbox: point CHROME_BIN at a script that
// adds --no-sandbox.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { animationsEnded, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/chat-timeline");
const wsx = path.join(root, "target/debug/wsx");
const PAUSED = "paused until 13:30";
const LEADS = { kaos: "Falcon", wsx: "Rowan" };

// The chats' logs, oldest first: [minutes ago, entry, gone]. The words stand in for the real
// chats', which a task worker cannot read.
let id = 0;
const owner = (text) => ({ kind: "message", id: ++id, from: "owner", text });
const event = (text, short = {}) => ({ kind: "message", id: ++id, from: "events", text, short: [{ text, ...short }] });
const reply = (text, quiet = false) => ({ kind: "reply", id: ++id, to: [id - 1], text, quiet });
const state = (task, word) => event(`#${task} ${word}`, { task, state: word });
const gone = true;
const LOGS = {
  kaos: [
    [190, owner("Part 1 체인 지금 어디까지야?")],
    [188, reply("#9 is building the Part 1 chain. It asked about the seed data; I'm answering it now.")],
    [180, state(9, "waiting"), gone],
    [168, event("#9 stalled: no progress for 20 min", { task: 9 }), gone],
    [167, reply("Told #9 to take the small seed set first.", true), gone],
    [150, state(9, "working"), gone],
    [149, reply("#9 is past step 7 of 12; nothing for you yet.", true), gone],
    [120, event("check-in: kaos #9: Part 1 chain should be done. Read ~/ws/kaos-t9/report.md and tell the owner."), gone],
    [96, { kind: "rotated", tokens: 223000, reason: "idle over 60 min with 223k context" }, gone],
    [90, { kind: "rotated", tokens: 41000, reason: "the chat's instructions changed" }, gone],
    [70, { kind: "limit", until: "11:00" }, gone],
    [50, { kind: "limit" }, gone],
    [40, reply("Part 1 chain is done: all 12 steps pass on the small seed set. Part 2 starts when you say so.")],
    [30, owner("좋아, Part 2 시작해")],
    [29, reply("Started #10 for Part 2. I'll tell you when it needs you.")],
    [8, { kind: "limit", until: "13:30" }, gone],
  ],
  wsx: [
    [200, owner("이 부분을 어떻게 해야 좋은 ux가 될까")],
    [196, reply("Most of those lines are wsx's own upkeep. I'm having #620 draw the chat without them.")],
    [180, state(610, "landed"), gone],
    [170, event("release of 5f2a9c1d0b3e succeeded after 210 s: #610 live"), gone],
    [160, event("pruned: removed 2 build folders in ~/ws/wsx-t604"), gone],
    [159, event("pruned: removed ~/ws/wsx-t598"), gone],
    [150, event("Approved land #611", { task: 611 }), gone],
    [140, event("deploy of 8c31aa90e2f4 failed (exit 1)"), gone],
    [138, reply("The deploy failed on a locked file; I removed it and ran it again.", true), gone],
    [120, event("chat web-polish has had no message and no open task for a while: close it with `wsx chat close web-polish` if it is done, or leave it"), gone],
    [100, { kind: "rotated", tokens: 190000, reason: "the chat's instructions changed" }, gone],
    [90, { kind: "sent", to: "kaos", text: "Rowan here: the owner finds the timeline noisy. Which lines do you read?" }],
    [60, state(617, "waiting"), gone],
    [30, owner("최대한 채팅처럼 보이게 해줘봐")],
    [28, reply("On it: #620 draws mockups first, then builds what you agree to.")],
    [27, state(620, "working"), gone],
  ],
};

// The tasks behind the lines: [chat, id, title, state, minutes since it changed, its log].
const asked = (minutes) => [[minutes + 2, { kind: "blocked", denials: [] }], [minutes, { kind: "message", mode: "add", text: "Take the small seed set." }]];
const TASKS = [
  ["kaos", 9, "Part 1 chain", "working", 110, [...asked(176), ...asked(164), ...asked(158), ...asked(110)]],
  ["wsx", 610, "Skill names without the owner prefix", "landed", 180, [], "A skill reads as /vet in the chat and the message line"],
  ["wsx", 617, "Show a running deploy per project", "waiting", 60, []],
  ["wsx", 620, "A chat's timeline reads like a chat", "working", 27, []],
];

const freePort = () => new Promise((resolve) => {
  const probe = net.createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); });
});

async function draw(variant) {
  const after = variant === "after";
  const fixture = path.join(work, variant);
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
  const folders = Object.fromEntries(Object.keys(LEADS).map((name) => {
    const folder = path.join(fixture, name);
    fs.mkdirSync(folder);
    const git = (...argv) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.invalid", ...argv], { cwd: folder, env });
    git("init", "-q", "-b", "main");
    fs.writeFileSync(path.join(folder, "wsx.config.yml"), "tasks: {}\n");
    git("add", ".");
    git("commit", "-q", "-m", "start");
    return [name, folder];
  }));
  fs.writeFileSync(path.join(wsxHome, "config/config-v2.toml"), "resume_agents_on_restore = false\n" + Object.entries(folders).map(([name, folder]) => `[[projects]]\nname = "${name}"\npath = ${JSON.stringify(folder)}\n`).join(""));
  const cli = (...argv) => execFileSync(wsx, argv, { cwd: folders.wsx, env, encoding: "utf8" });
  for (const chat of Object.keys(LEADS)) cli("chat", "new", chat, "-p", chat);

  const now = Date.now();
  // ^ A message with no `delivered` after it reads as still waiting for the lead.
  const lines = (entries) => entries.flatMap(([minutes, entry]) => [entry, ...(entry.kind === "message" && entry.id ? [{ kind: "delivered", ids: [entry.id] }] : [])]
    .map((each) => `${JSON.stringify({ ...each, unix_ms: now - minutes * 60_000 })}\n`)).join("");
  const stores = {};
  for (const [chat, lead] of Object.entries(LEADS)) {
    const dir = path.join(wsxHome, "state/tasks/chats", chat);
    const meta = JSON.parse(fs.readFileSync(path.join(dir, "chat.json"), "utf8"));
    stores[chat] = meta.repos[0];
    fs.writeFileSync(path.join(dir, "chat.json"), JSON.stringify({ ...meta, lead }));
    fs.writeFileSync(path.join(dir, "log.jsonl"), lines(LOGS[chat].filter((entry) => !after || !entry[2])));
  }
  for (const [chat, task, title, taskState, since, log, changed] of TASKS) {
    const dir = path.join(wsxHome, "state/tasks", stores[chat], String(task));
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    fs.writeFileSync(path.join(dir, "task.json"), JSON.stringify({
      id: task, project: chat, project_id: stores[chat], project_path: folders[chat], default_branch: "main", base: "abc", branch: `wsx/t${task}`,
      working_copy: path.join(fixture, `t${task}`), pane_id: null, adapter: "claude", model: "m", checks: [], agent_session: null, state: taskState,
      revision: 1, title, ...(taskState === "waiting" ? { waiting: { on: "owner", reason: "pick where the running deploy shows" } } : {}), created_by: `chat:${chat}`, created_unix_ms: now - 220 * 60_000, updated_unix_ms: now - since * 60_000, state_unix_ms: now - since * 60_000,
    }), { mode: 0o600 });
    // ^ "got an answer" is a line of today's web alone, read from the task's log.
    fs.writeFileSync(path.join(dir, "log.jsonl"), lines(after && task === 9 ? [] : log), { mode: 0o600 });
    if (changed) fs.writeFileSync(path.join(dir, "result.json"), JSON.stringify({ result: { status: "done", summary: changed, changed: [changed] } }), { mode: 0o600 });
  }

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
capabilities = ["chat_send", "chat_answer", "task_view", "task_act", "terminal_view", "terminal_input"]
`, { mode: 0o600 });
  cli("daemon", "recover");
  cli("status", "--json");
  const server = spawn(wsx, ["web", "serve", "mock"], { env, stdio: ["ignore", "ignore", "inherit"] });
  try {
    for (let turn = 0; ; turn += 1) {
      if (await fetch(`${origin}/manifest.webmanifest`).then((answer) => answer.ok, () => false)) break;
      if (turn > 60) throw new Error("the web site did not start");
      await pause(250);
    }
    const page = await launch({ captures: here, prefix: "", timeoutSeconds: 120 });
    await page.viewport(390, 844, 2);
    await pair(page, `${origin}/`, cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1));
    for (const chat of Object.keys(LEADS)) {
      for (const [size, width, height, scale] of [["390", 390, 900, 2], ["1280", 1280, 900, 1]]) {
        await page.viewport(width, height, scale);
        await page.go("#/");
        await page.go(`#/c/${chat}`);
        await page.until(`document.querySelector('.bar-projects')?.textContent.includes('${LEADS[chat]}') && !!document.querySelector('.log .bubble')`, `${chat} did not show`);
        await animationsEnded(page.until);
        await pause(1500);
        if (after && chat === "kaos") {
          // ^ The second line says the pause alone: with the lead's name beside it a phone cuts both.
          await page.evaluate(`(() => { const title = document.querySelector('.bar-title');
            for (const node of title.querySelectorAll('.bar-projects, .bar-model, .bar-state')) node.hidden = true;
            const word = title.appendChild(document.createElement('span')); word.className = 'bar-state'; word.textContent = '${PAUSED}'; })()`);
          await animationsEnded(page.until);
          await pause(600);
        }
        await page.capture(`${chat}-${variant}-${size}`);
        console.log(`${chat}-${variant}-${size}.png: ${JSON.stringify(await page.evaluate("[...document.querySelector('.log').children].map((node) => node.className.split(' ')[0] + ' ' + node.textContent.trim().slice(0, 40))"))}`);
      }
    }
    const screens = Object.keys(LEADS).flatMap((chat) => [80, 160].map((cols) => ({ chat, cols, name: `${chat}-${variant}-tui-${cols}`, file: path.join(fixture, `${chat}-${cols}.html`) })));
    for (const { chat, cols, file } of screens) {
      execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, folders[chat], `${LEADS[chat]} (lead)`, String(cols), file, after && chat === "kaos" ? PAUSED : ""], { env, stdio: "inherit" });
    }
    await page.viewport(1500, 900, 2);
    for (const { name, file } of screens) {
      await page.send("Page.navigate", { url: `file://${file}` });
      await page.until(`location.href.endsWith(${JSON.stringify(path.basename(file))}) && !!document.querySelector('pre')`, "the screen did not load");
      const box = await page.evaluate("(({ width, height }) => ({ width, height }))(document.querySelector('pre').getBoundingClientRect())");
      await page.capture(name, { x: 0, y: 0, ...box, scale: 1 });
      console.log(`${name}.png`);
    }
    if (page.problems.length) console.log(page.problems.join("\n"));
    await page.cleanup();
  } finally {
    server.kill();
    spawnSync(wsx, ["daemon", "stop"], { env, timeout: 20_000 });
  }
}

for (const variant of ["today", "after"]) await draw(variant);
process.exit(0);
