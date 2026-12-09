// The pictures of README.md: one fixture wsx per scene under .work/chat-scenarios, drawn by
// target/debug/wsx. `today` is the built web and TUI as they are. `after` is a mockup, no product
// code changed: the same scene without the entries marked `gone` (what wsx-core would not give the
// owner), then the drawn screens edited (`WEB` below for the pages, tui.py for the terminal).
//   cargo build -p wsx -p wsx-daemon && SCENES=away,asked VARIANTS=today node docs/design/chat-scenarios/render.mjs
// Inside a task boundary Chrome cannot start its own sandbox: point CHROME_BIN at a script that
// adds --no-sandbox. The words stand in for the real chats', which a task worker cannot read.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { animationsEnded, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/chat-scenarios");
const wsx = path.join(root, "target/debug/wsx");
const LEADS = { kaos: "Falcon", wsx: "Rowan" };
const SIZES = [["390", 390, 900, 2], ["1280", 1280, 900, 1]];
const COLS = [80, 160];

// A log entry: [minutes ago, entry, gone]. `gone`: wsx-core's `chat_rows` gives the owner no row for it.
let id = 0;
const owner = (text, more = {}) => ({ kind: "message", id: ++id, from: "owner", text, ...more });
const event = (text, short = {}) => ({ kind: "message", id: ++id, from: "events", text, short: [{ text, ...short }] });
const lead = (text, more = {}) => ({ kind: "reply", id: ++id, to: [], text, ...more });
const answer = (text, more = {}) => ({ kind: "reply", id: ++id, to: [id - 1], text, ...more });
const state = (task, word) => event(`#${task} ${word}`, { task, state: word });
const gone = true;

const TITLES = {
  610: "Skill names without the owner prefix", 616: "Reply and thread read the same", 617: "Show a running deploy per project",
  618: "Fold long items in the TUI", 619: "Resume a held lead after a restart", 620: "A chat's timeline reads like a chat", 621: "Name the usage meter",
};
// The tasks: [id, state, minutes since it changed, extra record fields, its own log, what it changed].
const task = (id, state, since, extra = {}, log = [], changed = null) => ({ id, state, since, extra, log, changed });
const blocked = (minutes) => [[minutes + 2, { kind: "blocked", denials: [] }], [minutes, { kind: "message", mode: "add", text: "Take the small seed set." }]];
const waiting = (reason) => ({ waiting: { on: "owner", reason } });
const items = (id, ...checks) => checks.map((check, at) => ({ id: `c${id}${at}`, task: id, revision: 1, commit: "abc", check, pass_if: "it reads well", state: "open", unix_ms: 0, added_unix_ms: 0 }));
// The proposed lists, for the lists and the TUI's cells: an ask is [words, task, word, title, age, stage].
const ask = (words, task, word, title, age, stage) => [words, task, word, title, age, stage];

