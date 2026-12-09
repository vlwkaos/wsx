// The pictures of README.md: two chats of a fixture wsx under .work/chat-timeline, drawn by
// target/debug/wsx. `today` is the built web and TUI as they are. `after` is a mockup, no product
// code changed: the same chats without the entries marked `gone` below, then the drawn screens
// edited (`WEB` below for the pages, tui.py for the terminal) with the lists and chips of `MOCK`.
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
const SIZES = [["390", 390, 900, 2], ["1280", 1280, 900, 1]];

// The chats' logs, oldest first: [minutes ago, entry, gone]. The words stand in for the real
// chats', which a task worker cannot read.
let id = 0;
const owner = (text) => ({ kind: "message", id: ++id, from: "owner", text });
const event = (text, short = {}) => ({ kind: "message", id: ++id, from: "events", text, short: [{ text, ...short }] });
const reply = (text, quiet = false) => ({ kind: "reply", id: ++id, to: [id - 1], text, quiet });
const state = (task, word) => event(`#${task} ${word}`, { task, state: word });
const asks = (text) => ({ ...reply(text), asks: true });
const post = (text, level) => ({ kind: "reply", id: ++id, to: [], text, post: true, level });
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
    [22, owner("#610 은 라이브야?")],
    [21, reply("Yes, #610 is live. #619 stopped: its scenario failed twice and I could not fix it.")],
    [14, post("The disk is 91% full: builds stop below 5% free.", "warn")],
    [11, { kind: "delivered", ids: [] }],
    [10, asks("Should the stopped note also show when you press Stop yourself?")],
  ],
};

// The tasks behind the lines: [chat, id, title, state, minutes since it changed, its log].
const asked = (minutes) => [[minutes + 2, { kind: "blocked", denials: [] }], [minutes, { kind: "message", mode: "add", text: "Take the small seed set." }]];
const TASKS = [
  ["kaos", 9, "Part 1 chain", "working", 110, [...asked(176), ...asked(164), ...asked(158), ...asked(110)]],
  ["wsx", 610, "Skill names without the owner prefix", "landed", 180, [], "A skill reads as /vet in the chat and the message line"],
  ["wsx", 616, "Reply and thread read the same", "ready", 55, [], "A reply and a thread say the same words", { paths_total: 2, after: { task: 620, because: "files", text: "after #620" } }],
  ["wsx", 617, "Show a running deploy per project", "waiting", 60, [], null, { waiting: { on: "owner", reason: "pick where the running deploy shows" } }],
  ["wsx", 618, "Fold long items in the TUI", "ready", 45, [], "A long item folds to three lines", { paths_total: 2, hold: "try it on your phone first" }],
  ["wsx", 619, "Resume a held lead after a restart", "failed", 70, []],
  ["wsx", 620, "A chat's timeline reads like a chat", "working", 27, []],
  ["wsx", 621, "Name the usage meter", "checking", 6, []],
];
// ^ The project's workflow steps and the one each task is on: the chip's words.
const STEPS = ["plan", "build", "review"].map((name) => ({ name, prompt: name }));
const AT = { 616: 2, 617: 0, 618: 2, 621: 2 };
// ^ For the count: the lead asks one more thing, then the owner answers it in its thread.
const QUESTION = "Keep the TUI header on one line at 80 columns?";

