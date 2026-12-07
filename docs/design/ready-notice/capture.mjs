// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures the web (390 px at 2x, 1280 px);
// `--tui <cells dir> <out dir>` draws the TUI's screens (capture.py's cell files) as pictures.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

// The proposed words, drawn onto the real screens (README.md "Options"): `what` to do, what to `check`, what `lands`.
// `pick` is option A on every screen; `rows` are the chat rows of B and C.
const A = [
  { what: "open, check 2 things, then Land", check: "First: The title fits one line in a search row on a phone", lands: "2 commits, 3 files", title: "Search finds a chat by its title" },
  { what: "open and Land, nothing to check", check: "The checks passed", lands: "1 commit, 1 file", title: "A failed push is sent once more" },
];
const OPTIONS = {
  a: A.map((task, at) => [`#${at + 1}: ${task.what}`, task.check, `${task.lands} · ${task.title}`]),
  b: [
    ["#1 lands 3 files: check 2 things in its thread", "First: The title fits one line in a search row on a phone", "Search finds a chat by its title"],
    ["#2 lands 1 file: nothing to check", "The checks passed; Land in its thread", "A failed push is sent once more"],
  ],
  c: [
    ["#1 Search finds a chat by its title (2 commits, 3 files): check “The title fits one line in a search row on a phone” and 1 more, then Land in the thread", "", ""],
    ["#2 A failed push is sent once more (1 commit, 1 file): nothing to check, the checks passed. Land in the thread", "", ""],
  ],
};
// ^ Runs in the page.
const draw = {
  chat: (rows) => document.querySelectorAll(".need-line").forEach((row, at) => {
    const [what, check, lands] = rows[at];
    const sub = row.querySelector(".need-sub");
    const when = sub.textContent.split(" · ").pop();
    row.querySelector(".need-what").textContent = what;
    row.querySelectorAll(".mock").forEach((old) => old.remove());
    if (check) sub.insertAdjacentHTML("beforebegin", `<span class="need-sub mock">${check}</span>`);
    sub.innerHTML = `<b>Asks you</b>${lands ? ` · ${lands}` : ""} · ${when}`;
  }),
  foryou: (tasks) => document.querySelectorAll(".foryou .need").forEach((row, at) => {
    const task = tasks[at];
    const context = row.querySelector(".row-context");
    row.querySelector(".task-title, .row-title").firstChild.textContent = task.what;
    context.textContent = `${task.lands} · ${task.title}`;
    context.insertAdjacentHTML("afterend", `<span class="row-context">${task.check}</span>`);
  }),
  home: (tasks) => {
    for (const row of document.querySelectorAll("li.row")) {
      const line = row.querySelector(".row-context");
      if (!line) continue;
      if (row.dataset.key === "for-you") line.textContent = line.textContent.replace("2 approvals", "2 to land");
      else {
        line.textContent = `#1: ${tasks[0].what}`;
        line.dataset.tone = "accent";
        line.removeAttribute("data-news");
        row.removeAttribute("data-news");
        row.querySelector(".news-mark")?.remove();
      }
    }
  },
  // ^ The ask first, its pictures left to the To check items under it, its first line what lands.
  thread: (task) => {
    const ask = document.querySelector(".thread-page .ask-bubble");
    const items = document.querySelectorAll(".thread-page article").length > 1;
    if (items) ask.querySelectorAll("img").forEach((image) => (image.closest("p") ?? image).remove());
    ask.querySelector(".bubble-tag").textContent = "Asks you";
    ask.querySelector(".bubble-body").insertAdjacentHTML("afterbegin",
      `<p><strong>${items ? "Check the 2 things below, then Land." : "Land it: nothing to check, the checks passed."}</strong><br>Lands ${task.lands} on main.</p>`);
    const first = document.querySelector(".thread-page article");
    first.before(ask);
    ask.scrollIntoView({ block: "start" });
  },
  task: (task) => {
    for (const node of document.querySelectorAll(".task-page *, .sheet *, header *")) {
      if (!node.children.length && node.textContent === "Ready, waiting for you to land it") node.textContent = "Ready: check 2 things, then Land";
    }
  },
};
const args = process.argv.slice(2);
const out = path.resolve(args[2]);
const page = await launch({ captures: out, prefix: "", timeoutSeconds: 240 });
const shot = (name) => page.capture(name); // writes <name>.png into `out`