const SCENES = {
  // The owner's phone capture: hours away, then the stretch of the main chat.
  away: {
    chat: "wsx", read: 286, left: 300,
    log: [
      [290, owner("#619 어디까지 됐어?")],
      [286, answer("#619 landed. I tested this with unit tests only, not on a phone, so the iPhone keyboard part still needs you to try it.")],
      [100, event("deploy of da7cac1d0015 succeeded after 179 s: #619 live"), gone],
      [95, lead("#619 is live. Three things need a look on your phone: they are in To check.")],
      [40, lead("wsx #620 waits on you for 4 h 0 min: look at the new mockups, then pick how to build", { post: true, level: "warn" }), gone],
      [6, owner("> #620: look at the new mockups, then pick how to build\n\nWhat is that Warn message in the chat?")],
      [5, answer("That message is your phone's reminder saved into the chat. wsx sends it as a lead reply so the push goes out. Should #620 keep it out of the chat?", { asks: true })],
    ],
    tasks: [
      task(619, "landed", 100, {}, [[100, { kind: "closed", discarded: false }, gone]], "Reply and thread read the same words"),
      task(620, "waiting", 240, waiting("look at the new mockups, then pick how to build"), [...blocked(230), ...blocked(200)].map(([minutes, entry]) => [minutes, entry, gone])),
    ],
    checks: items(619, "the reply opens its thread", "the thread bar says who is to answer", "Reply on a landed message works"),
    mine: [ask("check 3 things", 619, "Your turn", "Reply and thread read the same", "1h"), ask("look at the new mockups, then pick how to build", 620, "Your turn", "A chat's timeline reads like a chat", "4h", "build")],
    asks: { 620: "look at the new mockups, then pick how to build" },
  },
  // A task asks a question: its card in the chat, its thread.
  asked: {
    chat: "wsx", read: 79, left: null,
    log: [
      [80, owner("running deploy 는 어디에 보여줄까")],
      [78, answer("#617 compares two places and asks you to pick.")],
      [60, state(617, "waiting"), gone],
    ],
    tasks: [task(617, "waiting", 60, waiting("pick where the running deploy shows: A, the Overview and a landed task, or B, also under the chat's top bar"))],
    mine: [ask("pick where the running deploy shows", 617, "Your turn", "Show a running deploy per project", "1h", "plan")],
    asks: {}, thread: 617,
  },
  // Landed work has To check items.
  check: {
    chat: "wsx", read: 213, left: 240,
    log: [
      [215, owner("#610 은 라이브야?")],
      [212, answer("Yes, #610 is live. Two things to check on your phone first.")],
      [200, state(610, "landed"), gone],
      [190, event("deploy of 5f2a9c1d0b3e succeeded after 210 s: #610 live"), gone],
    ],
    tasks: [task(610, "landed", 190, {}, [], "A skill reads as /vet in the chat and the message line")],
    checks: items(610, "the skill name reads well on your phone", "the message line suggests /vet"),
    mine: [ask("check 2 things", 610, "Your turn", "Skill names without the owner prefix", "3h")],
    asks: {},
  },
  // You answered a thread; the count and the list.
  answered: {
    chat: "wsx", read: 0, left: null,
    log: [
      [30, owner("Keep the TUI header on one line at 80 columns?")],
      [29, answer("Does the stopped note also show when you press Stop yourself?", { asks: true })],
      [10, owner("> Does the stopped note also show when you press Stop yourself?\n\nNo.", { quote: 0, thread: "reply-0" })],
    ],
    tasks: [
      task(617, "waiting", 60, waiting("pick where the running deploy shows")),
      task(618, "ready", 45, { paths_total: 2, hold: "try it on your phone first" }, [], "A long item folds to three lines"),
      task(619, "failed", 70),
      task(620, "working", 27),
      task(616, "ready", 55, { paths_total: 2, after: { task: 620, because: "files", text: "after #620" } }, [], "A reply and a thread say the same words"),
    ],
    mine: [
      ask("it failed", 619, "Stopped", TITLES[619], "1h", "build"),
      ask("open, try it, then Land", 618, "Your turn", TITLES[618], "45m"),
      ask("pick where the running deploy shows", 617, "Your turn", TITLES[617], "1h", "plan"),
    ],
    rest: [ask("A chat's timeline reads like a chat", 620, "In progress", "", "27m", "build"), ask("Reply and thread read the same", 616, "In progress", "", "55m", "landing"), ask("Keep the TUI header on one line at 80 columns?", null, "Done", "", "now")],
    asks: {}, list: true,
  },
  // Just talking with the lead, wsx's own lines in between.
  talk: {
    chat: "wsx", read: 0, left: null,
    log: [
      [200, owner("이 부분을 어떻게 해야 좋은 ux가 될까")],
      [196, answer("Most of those lines are wsx's own upkeep. I'm having #620 draw the chat without them.")],
      [150, event("Approved land #611", { task: 611 }), gone],
      [140, event("deploy of 8c31aa90e2f4 failed (exit 1)"), gone],
      [138, answer("The deploy failed on a locked file; I removed it and ran it again.", { quiet: true }), gone],
      [120, event("check-in: wsx #612: the review should be done. Read ~/ws/wsx-t612/report.md and tell the owner."), gone],
      [100, { kind: "rotated", tokens: 190000, reason: "the chat's instructions changed" }, gone],
      [90, { kind: "sent", to: "kaos", text: "Rowan here: the owner finds the timeline noisy. Which lines do you read?" }],
      [30, owner("최대한 채팅처럼 보이게 해줘봐")],
      [28, answer("On it: #620 draws mockups first, then builds what you agree to.")],
    ],
    tasks: [], mine: [], asks: {},
  },
  // A task finishes and goes live.
  live: {
    chat: "wsx", read: 0, left: null,
    log: [
      [60, owner("#616 끝나면 알려줘")],
      [58, answer("Yes, I'll tell you when #616 is live.")],
      [30, state(616, "ready"), gone],
      [25, event("Approved land #616", { task: 616 }), gone],
      [24, state(616, "landed"), gone],
      [20, event("deploy of 9b44e7a1c2d8 succeeded after 179 s: #616 live"), gone],
      [18, lead("#616 is live.")],
      [15, event("pruned: removed ~/ws/wsx-t604"), gone],
    ],
    tasks: [task(616, "landed", 24, {}, [], "A reply and a thread say the same words")],
    mine: [], asks: {},
  },
  // A deploy runs: after, the chat's second header line says so.
  deploying: {
    chat: "wsx", read: 0, left: null, header: "deploying · tests",
    log: [
      [45, owner("#616 랜딩해줘")],
      [43, answer("Landing #616 now; the deploy runs after it.")],
      [36, state(616, "landed"), gone],
    ],
    tasks: [task(616, "landed", 36, {}, [], "A reply and a thread say the same words")],
    mine: [], asks: {},
  },
  // Nothing needs the owner.
  quiet: {
    chat: "wsx", read: 0, left: null,
    log: [
      [45, owner("고마워")],
      [43, answer("You're welcome. Nothing needs you now: #620 and #621 are still running.")],
      [27, state(620, "working"), gone],
    ],
    tasks: [task(620, "working", 27), task(621, "checking", 6), task(616, "ready", 55, { paths_total: 2, after: { task: 620, because: "files", text: "after #620" } }, [], "A reply and a thread say the same words")],
    mine: [], asks: {},
  },
  // The lead of kaos hit a usage limit.
  paused: {
    chat: "kaos", read: 0, left: null, header: "paused until 13:30",
    log: [
      [190, owner("Part 1 체인 지금 어디까지야?")],
      [188, answer("#9 is building the Part 1 chain. It asked about the seed data; I'm answering it now.")],
      [180, state(9, "waiting"), gone],
      [168, event("#9 stalled: no progress for 20 min", { task: 9 }), gone],
      [150, state(9, "working"), gone],
      [120, event("check-in: kaos #9: Part 1 chain should be done. Read ~/ws/kaos-t9/report.md and tell the owner."), gone],
      [96, { kind: "rotated", tokens: 223000, reason: "idle over 60 min with 223k context" }, gone],
      [70, { kind: "limit", until: "11:00" }, gone],
      [50, { kind: "limit" }, gone],
      [40, lead("Part 1 chain is done: all 12 steps pass on the small seed set. Part 2 starts when you say so.")],
      [8, { kind: "limit", until: "13:30" }, gone],
    ],
    tasks: [task(9, "working", 110, {}, [...blocked(176), ...blocked(164), ...blocked(158)].map(([minutes, entry]) => [minutes, entry, gone]))],
    mine: [], asks: {},
  },
};
// ^ The project's workflow steps, and the one each task is on: the chip's words.
const STEPS = ["plan", "build", "review"].map((name) => ({ name, prompt: name }));
const AT = { 616: 2, 617: 0, 618: 2, 621: 2 };

