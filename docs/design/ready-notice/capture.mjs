// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures the web (390 px at 2x, 1280 px);
// `--tui <cells dir> <out dir>` draws the TUI's screens (capture.py's cell files) as pictures.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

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
    ["home", "#/", ".chat-row, li.row"],
    ["foryou", "#/for-you", ".foryou .list-row"],
    ["chat", "#/c/lead", ".need-line"],
    ["thread-1", "#/c/lead/thread/task-1", ".thread-page .ask-bubble"],
    ["thread-2", "#/c/lead/thread/task-2", ".thread-page .ask-bubble"],
    ["thread-3", "#/c/lead/thread/task-3", ".thread-page .ask-bubble"],
    ["task-1", "#/c/lead/task/1", ".task-page"],
  ];
  const words = {};
  for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
    await page.viewport(width, height, scale);
    for (const [name, hash, ready] of screens) {
      await page.go(hash);
      await page.until(`!!document.querySelector(${JSON.stringify(ready)})`, `${name}: no ${ready}`);
      await pause(900);
      await shot(`${name}-${width}`);
      // ^ A thread opens on its ask: the button is seen and can be pressed without a scroll.
      if (name.startsWith("thread-")) {
        const verb = name === "thread-3" ? "Close" : "Land";
        const seen = await page.evaluate(`(() => { const button = [...document.querySelectorAll('.thread-page .ask-bubble button')].find((node) => node.textContent === '${verb}'); const box = button.getBoundingClientRect(); return button.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2)); })()`);
        if (!seen) throw new Error(`${name} at ${width}: ${verb} is not on the screen`);
        console.log(`web ${name} at ${width}: ${verb} is on the screen unscrolled`);
      }
      if (name === "thread-1" && !(await page.evaluate("document.querySelector('.thread-page .ask-bubble').getBoundingClientRect().bottom <= [...document.querySelectorAll('.thread-page article')].find((node) => node.textContent.includes('To check')).getBoundingClientRect().top"))) throw new Error(`${name} at ${width}: the ask is not above the items`);
      words[name] = await page.evaluate(`({ home: [...document.querySelectorAll('li.row')].filter((row) => row.dataset.key !== 'for-you').map((row) => row.querySelector('.row-context')?.textContent), foryou: [...document.querySelectorAll('.foryou .need .row-label')].map((node) => node.textContent), chat: [...document.querySelectorAll('.need-line .need-what')].map((node) => node.textContent) })`);
    }
    // ^ One set of words: For you and Home say what the chat's rows say.
    const rows = words.chat.chat;
    const bare = rows.map((line) => line.replace(/^#\d+: /, ""));
    if (rows.length !== 3 || JSON.stringify(words.foryou.foryou) !== JSON.stringify(bare) || words.home.home[0] !== rows[0]) throw new Error(`at ${width} the words differ: ${JSON.stringify(words)}`);
    console.log(`web at ${width}: For you and Home say the chat rows' words: ${rows.join(" | ")}`);
  }
  // ^ The route closes no task with a change: #1 is refused.
  const refused = await page.evaluate(`fetch('api/tasks/for-you').then((r) => r.json()).then((all) => fetch('api/tasks/' + all[0].project + '/t/1/close', { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' })).then(async (r) => r.status + ' ' + await r.text())`);
  if (!refused.startsWith("409 ") || !refused.includes("changed nothing")) throw new Error(`a close of #1 answers ${refused}`);
  console.log(`web close of #1: ${refused}`);
  // ^ #3 changed nothing: the Close in its thread ends it.
  await page.viewport(390, 844, 2);
  await page.go("#/c/lead/thread/task-3");
  await page.until("!!document.querySelector('.thread-page .ask-bubble')", "#3 has no ask");
  await pause(600);
  await page.evaluate("[...document.querySelectorAll('.thread-page .ask-bubble button')].find((node) => node.textContent === 'Close').click()");
  await page.until("fetch('api/tasks/for-you').then((r) => r.text()).then((body) => !body.includes('it changed nothing'))", "Close did not end #3", 60);
}
await page.cleanup();
process.exit(0);
