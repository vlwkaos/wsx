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
  // ^ The header, and the deploy line over the composer, as the page draws them.
  const boxes = () => page.evaluate(`(() => { const box = (selector) => document.querySelector(selector)?.getBoundingClientRect();
    const line = document.querySelector('.deploy-line'); const composer = box('.composer');
    return { bar: box('.page.manager > .bar').height, state: document.querySelector('.bar-state')?.textContent ?? "",
      line: line?.textContent.trim() ?? "", lineBottom: line ? line.getBoundingClientRect().bottom : null, composerTop: composer?.top ?? null,
      notes: [...document.querySelectorAll('.log .note')].map((note) => note.textContent) }; })()`);
  await page.viewport(390, 844, 2);
  await pair(page, url, code);
  await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
  await page.go("#/c/lead");
  await page.until("!!document.querySelector('.log .bubble-box') && !!document.querySelector('.bar-projects')", "the chat did not open");
  await pause(900);
  const before = await boxes();
  await shot("chat-before-390");
  execFileSync("wsx", ["project", "deploy", "-p", "demo"], { cwd: wsx.cwd, env: wsx.env });
  await page.until("document.querySelector('.deploy-line')?.textContent.trim().startsWith('> deploying ')", "the open chat shows no deploy line", 30);
  const record = JSON.parse(fs.readFileSync(wsx.record, "utf8"));
  fs.writeFileSync(wsx.record, JSON.stringify({ ...record, since_unix_ms: record.since_unix_ms - 7 * 60_000 }));
  await page.until("document.querySelector('.deploy-line')?.textContent.trim().endsWith('7m')", "no minutes", 60);
  const during = await boxes();
  // ^ The top bar keeps no deploy word; the line stands over the composer, nothing between.
  if (/deploy/.test(during.state) || during.bar !== before.bar) throw new Error(`the top bar changed: ${JSON.stringify({ before, during })}`);
  if (!(during.lineBottom <= during.composerTop && during.composerTop - during.lineBottom < 16)) throw new Error(`the line is not over the composer: ${JSON.stringify(during)}`);
  // ^ The look as numbers: a hairline above and below, none at the sides, the prompt symbol first.
  const edges = await page.evaluate(`(() => { const line = document.querySelector('.deploy-line'); const style = getComputedStyle(line);
    return { top: style.borderTopWidth, bottom: style.borderBottomWidth, left: style.borderLeftWidth, right: style.borderRightWidth,
      first: line.textContent.trim()[0], lines: document.querySelectorAll('.deploy-line').length }; })()`);
  if (edges.top === "0px" || edges.bottom === "0px" || edges.left !== "0px" || edges.right !== "0px" || edges.first !== ">" || edges.lines !== 1) {
    throw new Error(`the line is not a prompt between two rules: ${JSON.stringify(edges)}`);
  }
  await shot("chat-during-390");
  const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "deploy" });
  await lint.lint("chat-deploying");
  // ^ The on-screen keyboard open: the line goes up with the composer.
  await page.evaluate("document.querySelector('.composer-field')?.focus()");
  await page.keyboard(500);
  await pause(400);
  const keyed = await boxes();
  if (!(keyed.line === during.line && keyed.lineBottom <= keyed.composerTop)) throw new Error(`the keyboard moved the line off the composer: ${JSON.stringify(keyed)}`);
  await shot("chat-during-keyboard-390");
  await lint.lint("chat-deploying-keyboard");
  await lint.finish((message) => { throw new Error(message); });
  await page.keyboard(null);
  fs.writeFileSync(wsx.go, "");
  await page.until(`!document.querySelector('.deploy-line') && document.querySelectorAll('.log .note').length > ${before.notes.length}`, "the line did not go, or the chat has no new end note", 30);
  const after = await boxes();
  await shot("chat-after-390");
  if (after.notes.length !== before.notes.length + 1) throw new Error(`the end is not one note: ${JSON.stringify({ before: before.notes, after: after.notes })}`);
  if (after.notes.at(-1) !== "deploy done") throw new Error(`the end is not the last note: ${JSON.stringify(after.notes)}`);
  if (after.bar !== before.bar || /deploy /.test(after.state)) throw new Error(`the top bar changed: ${JSON.stringify({ before, after })}`);
  console.log(`web 390: top bar "${before.state}" before, "${during.state}" during; line "${during.line}" borders ${JSON.stringify(edges)}; after: notes ${JSON.stringify(after.notes)}`);
}
await page.cleanup();
process.exit(0);