// The edits of a built page: the colours that go, the words that change and the new lists.
const WEB = `((scene, name) => {
  // ^ The page's security policy refuses a style element and a style attribute, not a built sheet.
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('.task-chip .mark, .bubble[data-level] .bubble-tag, .since { display: none !important; }'
    + '.bubble[data-asks] .bubble-box, .bubble[data-level] .bubble-box, .bubble[data-routine] .bubble-box { border-color: var(--color-hairline) !important; }'
    // ^ One grey: one size and colour, no box around a line, the role only in the header.
    + '.bubble-author[data-role]::after { content: none !important; }'
    + '.bubble-author, .mock-time { font-weight: normal !important; color: var(--color-muted) !important; }'
    + '.bubble[data-side="out"] .mock-line { align-self: flex-end; }'
    + '.bubble .thread-bar, .need-line + .thread-bar { border: 0 !important; padding-inline: 0 !important; font-weight: normal !important; }'
    + '.thread-count { color: var(--color-muted) !important; font-weight: normal !important; }'
    + '.thread-bar[data-state="your_turn"] .thread-count { color: var(--color-attention) !important; }'
    + '.thread-age, .thread-newest b, .need-check { display: none !important; }'
    // ^ The New line is grey too: colour marks the owner's turn only.
    + '.log-new { color: var(--color-muted) !important; font-weight: normal !important; }'
    + '.log-new::before, .log-new::after { border-top-color: var(--color-hairline) !important; }'
    // ^ The pills say their words, no icon, and For you is the Threads filter.
    + '.pill .icon, .pill[data-kind="you"] { display: none !important; }'
    + '.pill { flex-direction: row-reverse; }'
    + '.pill-label { display: inline !important; }'
    + '.pill[data-kind="threads"][data-mine] { color: var(--color-attention); }'
    + '.mock-chip { display: inline-block; margin-inline-start: var(--space-1); padding-inline: var(--space-1); border: var(--border-width) solid var(--color-hairline); border-radius: var(--radius-key); font-size: var(--font-size-sm); font-weight: normal; line-height: 1.3; color: var(--color-muted); }'
    + '.mock-filter { margin: var(--space-2) var(--space-2) 0; align-self: flex-start; flex: 0 0 auto; }');
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  const chip = (word) => word ? '<span class="mock-chip">' + word + '</span>' : '';
  const mine = scene.mine ?? [];
  // ^ A waiting task's card: what the task asks, then its word, title and step; its thread has no bar of its own.
  for (const line of document.querySelectorAll('.need-line')) {
    const what = line.querySelector('.need-what');
    const task = Number(/#(\\d+)/.exec(what.textContent)?.[1]);
    const row = mine.find((each) => each[1] === task);
    if (scene.asks?.[task]) what.textContent = '#' + task + ': ' + scene.asks[task];
    what.textContent = what.textContent.replace('stopped: it failed', 'it failed');
    line.querySelector('.need-sub').innerHTML = '<b>' + (row?.[2] ?? 'Your turn') + '</b> · ' + (row?.[3] ?? '') + chip(row?.[5]);
    const bar = line.nextElementSibling;
    if (bar?.classList.contains('thread-bar')) bar.hidden = true;
  }
  // ^ One line over a run: the name and the time; nothing under it.
  for (const bubble of document.querySelectorAll('.log > .bubble:not([data-mocked])')) {
    bubble.dataset.mocked = '';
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
  // ^ A thread's bar: its state and newest words.
  for (const bar of document.querySelectorAll('.thread-bar')) {
    const count = bar.querySelector('.thread-count');
    count.textContent = count.textContent.split(' · ')[0] + ' ·';
  }
  // ^ The pills: Threads is the owner's turns, none when none; Routines only when one needs a look.
  const threads = document.querySelector('.pill[data-kind="threads"]');
  if (threads) {
    const count = threads.querySelector('.pill-count');
    if (mine.length) { count.textContent = String(mine.length); threads.dataset.mine = ''; } else threads.hidden = true;
  }
  const routines = document.querySelector('.pill[data-kind="routines"]');
  if (routines) routines.hidden = true;
  // ^ The chat's second header line says what is up with the lead or the deploy, else who and what model.
  if (scene.header) {
    const title = document.querySelector('.bar-title');
    for (const node of title.querySelectorAll('.bar-model, .bar-state')) node.hidden = true;
    // ^ A phone cuts "Falcon (lead)" next to the state: the role is the header's, the name says it.
    const who = title.querySelector('.bar-projects');
    if (who) who.textContent = who.textContent.replace(' (lead)', '');
    const word = title.appendChild(document.createElement('span')); word.className = 'bar-model'; word.textContent = scene.header;
  }
  if (name === 'thread') {
    // ^ The task is in the header, not over the ask: the ask's line is its time alone.
    for (const author of document.querySelectorAll('.thread-page .bubble-author')) author.querySelector('.mock-time').firstChild.textContent = author.querySelector('.mock-time').textContent.replace(/^ · /, '');
    for (const author of document.querySelectorAll('.thread-page .bubble-author')) if (/^#\\d+/.test(author.firstChild.textContent)) author.firstChild.textContent = '';
    document.querySelector('.thread-page .bar-title')?.insertAdjacentHTML('beforeend', '<span class="bar-state">#' + scene.thread + chip('plan') + '</span>');
    return;
  }
  if (name !== 'threads') return;
  const state = (word) => ['Your turn', 'Stopped'].includes(word) ? '<span data-tone="attention">' + word + '</span>' : word;
  const row = ([words, task, word, title, age, stage]) => '<li class="need"><div class="row-link list-row"><button class="row-main row-open" type="button">'
    + '<span class="row-title"><span class="row-label">' + words + '</span>' + (task ? '<span class="task-number">#' + task + '</span>' : '') + '</span>'
    + '<span class="row-context">' + [state(word), title, age].filter(Boolean).join(' · ') + chip(stage) + '</span></button></div></li>';
  const list = document.querySelector('.reservoir-list');
  const drawn = list.cloneNode(false);
  list.hidden = true;
  list.after(drawn);
  drawn.innerHTML = [...mine, ...(scene.rest ?? [])].map(row).join('');
  const segment = (label, on) => '<button class="button button-quiet button-sm" type="button" aria-pressed="' + on + '">' + label + '</button>';
  drawn.closest('.reservoir-scroll').insertAdjacentHTML('afterbegin', '<div class="segmented mock-filter">' + segment('For you ' + mine.length, true) + segment('All ' + (mine.length + (scene.rest ?? []).length), false) + '</div>');
})`;
const edit = (page, scene, name = "") => page.evaluate(`${WEB}(${JSON.stringify(scene)}, ${JSON.stringify(name)})`);

