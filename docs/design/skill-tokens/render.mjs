// Renders the pictures of README.md: the real web client and `wsx chat` of target/debug/wsx on a
// fixture wsx of its own under .work/skill-mock. A proxy writes each option into the served web
// files in memory, and tui.py paints it over the captured cells; no product file changes.
//   cargo build -p wsx -p wsx-daemon && node docs/design/skill-tokens/render.mjs
// Inside a task boundary point CHROME_BIN at a script that adds --no-sandbox.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { animationsEnded, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/skill-mock");
const fixture = path.join(work, "f"), shots = path.join(work, "shots");
const wsx = path.join(root, "target/debug/wsx");

fs.rmSync(work, { recursive: true, force: true });
const home = path.join(fixture, "h"), wsxHome = path.join(fixture, "w"), bin = path.join(fixture, "bin"), folder = path.join(fixture, "wsx");
for (const made of [home, bin, folder, shots, path.join(wsxHome, "config/web"), path.join(wsxHome, "state")]) fs.mkdirSync(made, { recursive: true, mode: 0o700 });
const env = {
  HOME: home, WSX_HOME: wsxHome, WSX_SOCKET: path.join(wsxHome, "state/wsx.sock"), WSX_DAEMON_BIN: path.join(root, "target/debug/wsxd"),
  WSX_EXIT_WITH_PID: String(process.pid), PATH: `${bin}:/usr/bin:/bin:/usr/sbin:/sbin`, SHELL: "/bin/sh", TERM: "xterm-256color", LANG: "en_US.UTF-8",
  GIT_CEILING_DIRECTORIES: fixture,
};
// ^ No real agent may start from the fixture.
fs.writeFileSync(path.join(bin, "claude"), `#!/bin/sh\nexec python3 ${JSON.stringify(path.join(root, "scripts/fake-claude-stream.py"))} "$@"\n`, { mode: 0o755 });
for (const [name, description] of [["vet", "Review and simplify a change set"], ["develop", "The engineering loop for code work"], ["be-ambitious", "Take the larger version of the task"], ["commit", "Commit the work"]]) {
  fs.mkdirSync(path.join(home, ".claude/skills", name), { recursive: true });
  fs.writeFileSync(path.join(home, ".claude/skills", name, "SKILL.md"), `---\nname: ${name}\ndescription: ${description}\n---\n`);
}
const git = (...argv) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.invalid", ...argv], { cwd: folder, env });
git("init", "-q", "-b", "main");
fs.writeFileSync(path.join(folder, "wsx.config.yml"), "tasks: {}\n");
git("add", ".");
git("commit", "-q", "-m", "start");
fs.writeFileSync(path.join(wsxHome, "config/config-v2.toml"), `resume_agents_on_restore = false\n[[projects]]\nname = "wsx"\npath = ${JSON.stringify(folder)}\n`);
const cli = (...argv) => execFileSync(wsx, argv, { cwd: folder, env, encoding: "utf8" });
for (const chat of ["wsx-ui", "wsx"]) cli("chat", "new", chat, "-p", "wsx");
const now = Date.now();
fs.appendFileSync(path.join(wsxHome, "state/tasks/chats/wsx/log.jsonl"), [
  [6, { kind: "message", id: 1, from: "owner", text: "/vet #602 before it lands, then tell @wsx-ui." }],
  [6, { kind: "delivered", ids: [1] }],
  [4, { kind: "reply", id: 2, to: [1], quiet: false, text: "Running /owner:vet on #602, then /commit. Not skills: `/vet` in code, docs/vet/notes.md, /tmp." }],
].map(([minutes, entry]) => `${JSON.stringify({ ...entry, unix_ms: now - minutes * 60_000 })}\n`).join(""));

const freePort = () => new Promise((resolve) => {
  const probe = net.createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); });
});
const swap = (source, from, to) => {
  if (!source.includes(from)) throw new Error(`the mockup's anchor is gone: ${from}`);
  return source.replace(from, () => to);
};
// The proposal: a skill word in a message and in the lead's message line gets a class of its own.
const SKILL = String.raw`(?<!\S)\/(?:owner:)?(?:vet|develop|be-ambitious|commit)(?![\w:\/-]|\.\w)`;
const wordsScript = (source) => swap(swap(source,
  String.raw`\\bproject overview\\b` + "`", String.raw`\\bproject overview\\b|` + SKILL.replaceAll("\\", "\\\\") + "`"),
  "        } else {\n          nodes.push(html`<a class=\"page-link\"",
  "        } else if (word.startsWith(\"/\")) {\n          nodes.push(html`<span class=\"skill-word\">${word}</span>`);\n        } else {\n          nodes.push(html`<a class=\"page-link\"");
