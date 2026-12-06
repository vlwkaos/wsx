// Renders the mockups of README.md: the real app.css and theme over the markup of settings.js's
// Notifications section plus the proposal, at 390 px (2x) and 1280 px, dark and light.
//   node docs/design/notify-settings/render.mjs
// Inside a task boundary Chrome cannot start its own sandbox: set CHROME_BIN to a script that
// adds --no-sandbox.
import { spawn, spawnSync } from "node:child_process";
import net from "node:net";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));

// One switch: its name, hint, whether it is on, and the sound choice when the device has one.
const row = (label, hint, on, sound) => `
  <div class="notify">
    <label class="option option-row">
      <span class="option-text">${label}<span class="option-hint">${hint}</span></span>
      <input type="checkbox" role="switch" ${on ? "checked" : ""} />
    </label>
    ${on && sound ? `<div class="sound"><span class="option-hint">Sound</span><span class="segmented segmented-fill">
      <button class="button button-quiet button-sm" ${sound === "sound" ? 'aria-pressed="true"' : ""}>With sound</button>
      <button class="button button-quiet button-sm" ${sound === "silent" ? 'aria-pressed="true"' : ""}>Silent</button></span></div>` : ""}
  </div>`;
const fact = (name, value) => `<div class="option option-row"><span class="option-text">${name}</span><span class="value">${value}</span></div>`;

const page_ = (device) => {
  const android = device === "android";
  return `
  <div class="page">
    <h1 class="title">Settings</h1>
    <nav class="subtabs segmented"><a class="button button-quiet button-sm" aria-current="page">General</a><a class="button button-quiet button-sm">UI</a><a class="button button-quiet button-sm">Usage</a></nav>
    <div class="scroll settings">
      <section aria-label="Notifications">
        <h2 class="label">Notifications</h2>
        <div class="options">
          ${row("A chat needs me", "Tasks, approvals, things to check", true, android && "sound")}
          ${row("An agent needs me", "Input needed or an error", true, android && "silent")}
          ${row("Reminders", "A wait on you, again and again", true, android && "silent")}
        </div>
        <p class="option-status muted">${android
          ? "Silent shows the notice with no sound and no vibration. A web page cannot vibrate without a sound."
          : "On iPhone the sound is set in iOS Settings &gt; Notifications &gt; wsx."}</p>
      </section>
      <section aria-label="Reminder timing">
        <h2 class="label">Reminder timing</h2>
        <div class="options">
          ${fact("Reminders", "On")}
          ${fact("First reminder after", "4 hours")}
          ${fact("Then every", "24 hours")}
        </div>
        <p class="option-status muted">The same for every device. A lead changes it: <code>tasks.ownerRemindFirstHours</code>, <code>tasks.ownerRemindEveryHours</code> (0 turns reminders off).</p>
      </section>
    </div>
  </div>`;
};
const extra = `
body { margin: 0; }
.page { max-width: 640px; margin: 0 auto; }
.notify + .notify { border-top: var(--border-width) solid var(--color-hairline); }
.sound { display: flex; align-items: center; justify-content: space-between; gap: var(--space-3); padding: 0 var(--space-4) var(--space-2); }
.sound .segmented { flex: 0 1 12rem; }
.value { color: var(--color-muted); }
.option-status { color: var(--color-muted); }`;

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "notify-mock-"));
// The real stylesheets come from a `wsx web serve` of its own: the theme's tokens are built by the
// server, so app.css alone has none.
const root = path.resolve(here, "../../..");
const wsx = path.join(root, "target/debug/wsx");
const port = await new Promise((resolve) => { const probe = net.createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => resolve(port)); }); });
const wsxHome = path.join(tmp, "w");
fs.mkdirSync(path.join(wsxHome, "config/web"), { recursive: true, mode: 0o700 });
fs.mkdirSync(path.join(wsxHome, "state"), { recursive: true, mode: 0o700 });
fs.writeFileSync(path.join(wsxHome, "config/web/mock.toml"), `id = "mock"\nname = "wsx"\nport = ${port}\npublic_origin = "http://127.0.0.1:${port}"\npanels = ["chat"]\ntheme = "default"\n\n[access]\nprojects = "all"\ncapabilities = ["task_view"]\n`, { mode: 0o600 });
const env = { HOME: tmp, WSX_HOME: wsxHome, WSX_SOCKET: path.join(wsxHome, "state/wsx.sock"), WSX_DAEMON_BIN: path.join(root, "target/debug/wsxd"), WSX_EXIT_WITH_PID: String(process.pid), PATH: "/usr/bin:/bin" };
const server = spawn(wsx, ["web", "serve", "mock"], { env, stdio: "ignore" });
const origin = `http://127.0.0.1:${port}`;
let index;
for (let turn = 0; !index; turn += 1) {
  index = await fetch(`${origin}/`).then((answer) => answer.text(), () => null);
  if (!index && turn > 60) throw new Error("the web site did not start");
  if (!index) await new Promise((resolve) => setTimeout(resolve, 250));
}
// ^ Inlined: the page Chrome opens is a file, and the server stops before it runs.
const hrefs = [...index.matchAll(/<link rel="stylesheet" href="([^"]+)"/g)].map((match) => match[1]);
const sheets = (await Promise.all(hrefs.map((href) => fetch(`${origin}/${href}`).then((answer) => answer.text())))).map((css) => `<style>${css}</style>`).join("");
const page = await launch({ captures: here, prefix: "", timeoutSeconds: 120 });
for (const device of ["android", "iphone"]) {
  for (const scheme of ["dark", "light"]) {
    const file = path.join(tmp, `${device}-${scheme}.html`);
    fs.writeFileSync(file, `<!doctype html><html lang="en" ${scheme === "light" ? 'data-scheme="light"' : ""}><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1"><meta name="color-scheme" content="dark light">${sheets}<style>${extra}</style></head>
<body data-theme="default"><div id="app"><main class="screen">${page_(device)}</main></div></body></html>`);
    for (const [size, width, height, scale] of [["390", 390, 780, 2], ["1280", 1280, 560, 1]]) {
      await page.viewport(width, height, scale);
      await page.send("Page.navigate", { url: `file://${file}` });
      await page.until("!!document.querySelector('.page')", "the page did not load");
      await page.capture(`${device}-${size}-${scheme}`, { x: 0, y: 0, width, height, scale: 1 });
    }
  }
}
await page.cleanup();
server.kill();
spawnSync(wsx, ["daemon", "stop"], { env, timeout: 20_000 });
fs.rmSync(tmp, { recursive: true, force: true });