// The proposed lists, drawn over the built screens. A thread: [words, task, state, more, age].
const MOCK = {
  // ^ As the built app lists them: an approval is in the thread of the message that asked.
  mine: [
    ["Should the stopped note also show when you press Stop yourself?", null, "Your turn", "", "10m"],
    ["it failed", 619, "Stopped", "Resume a held lead after a restart", "1h", "build"],
    ["open, try it, then Land", 618, "Your turn", "Fold long items in the TUI", "45m"],
    ["pick where the running deploy shows", 617, "Your turn", "Show a running deploy per project", "1h", "plan"],
    ["check the skill name reads well on your phone", 610, "Your turn", "Skill names without the owner prefix", "3h"],
  ],
  rest: [
    ["A chat's timeline reads like a chat", 620, "In progress", "", "27m", "build"],
    ["Reply and thread read the same", 616, "In progress", "", "55m", "landing"],
    ["#610 은 라이브야?", null, "Done", "", "11m"],
  ],
  // [task, title, state, stage, nested under the row above]
  tasks: [
    [617, "Show a running deploy per project", "Your turn", "plan"],
    [618, "Fold long items in the TUI", "Your turn", null],
    [619, "Resume a held lead after a restart", "Stopped", "build"],
    [620, "A chat's timeline reads like a chat", "In progress", "build"],
    [616, "Reply and thread read the same", "In progress", "landing", true],
    [621, "Name the usage meter", "In progress", "checks"],
  ],
  stages: { 617: "plan", 619: "build", 620: "build", 616: "landing", 621: "checks" },
};
// ^ The lists once the lead asked one more thing, and once the owner answered it.
const mockAt = (step) => step === "asked" ? { ...MOCK, mine: [[QUESTION, null, "Your turn", "", "now"], ...MOCK.mine] }
  : step === "answered" ? { ...MOCK, rest: [[QUESTION, null, "Lead working", "", "now"], ...MOCK.rest] } : MOCK;
const OWNERS = ["Your turn", "Stopped"];

