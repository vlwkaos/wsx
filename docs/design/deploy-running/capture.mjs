// The browser half of capture.py: `<site-url> <pairing code> <out dir> <wsx fixture>` captures the open chat at 390 px
// before, during and after a deploy and asserts the header and the conversation keep their places;
// `--tui <cells dir> <out dir>` draws the TUI's screens (capture.py's cell files) as pictures.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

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
    await page.viewport(707, rows * 20 + 32, 1);
    await page.send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/${file}` });
    await page.until("document.readyState === 'complete' && !!document.querySelector('pre')", file);
    await shot(file.replace(/\.json$/, ""));
  }
  server.close();
} else {
  const [url, code] = args;
  const wsx = JSON.parse(args[3]);
  const boxes = () => page.evaluate(`(() => { const box = (selector) => document.querySelector(selector).getBoundingClientRect(); const state = document.querySelector('.bar-state'); return {
    bar: box('.page.manager > .bar').height, log: box('.page.manager .log').top, state: state?.textContent ?? "", cut: state ? state.scrollWidth - state.clientWidth : 0,
    right: state ? state.getBoundingClientRect().right : 0, tools: box('.bar-tools').left }; })()`);
  await page.viewport(390, 844, 2);
  await pair(page, url, code);
  await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  await page.go("#/c/lead");
  await page.until("!!document.querySelector('.log .bubble-box') && !!document.querySelector('.bar-projects')", "the chat did not open");
  await pause(900);
  const before = await boxes();
  await shot("chat-before-390");
  execFileSync("wsx", ["project", "deploy", "-p", "demo"], { cwd: wsx.cwd, env: wsx.env });
  await page.until("document.querySelector('.bar-state')?.textContent.startsWith('deploying ')", "the open chat says no deploy", 30);
  const record = JSON.parse(fs.readFileSync(wsx.record, "utf8"));
  fs.writeFileSync(wsx.record, JSON.stringify({ ...record, since_unix_ms: record.since_unix_ms - 7 * 60_000 }));
  await page.until("document.querySelector('.bar-state')?.textContent.endsWith('7m')", "no minutes", 60);
  const during = await boxes();
  await shot("chat-during-390");
  const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "deploy" });
  await lint.lint("chat-deploying");
  await lint.finish((message) => { throw new Error(message); });
  // ^ The most tools this header has: a project with a panel adds one more icon.
  const four = await page.evaluate(`(() => { const tools = document.querySelector('.bar-tools'); const extra = tools.querySelector('.icon-button').cloneNode(true); tools.prepend(extra);
    const out = { right: document.querySelector('.bar-state').getBoundingClientRect().right, tools: tools.getBoundingClientRect().left }; extra.remove(); return out; })()`);
  if (four.right > four.tools) throw new Error(`the state does not fit beside four tools: ${JSON.stringify(four)}`);
  console.log(JSON.stringify({ before, during }));
  fs.writeFileSync(wsx.go, "");
  await page.until("!document.querySelector('.bar-state')", "the state did not go", 30);
  const after = await boxes();
  for (const [name, box] of Object.entries({ during, after })) {
    if (box.bar !== before.bar || box.log !== before.log) throw new Error(`${name}: the header or the conversation moved: ${JSON.stringify({ before, box })}`);
  }
  if (during.cut > 0 || during.right > during.tools) throw new Error(`the state does not fit: ${JSON.stringify(during)}`);
  console.log(`web 390: header ${before.bar}px, conversation top ${before.log}px before, during ("${during.state}") and after`);
}
await page.cleanup();
process.exit(0);
