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
  const sh = (program, argv) => execFileSync(program, argv, { cwd: wsx.cwd, env: wsx.env });
  const deploy = () => sh("wsx", ["project", "deploy", "-p", "demo"]);
  // ^ The device's scheme is its own choice (`wsx-scheme`, ui.js), read when the page loads: reload after it.
  const media = async (scheme, motion) => {
    await page.evaluate(`localStorage.setItem("wsx-scheme", ${JSON.stringify(scheme)})`);
    await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: motion }] });
  };
  const opened = "!!document.querySelector('.log .bubble-box') && !!document.querySelector('.bar-projects')";
  const reload = async () => { await page.send("Page.reload"); await page.until(opened, "the chat did not reopen"); await pause(900); };
  const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "deploy" });
  // ^ A picture and its design lint, both schemes drawn from the same state.
  const look = async (name) => { await shot(name); await lint.lint(name); };
  // ^ The header, the deploy line over the composer, and the notes, as the page draws them.
  const boxes = () => page.evaluate(`(() => { const box = (selector) => document.querySelector(selector)?.getBoundingClientRect();
    const line = document.querySelector('.deploy-line'); const composer = box('.composer'); const rect = line?.getBoundingClientRect();
    const [prompt, doing] = line ? line.children : [];
    return { bar: box('.page.manager > .bar').height, state: document.querySelector('.bar-state')?.textContent ?? "",
      line: line?.textContent.replace(/\\s+/g, " ").trim() ?? "", lineBottom: rect?.bottom ?? null, composerTop: composer?.top ?? null,
      sides: line ? [rect.left - composer.left, composer.right - rect.right] : null,
      colors: line ? [getComputedStyle(prompt).color, getComputedStyle(doing).color] : null, animation: prompt ? getComputedStyle(prompt).animationName : null,
      edges: line ? ["Top", "Bottom", "Left", "Right"].map((side) => getComputedStyle(line)["border" + side + "Width"]) : null,
      notes: [...document.querySelectorAll('.log .note')].map((note) => note.textContent),
      marks: [...document.querySelectorAll('.log .note > span')].map((mark) => [mark.textContent, getComputedStyle(mark).color]) }; })()`);
  const waitNotes = (count, text) => page.until(`!document.querySelector('.deploy-line') && document.querySelectorAll('.log .note').length >= ${count}
    && [...document.querySelectorAll('.log .note')].at(-1).textContent.includes(${JSON.stringify(text)})`, `no note with ${text}`, 30);
  const fail = (message, value) => { throw new Error(`${message}: ${JSON.stringify(value)}`); };
  await page.viewport(390, 844, 2);
  await pair(page, url, code);
  await media("dark", "reduce");
  await page.go("#/c/lead");
  await page.until(opened, "the chat did not open");
  await pause(900);
  const before = await boxes();
  deploy();
  await page.until("document.querySelector('.deploy-line')?.textContent.trim().startsWith('> deploying ')", "the open chat shows no deploy line", 30);
  const record = JSON.parse(fs.readFileSync(wsx.record, "utf8"));
  fs.writeFileSync(wsx.record, JSON.stringify({ ...record, since_unix_ms: record.since_unix_ms - 7 * 60_000 }));
  await page.until("document.querySelector('.deploy-line')?.textContent.trim().endsWith('7m')", "no minutes", 60);
  const during = await boxes();
  // ^ The top bar keeps no deploy word; the line stands over the composer, as wide as its card, one hairline above and below,
  // the prompt symbol alone in the accent, quiet words after it, and no motion under reduced motion.
  if (/deploy/.test(during.state) || during.bar !== before.bar) fail("the top bar changed", { before, during });
  if (!(during.lineBottom <= during.composerTop && during.composerTop - during.lineBottom < 16)) fail("the line is not over the composer", during);
  if (during.sides.some((side) => Math.abs(side) > 1)) fail("the line is not as wide as the composer card", during.sides);
  if (during.edges.join() !== "1px,1px,0px,0px" || !during.line.startsWith("> ")) fail("not a prompt between two rules", during);
  if (during.colors[0] === during.colors[1]) fail("the prompt is not set apart from the words", during.colors);
  if (during.animation !== "none") fail("motion under reduced motion", during.animation);
  await look("web-running-dark-390");
  // ^ The on-screen keyboard open: the line goes up with the composer.
  await page.evaluate("document.querySelector('.composer-field')?.focus()");
  await page.keyboard(500);
  await pause(400);
  const keyed = await boxes();
  if (!(keyed.line === during.line && keyed.lineBottom <= keyed.composerTop)) fail("the keyboard moved the line off the composer", keyed);
  await look("web-running-keyboard-390");
  await page.keyboard(null);
  // ^ Alive: the prompt symbol pulses, only where motion is welcome.
  await media("dark", "no-preference");
  await reload();
  await page.until("!!document.querySelector('.deploy-line')", "the line did not return", 30);
  const moving = await boxes();
  if (moving.animation !== "pulse") fail("the prompt does not pulse", moving.animation);
  await media("light", "reduce");
  await reload();
  await page.until("!!document.querySelector('.deploy-line')", "the line did not return", 30);
  await look("web-running-light-390");
  // ^ The end: the line goes and one note comes, its mark in the accent, words muted, then the time.
  const kept = fs.statSync(wsx.log).size;
  fs.writeFileSync(wsx.go, "");
  await waitNotes(before.notes.length + 1, "deployed");
  const ended = await boxes();
  if (ended.notes.length !== before.notes.length + 1 || !/^\u2713 deployed [0-9a-f]{8} \u00b7 \d/.test(ended.notes.at(-1))) fail("the end is not one note", ended.notes);
  if (ended.marks.at(-1)[0] !== "\u2713" || ended.marks.at(-1)[1] === during.colors[1]) fail("the mark has no color of its own", ended.marks);
  // ^ One deploy is one note: the real end gives way to the one entry each state below stages (a deploy that put task 640 live
  // and a failed one: no task lands in this fixture, and a real failure wakes a lead whose agent cannot start in a task's
  // boundary; the real failing run is tests/task_deploy_records.rs).
  const stage = async (entry, text) => {
    fs.truncateSync(wsx.log, kept);
    fs.appendFileSync(wsx.log, JSON.stringify({ unix_ms: Date.now(), kind: "deploy_ended", release: false, commit: "51b6aecd0000", ...entry }) + "\n");
    await reload();
    await waitNotes(before.notes.length + 1, text);
    const now = await boxes();
    if (now.notes.length !== before.notes.length + 1) fail("one deploy is not one note", now.notes);
    return now;
  };
  await stage({ ok: true, live: [640] }, "#640 live");
  await look("web-live-light-390");
  await media("dark", "reduce");
  await reload();
  await look("web-live-dark-390");
  // ^ A failed deploy: the cross in the danger color.
  const failed = await stage({ ok: false }, "deploy failed");
  if (!failed.notes.at(-1).startsWith("\u2717 deploy failed \u00b7 ") || failed.marks.at(-1)[1] === ended.marks.at(-1)[1]) fail("the failure is not a cross in its own color", failed);
  await look("web-failed-dark-390");
  await media("light", "reduce");
  await reload();
  await look("web-failed-light-390");
  await lint.finish((message) => { throw new Error(message); });
  console.log(`web 390: top bar "${before.state}" before, "${during.state}" during; line "${during.line}", rules ${during.edges}, sides ${during.sides}, prompt/words ${during.colors}; notes ${JSON.stringify(failed.notes)}`);
}
await page.cleanup();
process.exit(0);