// The edits of a built page: the colours that go, the words that change and the new lists.
const WEB = `((mock, owners, name) => {
  // ^ The page's security policy refuses a style element and a style attribute, not a built sheet.
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('.task-chip .mark, .pill[data-kind="you"], .bubble[data-level] .bubble-tag { display: none !important; }'
    + '.bubble[data-asks] .bubble-box, .bubble[data-level] .bubble-box, .bubble[data-routine] .bubble-box { border-color: var(--color-hairline) !important; }'
    + '.pill[data-kind="tasks"] .icon, .tray[data-kind="tasks"] .icon { color: inherit !important; }'
    + '.mock-filter { margin: var(--space-2) var(--space-2) 0; align-self: flex-start; flex: 0 0 auto; }'
    // ^ Grey text: one size and colour, no box around a line, the role only in the header.
    + '.bubble-author[data-role]::after { content: none !important; }'
    + '.bubble-author, .mock-time { font-weight: normal !important; color: var(--color-muted) !important; }'
    + '.bubble[data-side="out"] .mock-line { align-self: flex-end; }'
    + '.bubble .thread-bar, .bubble-need, .need-line + .thread-bar { border: 0 !important; padding-inline: 0 !important; font-weight: normal !important; }'
    + '.thread-count { color: var(--color-muted) !important; font-weight: normal !important; }'
    + '.thread-bar[data-state="your_turn"] .thread-count, .bubble-need { color: var(--color-attention) !important; }'
    + '.thread-age, .thread-newest b, .need-check { display: none !important; }'
    + '.mock-chip { display: inline-block; margin-inline-start: var(--space-1); padding-inline: var(--space-1); border: var(--border-width) solid var(--color-hairline); border-radius: var(--radius-key); font-size: var(--font-size-sm); font-weight: normal; line-height: 1.3; color: var(--color-muted); }');
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  const chip = (word) => word ? '<span class="mock-chip">' + word + '</span>' : '';
  // ^ A waiting task's row: what to do, then its word, title and step.
  for (const line of document.querySelectorAll('.need-line')) {
    const what = line.querySelector('.need-what');
    const task = Number(/#(\\d+)/.exec(what.textContent)?.[1]);
    // ^ The word says it stopped; the line above need not.
    what.textContent = what.textContent.replace('stopped: it failed', 'it failed');
    const word = task === 619 ? 'Stopped' : 'Your turn';
    const title = mock.mine.concat(mock.rest).find((row) => row[1] === task)?.[3] ?? '';
    line.querySelector('.need-sub').innerHTML = '<b>' + word + '</b> · ' + title + chip(mock.stages[task]);
  }
  // ^ One line over a run: the name and the time; nothing under it.
  for (const bubble of document.querySelectorAll('.log > .bubble')) {
    const time = bubble.querySelector(':scope > .bubble-time');
    if (bubble.hasAttribute('data-first')) {
      let next = bubble;
      while (next && !next.querySelector(':scope > .bubble-time')) next = next.nextElementSibling;
      const clock = next?.querySelector(':scope > .bubble-time').textContent ?? '';
      let author = bubble.querySelector(':scope > .bubble-author');
      const line = author ?? document.createElement('p');
      if (!author) { line.className = 'bubble-author mock-line'; bubble.prepend(line); }
      line.insertAdjacentHTML('beforeend', '<span class="mock-time">' + (author ? ' · ' : '') + clock + '</span>');
    }
    if (time) time.hidden = true;
  }
  // ^ A thread's bar: its state and newest words; an approval's tag already says both.
  for (const bar of document.querySelectorAll('.thread-bar')) {
    if (bar.closest('.bubble')?.querySelector('.bubble-need')) { bar.hidden = true; continue; }
    const count = bar.querySelector('.thread-count');
    count.textContent = count.textContent.split(' · ')[0] + ' ·';
  }
  const count = document.querySelector('.pill[data-kind="threads"] .pill-count');
  if (count) count.textContent = String(mock.mine.length);
  if (name === 'thread') {
    document.querySelector('.thread-page .bar-title').insertAdjacentHTML('beforeend', '<span class="bar-state">#617' + chip(mock.stages[617]) + '</span>');
    return;
  }
  // Home's rows (the sidebar of a wide screen).
  for (const label of document.querySelectorAll('.row-label[data-tone="accent"]')) label.dataset.tone = 'attention';
  for (const line of document.querySelectorAll('.row-context')) if (line.textContent.endsWith('Waiting for your answer')) line.textContent = line.textContent.replace('Waiting for your answer', 'Your turn');
  const forYou = document.querySelector('[data-key="for-you"] .row-context');
  if (forYou) forYou.textContent = mock.mine.length + ' threads wait for you';
  if (!name) return;
  const state = (word) => owners.includes(word) ? '<span data-tone="attention">' + word + '</span>' : word;
  const row = (title, task, context, nest) => '<li class="need"' + (nest ? ' data-nest="1"' : '') + '><div class="row-link list-row"><button class="row-main row-open" type="button">'
    + '<span class="row-title"><span class="row-label">' + title + '</span>' + (task ? '<span class="task-number">#' + task + '</span>' : '') + '</span>'
    + '<span class="row-context">' + context + '</span></button></div></li>';
  // ^ Under the For you filter every row is the owner's turn, so only Stopped is said.
  const thread = ([words, task, word, more, age, stage]) => row(words, task,
    [name === 'foryou' && word === 'Your turn' ? '' : state(word), more, age].filter(Boolean).join(' · ') + chip(stage));
  const filter = (mine) => '<div class="segmented mock-filter">' + [['For you ' + mock.mine.length, mine], ['All ' + (mock.mine.length + mock.rest.length), !mine]]
    .map(([label, on]) => '<button class="button button-quiet button-sm" type="button" aria-pressed="' + on + '">' + label + '</button>').join('') + '</div>';
  const list = document.querySelector('.reservoir-list');
  const drawn = list.cloneNode(false);
  list.hidden = true;
  list.after(drawn);
  const band = (words) => '<li class="reservoir-band" data-band="chat">' + words + '</li>';
  if (name === 'tasks') drawn.innerHTML = mock.tasks.map(([task, title, word, stage, nest]) => row(title, task, state(word) + chip(stage), nest)).join('');
  if (name === 'foryou') {
    drawn.innerHTML = band('wsx › wsx') + mock.mine.map(thread).join('');
    document.querySelector('.bar-label').textContent = 'Threads';
    document.querySelector('.bar-state').hidden = true;
    drawn.closest('.reservoir').insertAdjacentHTML('beforebegin', filter(true));
  }
  if (name === 'threads') {
    // ^ The pill and the list say the same number.
    drawn.innerHTML = mock.mine.concat(mock.rest).map(thread).join('');
    drawn.closest('.reservoir-scroll').insertAdjacentHTML('afterbegin', filter(false));
  }
})`;
const edit = (page, name = "", step = "") => page.evaluate(`${WEB}(${JSON.stringify(mockAt(step))}, ${JSON.stringify(OWNERS)}, ${JSON.stringify(name)})`);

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
    // ^ A stop its lead had its time for reads Stopped (docs/tasks.md "Status").
    fs.writeFileSync(path.join(folder, "wsx.config.yml"), "tasks:\n  ownerReminder:\n    firstHours: 1\n");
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
  for (const [chat, task, title, taskState, since, log, changed, extra = {}] of TASKS) {
    const dir = path.join(wsxHome, "state/tasks", stores[chat], String(task));
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    fs.writeFileSync(path.join(dir, "task.json"), JSON.stringify({
      id: task, project: chat, project_id: stores[chat], project_path: folders[chat], default_branch: "main", base: "abc", branch: `wsx/t${task}`,
      working_copy: path.join(fixture, `t${task}`), pane_id: null, adapter: "claude", model: "opus", checks: [], agent_session: null, state: taskState,
      steps: STEPS, step: AT[task] ?? 1,
      revision: 1, title, ...extra, ...(extra.after ? { after: { ...extra.after, since_unix_ms: now - since * 60_000 } } : {}), created_by: `chat:${chat}`, created_unix_ms: now - 220 * 60_000, updated_unix_ms: now - since * 60_000, state_unix_ms: now - since * 60_000,
    }), { mode: 0o600 });
    // ^ "got an answer" is a line of today's web alone, read from the task's log.
    fs.writeFileSync(path.join(dir, "log.jsonl"), lines(after && task === 9 ? [] : log), { mode: 0o600 });
    if (changed) fs.writeFileSync(path.join(dir, "result.json"), JSON.stringify({ result: { status: "done", summary: changed, changed: [changed] } }), { mode: 0o600 });
  }

  const jsonl = (rows) => rows.map((row) => `${JSON.stringify(row)}\n`).join("");
  const wsxStore = path.join(wsxHome, "state/tasks", stores.wsx);
  fs.writeFileSync(path.join(wsxStore, "checks.jsonl"), jsonl([{ id: "c1", task: 610, revision: 1, commit: "abc", check: "the skill name reads well on your phone", pass_if: "it reads /vet", state: "open", unix_ms: now - 170 * 60_000, added_unix_ms: now - 170 * 60_000 }]), { mode: 0o600 });
  fs.writeFileSync(path.join(wsxStore, "approvals.jsonl"), jsonl([{ kind: "request", id: "a1", action: "push", commits: 3, chat: "wsx", unix_ms: now - 18 * 60_000 }]), { mode: 0o600 });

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
    const page = await launch({ captures: here, prefix: "", timeoutSeconds: 500 });
    await page.viewport(390, 844, 2);
    await pair(page, `${origin}/`, cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1));
    for (const chat of Object.keys(LEADS)) {
      for (const [size, width, height, scale] of SIZES) {
        await page.viewport(width, height, scale);
        await page.go("#/");
        await page.send("Page.reload");
        await pause(800);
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
        if (after) {
          await edit(page);
          await pause(600);
        }
        await page.capture(`${chat}-${variant}-${size}`);
        console.log(`${chat}-${variant}-${size}.png: ${JSON.stringify(await page.evaluate("[...document.querySelector('.log').children].map((node) => node.className.split(' ')[0] + ' ' + node.textContent.trim().slice(0, 40))"))}`);
      }
    }
    // The lists of the later three changes: For you (from Home), a chat's Threads and its tasks.
    for (const [name, hash, pill] of [["foryou", "#/for-you"], ["threads", "#/c/wsx", "threads"], ["tasks", "#/c/wsx", "tasks"]]) {
      for (const [size, width, height, scale] of SIZES.filter(([size]) => name !== "threads" || size === "390")) {
        await page.viewport(width, height, scale);
        await page.go("#/");
        await page.send("Page.reload");
        await pause(800);
        await page.go(hash);
        await page.until(pill ? `!!document.querySelector('.pill[data-kind="${pill}"]')` : "!!document.querySelector('.foryou .need')", `${name} did not show`);
        await pause(800);
        if (pill) await page.evaluate(`document.querySelector('.pill[data-kind="${pill}"]').click()`);
        await animationsEnded(page.until);
        await pause(1200);
        if (after) {
          await edit(page, name);
          await pause(600);
        }
        await page.capture(`${name}-${variant}-${size}`);
        console.log(`${name}-${variant}-${size}.png: ${JSON.stringify(await page.evaluate("[...document.querySelectorAll('.reservoir-list > li')].map((node) => node.textContent.trim().slice(0, 90))"))}`);
      }
    }
    const open = async (hash, ready, pill) => {
      await page.viewport(390, 900, 2);
      await page.go("#/");
      await page.send("Page.reload");
      await pause(800);
      await page.go(hash);
      await page.until(ready, `${hash} did not show`);
      await pause(800);
      if (pill) await page.evaluate(`document.querySelector('.pill[data-kind="${pill}"]').click()`);
      await animationsEnded(page.until);
      await pause(1200);
    };
    const tui = (name, chat, screen, cols) => {
      const file = path.join(fixture, `${name}.html`);
      execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, folders[chat], `${LEADS[chat]} (lead)`, String(cols), file, "", screen],
        { env: { ...env, ...(after ? { MOCK: JSON.stringify(mockAt(name.split("-")[0])) } : {}) }, stdio: "inherit" });
      return { name, file };
    };
    // A task's thread: where its step shows.
    await open("#/c/wsx", "!!document.querySelector('.need-line')");
    await page.evaluate("[...document.querySelectorAll('.need-line')].find((line) => line.textContent.includes('#617')).click()");
    await page.until("!!document.querySelector('.thread-page .bubble')", "the thread did not open");
    await animationsEnded(page.until);
    await pause(1000);
    if (after) await edit(page, "thread");
    await pause(600);
    await page.capture(`thread-${variant}-390`);
    // The count: the lead asks one more thing, then the owner answers it.
    const say = (entries) => fs.appendFileSync(path.join(wsxHome, "state/tasks/chats/wsx/log.jsonl"), lines(entries));
    const answered = [];
    for (const [step, entries] of [
      ["asked", [[1, { kind: "delivered", ids: [] }], [1, { kind: "reply", id: 900, to: [], text: QUESTION, asks: true }]]],
      ["answered", [[0, { kind: "message", id: 901, from: "owner", text: `> ${QUESTION}\n\nYes, one line.`, quote: 900, thread: "reply-900" }]]],
    ]) {
      say(entries);
      await open("#/c/wsx", "!!document.querySelector('.pill[data-kind=\"threads\"]')", "threads");
      if (after) await edit(page, "threads", step);
      await pause(600);
      await page.capture(`${step}-${variant}-390`);
      console.log(`${step}-${variant}-390.png: ${JSON.stringify(await page.evaluate("[document.querySelector('.pill[data-kind=\"threads\"] .pill-count').textContent, ...[...document.querySelectorAll('.reservoir-list:not([hidden]) > li')].map((node) => node.textContent.trim().slice(0, 70))]"))}`);
      if (step === "answered") answered.push(tui(`answered-${variant}-tui-80`, "wsx", "threads", 80));
    }
    // ^ The other TUI screens are drawn from the log without those two.
    const log = path.join(wsxHome, "state/tasks/chats/wsx/log.jsonl");
    fs.writeFileSync(log, fs.readFileSync(log, "utf8").split("\n").filter((line) => !/"id":90[01]\b/.test(line)).join("\n"));
    answered.push(tui(`thread-${variant}-tui-80`, "wsx", "thread", 80));
    const screens = [...Object.keys(LEADS).map((chat) => [chat, chat, "chat"]), ["foryou", "wsx", "foryou"], ["tasks", "wsx", "tasks"]]
      .flatMap(([name, chat, screen]) => [80, 160].map((cols) => ({ chat, cols, screen, name: `${name}-${variant}-tui-${cols}`, file: path.join(fixture, `${name}-${cols}.html`) })));
    for (const { chat, cols, screen, file } of screens) {
      execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, folders[chat], `${LEADS[chat]} (lead)`, String(cols), file, after && screen === "chat" && chat === "kaos" ? PAUSED : "", screen], { env: { ...env, ...(after ? { MOCK: JSON.stringify(MOCK) } : {}) }, stdio: "inherit" });
    }
    await page.viewport(1500, 900, 2);
    for (const { name, file } of [...screens, ...answered]) {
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

for (const variant of (process.env.VARIANTS ?? "today,after").split(",")) await draw(variant);
process.exit(0);