if (args[0] === "--tui") {
  const dir = path.resolve(args[1]);
  const rgb = (color, fallback) => (color ? `rgb(${color.join(",")})` : fallback);
  const escape = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const server = http.createServer((request, response) => {
    if (!request.url.endsWith(".json")) return response.writeHead(404).end();
    const rows = JSON.parse(fs.readFileSync(path.join(dir, path.basename(request.url)), "utf8"));
    const lines = rows.map((cells) => cells.map(([char, fg, bg, bold]) =>
      `<span style="color:${rgb(fg, "#e0e5ed")};background:${rgb(bg, "#08090b")}${bold ? ";font-weight:700" : ""}">${escape(char)}</span>`).join(""));
    response.writeHead(200, { "content-type": "text/html" });
    response.end(`<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#08090b;font:14px/20px Menlo,monospace}pre{margin:0;padding:16px}</style><pre>${lines.join("\n")}</pre>`);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  for (const file of fs.readdirSync(dir).filter((name) => name.endsWith(".json"))) {
    const rows = JSON.parse(fs.readFileSync(path.join(dir, file), "utf8")).length;
    await page.viewport(875, rows * 20 + 32, 1);
    await page.send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/${file}` });
    await page.until("document.readyState === 'complete' && !!document.querySelector('pre')", file);
    await shot(file.replace(/\.json$/, ""));
  }
  server.close();
} else {
  const [url, code] = args;
  await page.viewport(390, 844, 2);
  await pair(page, url, code);
  await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  const screens = [
    ["home", "#/", ".chat-row"],
    ["foryou", "#/for-you", ".foryou .list-row"],
    ["chat", "#/c/lead", ".need-line"],
    ["thread-1", "#/c/lead/thread/task-1", ".thread-page .ask-bubble"],
    ["thread-2", "#/c/lead/thread/task-2", ".thread-page .ask-bubble"],
    ["task-1", "#/c/lead/task/1", ".task-page"],
  ];
  for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
    await page.viewport(width, height, scale);
    for (const [name, hash, ready] of screens) {
      await page.go(hash);
      await page.until(`!!document.querySelector(${JSON.stringify(ready)})`, `${name}: no ${ready}`);
      await pause(900);
      await shot(`${name}-${width}`);
      // ^ #1's ask and its Land are under the To check items: a second picture at the thread's end.
      if (name === "thread-1") {
        await page.evaluate("document.querySelector('.thread-page .ask-bubble').scrollIntoView({ block: 'end' })");
        await pause(900);
        await shot(`${name}-end-${width}`);
      }
    }
  }
  // ^ A later load: Home's unread line is the last To check item (tasks.rs `news`), over the Ready words.
  for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
    await page.viewport(width, height, scale);
    await page.go("#/settings");
    await page.send("Page.reload");
    await pause(600);
    await page.go("#/");
    await page.until("document.body.textContent.includes('To check: ')", "home shows no To check line");
    await pause(900);
    await shot(`home-later-${width}`);
  }
  const shots = [
    ...["a", "b", "c"].map((key) => [`chat-${key}`, "chat", OPTIONS[key]]),
    ["foryou-a", "foryou", A], ["home-a", "home", A], ["thread-1-a", "thread-1", A[0]], ["thread-2-a", "thread-2", A[1]], ["task-1-a", "task-1", A[0]],
  ];
  for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
    await page.viewport(width, height, scale);
    for (const [name, screen, words] of shots) {
      const [, hash, ready] = screens.find(([each]) => each === screen);
      // ^ A fresh load each time: the last drawing must not stay on the page.
      await page.go("#/settings");
      await page.send("Page.reload");
      await pause(600);
      await page.go(hash);
      await page.until(`!!document.querySelector(${JSON.stringify(ready)})`, `${name}: no ${ready}`);
      await pause(900);
      // ^ The chat row behind an open thread or task page gets the same words.
      if (screen.includes("-")) await page.evaluate(`(${draw.chat})(${JSON.stringify(OPTIONS.a)})`);
      await page.evaluate(`(${draw[screen.replace(/-\d$/, "")]})(${JSON.stringify(words)})`);
      // ^ At 1280 px Home's rail stands beside the chat, the thread and the task page.
      if (name === "chat-a" || screen.includes("-")) await page.evaluate(`(${draw.home})(${JSON.stringify(A)})`);
      await pause(300);
      await shot(`../mock/${name}-${width}`);
    }
  }
}
await page.cleanup();
process.exit(0);