const composerScript = (source) => swap(source, "list=${listOpen && html`<${Suggestions}",
  `mirror=\${/${SKILL}/.test(text) && html\`<div class="composer-mirror" aria-hidden="true">\${text.split(/(${SKILL})/).map((part, index) => index % 2 ? html\`<span class="composer-token">\${part}</span>\` : part)}</div>\`}\n      list=\${listOpen && html\`<\${Suggestions}`);
const tint = "color-mix(in srgb, var(--color-accent) 16%, transparent)";
const STYLES = {
  a: ".skill-word { color: var(--color-accent); }",
  b: `.skill-word { color: var(--color-accent); font-weight: var(--font-weight-medium); padding: 0 var(--space-1); border-radius: var(--radius-key); background: var(--color-raised); }
.bubble[data-side="out"] .skill-word { background: var(--color-surface); }
.composer-token { border-radius: var(--radius-key); background: var(--color-raised); box-shadow: 0 0 0 calc(var(--border-width) * 2) var(--color-raised); }`,
  c: `.skill-word { color: var(--color-accent); border-radius: var(--radius-key); background: ${tint}; box-shadow: 0 0 0 calc(var(--border-width) * 2) ${tint}; }
.composer-token { border-radius: var(--radius-key); background: ${tint}; box-shadow: 0 0 0 calc(var(--border-width) * 2) ${tint}; }`,
};
let option = "a";
const rewrites = [[/\/task-words\.js$/, wordsScript], [/\/tasks\.js$/, composerScript], [/\/app\.css$/, (source) => `${source}\n${STYLES[option]}\n`]];

const front = await freePort(), back = await freePort();
const origin = `http://127.0.0.1:${front}`;
fs.writeFileSync(path.join(wsxHome, "config/web/mock.toml"), `id = "mock"
name = "wsx"
port = ${back}
public_origin = "${origin}"
panels = ["chat", "files", "terminal"]
theme = "default"

[access]
projects = "all"
capabilities = ["chat_send", "chat_answer", "task_view", "task_act"]
`, { mode: 0o600 });

const proxy = http.createServer((request, response) => {
  const headers = { ...request.headers };
  delete headers["accept-encoding"];
  delete headers["if-none-match"];
  const up = http.request({ host: "127.0.0.1", port: back, method: request.method, path: request.url, headers }, (answer) => {
    const rewrite = answer.statusCode === 200 && rewrites.find(([path]) => path.test(new URL(request.url, origin).pathname))?.[1];
    if (!rewrite) {
      response.writeHead(answer.statusCode, answer.headers);
      answer.pipe(response);
      return;
    }
    const chunks = [];
    answer.on("data", (chunk) => chunks.push(chunk));
    answer.on("end", () => {
      let body;
      try { body = rewrite(Buffer.concat(chunks).toString("utf8")); }
      catch (error) { console.error(error.message); process.exitCode = 1; body = ""; }
      const sent = { ...answer.headers, "cache-control": "no-store" };
      delete sent.etag;
      response.writeHead(200, { ...sent, "content-length": Buffer.byteLength(body) });
      response.end(body);
    });
  });
  up.on("error", () => response.destroy());
  request.pipe(up);
});

cli("daemon", "recover");
// ^ `status` brings the config's projects into the new wsxd, which the web lists.
cli("status", "--json");
let server;
process.on("exit", () => {
  server?.kill();
  proxy.closeAllConnections?.();
  proxy.close();
  spawnSync(wsx, ["daemon", "stop"], { env, timeout: 20_000 });
});
await new Promise((resolve) => proxy.listen(front, "127.0.0.1", resolve));
server = spawn(wsx, ["web", "serve", "mock"], { env, stdio: ["ignore", "ignore", "inherit"] });
for (let turn = 0; ; turn += 1) {
  if (await fetch(`${origin}/manifest.webmanifest`).then((answer) => answer.ok, () => false)) break;
  if (turn > 60) throw new Error("the web site did not start");
  await pause(250);
}

// The chat's messages, and the foot of the screen from the open list (or the message line) down.
const region = (selector) => `(() => { const boxes = [...document.querySelectorAll(${JSON.stringify(selector)})].map((node) => node.getBoundingClientRect());
  const top = Math.max(0, Math.min(...boxes.map((box) => box.top)) - 12), bottom = Math.min(innerHeight, Math.max(...boxes.map((box) => box.bottom)) + 12);
  const main = document.querySelector(".composer").closest(".page, .screen").getBoundingClientRect();
  return { x: main.left, y: top, width: main.width, height: bottom - top, scale: 1 }; })()`;