const freePort = () => new Promise((resolve) => {
  const probe = net.createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); });
});

async function draw(variant, key) {
  const after = variant === "after";
  const scene = SCENES[key];
  const fixture = path.join(work, `${key}-${variant}`);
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
  const kept = (entries) => entries.filter((entry) => !after || !entry[2]);
  const stores = {};
  for (const [chat, name] of Object.entries(LEADS)) {
    const dir = path.join(wsxHome, "state/tasks/chats", chat);
    const meta = JSON.parse(fs.readFileSync(path.join(dir, "chat.json"), "utf8"));
    stores[chat] = meta.repos[0];
    fs.writeFileSync(path.join(dir, "chat.json"), JSON.stringify({ ...meta, lead: name }));
    // ^ A reply in a thread names the message it answers: the one written just before it.
    fs.writeFileSync(path.join(dir, "log.jsonl"), lines(chat === scene.chat ? kept(scene.log).map(([minutes, entry, was]) => [minutes, entry.quote === 0 ? { ...entry, quote: entry.id - 1, thread: `reply-${entry.id - 1}` } : entry, was]) : []));
  }
  const chatStore = stores[scene.chat];
  for (const { id: number, state: taskState, since, extra, log, changed } of scene.tasks) {
    const dir = path.join(wsxHome, "state/tasks", chatStore, String(number));
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    fs.writeFileSync(path.join(dir, "task.json"), JSON.stringify({
      id: number, project: scene.chat, project_id: chatStore, project_path: folders[scene.chat], default_branch: "main", base: "abc", branch: `wsx/t${number}`,
      working_copy: path.join(fixture, `t${number}`), pane_id: null, adapter: "claude", model: "opus", checks: [], agent_session: null, state: taskState,
      steps: STEPS, step: AT[number] ?? 1, revision: 1, title: TITLES[number] ?? "Part 1 chain", ...extra,
      ...(extra.after ? { after: { ...extra.after, since_unix_ms: now - since * 60_000 } } : {}),
      created_by: `chat:${scene.chat}`, created_unix_ms: now - 400 * 60_000, updated_unix_ms: now - since * 60_000, state_unix_ms: now - since * 60_000,
    }), { mode: 0o600 });
    fs.writeFileSync(path.join(dir, "log.jsonl"), lines(kept(log)), { mode: 0o600 });
    if (changed) fs.writeFileSync(path.join(dir, "result.json"), JSON.stringify({ result: { status: "done", summary: changed, changed: [changed] } }), { mode: 0o600 });
  }
  const jsonl = (rows) => rows.map((row) => `${JSON.stringify(row)}\n`).join("");
  const store = path.join(wsxHome, "state/tasks", chatStore);
  fs.writeFileSync(path.join(store, "checks.jsonl"), jsonl((scene.checks ?? []).map((item) => ({ ...item, unix_ms: now - 170 * 60_000, added_unix_ms: now - 170 * 60_000 }))), { mode: 0o600 });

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
  const picture = (name) => `${key}-${name}-${variant}`;
  try {
    for (let turn = 0; ; turn += 1) {
      if (await fetch(`${origin}/manifest.webmanifest`).then((answer) => answer.ok, () => false)) break;
      if (turn > 60) throw new Error("the web site did not start");
      await pause(250);
    }
    const page = await launch({ captures: here, prefix: "", timeoutSeconds: 500 });
    await page.viewport(390, 844, 2);
    await pair(page, `${origin}/`, cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1));
    // ^ Where this device read the chat to, and when it last left it: the New line and "since you left".
    const ids = await page.evaluate("import(document.querySelector('script[type=module]').src.replace('main.js', 'store.js')).then((store) => Object.fromEntries(store.state.projects.map((project) => [project.name, project.id])))");
    const visit = async (hash, ready, pill) => {
      await page.go("#/");
      await page.evaluate(`localStorage.setItem("wsx-read", JSON.stringify({ "project-${ids[scene.chat]}": { read: ${now - scene.read * 60_000} } }));
        localStorage.setItem("wsx-project-left", JSON.stringify(${scene.left ? `{ "${ids[scene.chat]}": ${now - scene.left * 60_000} }` : "{}"}))`);
      await page.send("Page.reload");
      await pause(800);
      await page.go(hash);
      await page.until(ready, `${hash} did not show`);
      await pause(800);
      if (pill) await page.evaluate(`document.querySelector('.pill[data-kind="${pill}"]').click()`);
      await animationsEnded(page.until);
      await pause(1500);
    };
    const log = "!!document.querySelector('.log .bubble')";
    for (const [size, width, height, scale] of SIZES) {
      await page.viewport(width, height, scale);
      if (!scene.list) {
        await visit(`#/c/${scene.chat}`, log);
        if (after) { await edit(page, scene); await pause(600); }
        await page.capture(picture(`chat-${size}`));
        console.log(`${picture(`chat-${size}`)}: ${JSON.stringify(await page.evaluate("[...document.querySelector('.log').children].map((node) => node.className.split(' ')[0] + ' ' + node.textContent.trim().slice(0, 40))"))}`);
      }
      if (scene.thread) {
        // ^ A task's thread opens from its card: over the chat on a phone, beside it on a wide screen.
        await page.evaluate(`[...document.querySelectorAll('.need-line')].find((line) => line.textContent.includes('#${scene.thread}')).click()`);
        await page.until("!!document.querySelector('.thread-page .bubble')", "the thread did not open");
        await animationsEnded(page.until);
        await pause(1000);
        if (after) { await edit(page, scene, "thread"); await pause(600); }
        await page.capture(picture(`thread-${size}`));
      }
      if (scene.list) {
        await visit(`#/c/${scene.chat}`, "!!document.querySelector('.pill[data-kind=\"threads\"]')", "threads");
        if (after) { await edit(page, scene, "threads"); await pause(600); }
        await page.capture(picture(`threads-${size}`));
        console.log(`${picture(`threads-${size}`)}: ${JSON.stringify(await page.evaluate("[...document.querySelectorAll('.reservoir-list:not([hidden]) > li')].map((node) => node.textContent.trim().slice(0, 70))"))}`);
      }
    }
    // ^ The terminal: the same chat, painted cells as a page, captured like the web.
    const shots = [];
    for (const cols of COLS) {
      const screens = scene.list ? ["threads"] : scene.thread ? ["chat", "thread"] : ["chat"];
      for (const screen of screens) {
        const file = path.join(fixture, `${screen}-${cols}.html`);
        execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, folders[scene.chat], `${LEADS[scene.chat]} (lead)`, String(cols), file, after ? scene.header ?? "" : "", screen, String(scene.thread ?? "")],
          { env: { ...env, ...(after ? { MOCK: JSON.stringify(scene) } : {}) }, stdio: "inherit" });
        shots.push({ name: picture(`${screen === "chat" ? "chat" : screen}-tui-${cols}`), file });
      }
    }
    await page.viewport(1500, 900, 2);
    for (const { name, file } of shots) {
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

for (const key of (process.env.SCENES ?? Object.keys(SCENES).join(",")).split(",")) {
  for (const variant of (process.env.VARIANTS ?? "today,after").split(",")) await draw(variant, key);
}
process.exit(0);