const SIZES = [["390", 390, 844, 2], ["1280", 1280, 800, 1]];
for (const wanted of ["a", "b", "c"]) {
  option = wanted;
  // ^ A browser of its own per option: no file or draft of another one stays.
  const page = await launch({ captures: shots, prefix: "", timeoutSeconds: 120 });
  await page.viewport(390, 844, 2);
  await pair(page, `${origin}/`, cli("web", "pair", "--site", "mock").split("\n")[0].split(" ").at(-1));
  for (const [size, width, height, scale] of SIZES) {
    await page.viewport(width, height, scale);
    await page.go("#/c/wsx");
    await page.until("document.querySelectorAll('.skill-word').length >= 3", "no skill word in the messages");
    await animationsEnded(page.until);
    await pause(600);
    await page.capture(`messages-${size}-${wanted}`, await page.evaluate(region(".bubble")));
    const type = async (text) => {
      await page.evaluate("(() => { const field = document.querySelector('.composer textarea'); field.focus(); field.select(); })()");
      await page.send("Input.insertText", { text });
    };
    await type("/ve");
    await page.until("document.querySelectorAll('.slash-option').length >= 2", "the / list did not show");
    await animationsEnded(page.until);
    await pause(400);
    await page.capture(`typing-${size}-${wanted}`, await page.evaluate(region(".slash, .composer")));
    await type("/vet #602 first ");
    await page.until("!!document.querySelector('.composer-token')", "the typed skill has no colour");
    await pause(400);
    await page.capture(`typed-${size}-${wanted}`, await page.evaluate(region(".composer")));
    await type(" ");
    await page.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
  }
  if (page.problems.length) console.log(page.problems.join("\n"));
  await page.cleanup();
}

execFileSync("python3", ["-B", path.join(here, "tui.py"), wsx, folder, shots], { env, stdio: "inherit" });

const NAMES = { a: "A · accent text (pick)", b: "B · chip, as #602", c: "C · accent text on a faint fill" };
const page = await launch({ captures: shots, prefix: "", timeoutSeconds: 120 });
const open = async (file) => {
  await page.send("Page.navigate", { url: `file://${file}` });
  await page.until("document.readyState === 'complete' && [...document.images].every((image) => image.complete)", "the page did not load");
};
await page.viewport(1200, 900, 2);
for (const state of ["typing", "typed"]) {
  for (const key of Object.keys(NAMES)) {
    await open(path.join(shots, `tui-${state}-${key}.html`));
    const box = await page.evaluate("(({ width, height }) => ({ width, height }))(document.querySelector('pre').getBoundingClientRect())");
    await page.capture(`tui-${state}-${key}`, { x: 0, y: 0, ...box, scale: 1 });
  }
}
// One labelled sheet per picture: the options beside each other (390) or under each other.
const sheet = async (name, columns, width, scale, keys, files) => {
  const cell = (key) => `<figure><figcaption>${keys.length > 1 ? NAMES[key] : "The same in every option: no colour until the word is a skill"}</figcaption>${files(key).map((file) => `<img src="${file}.png">`).join("")}</figure>`;
  const file = path.join(shots, `${name}.html`);
  fs.writeFileSync(file, `<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#3a3d44;color:#fff;font:15px/20px -apple-system,sans-serif}
main{display:inline-grid;grid-template-columns:repeat(${columns},${width}px);gap:16px;padding:16px;align-items:start}figure{margin:0}figcaption{padding:0 0 6px}img{display:block;width:100%;margin:0 0 4px}</style><main>${keys.map(cell).join("")}</main>`);
  await page.viewport(columns * (width + 16) + 16, 900, scale);
  await open(file);
  const box = await page.evaluate("(({ width, height }) => ({ width, height }))(document.querySelector('main').getBoundingClientRect())");
  // ^ A capture ends at the viewport: make it as tall as the sheet.
  await page.viewport(columns * (width + 16) + 16, Math.ceil(box.height), scale);
  await page.capture(name, { x: 0, y: 0, ...box, scale: 1 });
  fs.copyFileSync(path.join(shots, `${name}.png`), path.join(here, `${name}.png`));
};
const all = Object.keys(NAMES);
await sheet("web-390", 3, 390, 2, all, (key) => [`messages-390-${key}`, `typed-390-${key}`]);
await sheet("web-1280", 1, 900, 1, all, (key) => [`messages-1280-${key}`, `typed-1280-${key}`]);
await sheet("web-typing-390", 1, 390, 2, ["a"], (key) => [`typing-390-${key}`]);
await sheet("web-typing-1280", 1, 900, 1, ["a"], (key) => [`typing-1280-${key}`]);
await sheet("tui", 1, 764, 2, all, (key) => [`tui-typed-${key}`]);
await sheet("tui-typing", 1, 764, 2, ["a"], (key) => [`tui-typing-${key}`]);
await page.cleanup();
process.exit(process.exitCode ?? 0);
