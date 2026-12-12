// Renders the pictures of README.md at 390 px (2x), dark, from the client's own app.css and components (mock.js),
// and lints each web one with scripts/design-lint.js. The TUI ones are drawn in tui.html.
//   node docs/design/home-hidden-chats/render.mjs
// Inside a task boundary Chrome needs --no-sandbox: CHROME_BIN=a script that adds it.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const web = path.join(root, "crates/wsx-web/web");
const work = path.join(root, ".work/home-hidden-chats");
fs.mkdirSync(work, { recursive: true });

const theme = fs.readFileSync(path.join(web, "themes/default/theme.toml"), "utf8");
const tokens = (table) => (theme.split(`\n[${table}]\n`)[1] ?? "").split("\n[")[0].split("\n")
  .map((line) => /^([a-z0-9-]+) = "(.*)"$/.exec(line)).filter(Boolean).map(([, key, value]) => `--${key}:${value};`).join("");
const css = `:root{color-scheme:dark;${tokens("tokens")}}:root{color-scheme:dark;${tokens("tokens_dark")}}`;

const TYPES = { ".js": "text/javascript", ".css": "text/css", ".html": "text/html", ".png": "image/png", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const server = http.createServer((request, response) => {
  const url = new URL(request.url, "http://mock");
  const send = (type, body) => { response.writeHead(200, { "content-type": type, "cache-control": "no-store" }); response.end(body); };
  if (url.pathname === "/theme.css") return send("text/css", css);
  let file = path.resolve(root, `.${decodeURIComponent(url.pathname)}`);
  if (!fs.existsSync(file) && path.dirname(file) === web) file = path.join(web, "vendor", path.basename(file));
  if (!file.startsWith(root + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) { response.writeHead(404); return response.end(); }
  return send(TYPES[path.extname(file)] ?? "application/octet-stream", fs.readFileSync(file));
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const base = `http://127.0.0.1:${server.address().port}`;

const lintSource = fs.readFileSync(path.join(root, "scripts/design-lint.js"), "utf8");
const keep = JSON.parse(fs.readFileSync(path.join(root, "scripts/design-lint-keep.json"), "utf8"));
const page = await launch({ captures: work, prefix: "", timeoutSeconds: 180 });
const open = async (url, ready) => {
  await page.send("Page.navigate", { url });
  await page.until(`location.href === ${JSON.stringify(url)} && document.readyState === 'complete' && (${ready})`, url);
};
const SHOTS = [["new", "a-new-chat"], ["sheet", "b-project-sheet"], ["home", "c-home-hidden-folded"], ["hidden", "d-home-hidden-open"], ["name", "e-name-hidden"], ["add", "f-add-project-today"], ["sheetkb", "b2-project-sheet-keyboard"]];
const lints = [];
let failed = false;
await page.viewport(390, 844, 2);
for (const [screen, name] of SHOTS) {
  await open(`${base}/docs/design/home-hidden-chats/mock.html?screen=${screen}`, "window.mockReady");
  await new Promise((resolve) => setTimeout(resolve, 700));
  await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: true, gutter: 16, keep })}`);
  const result = await page.evaluate(lintSource);
  const errors = result.findings.filter((finding) => finding.level === "error" && !finding.kept);
  lints.push({ name, counts: result.counts, findings: result.findings });
  console.log(`lint ${name}: ${errors.length} errors, ${result.counts.warn} warns`);
  for (const finding of result.findings.filter((each) => each.level !== "info")) console.log(`  ${JSON.stringify(finding)}`);
  // ^ The row heights the owner asked for: the one-line rows are 44 px at 390 px.
  if (screen === "sheet" || screen === "sheetkb" || screen === "add") console.log(screen, "rows (px):", JSON.stringify(await page.evaluate(`[...document.querySelectorAll('.slash-option')].map((row) => Math.round(row.getBoundingClientRect().height))`)));
  if (screen === "sheet" || screen === "sheetkb") console.log(screen, "sheet (px high):", await page.evaluate(`Math.round(document.querySelector('.pick-sheet').getBoundingClientRect().height)`));
  if (screen === "hidden") console.log("hidden buttons (px high):", JSON.stringify(await page.evaluate(`[...document.querySelectorAll('.hidden-row button')].map((b) => Math.round(b.getBoundingClientRect().height))`)));
  // ^ What the README says each picture shows, read from the page: the run fails when a picture does not read so.
  const read = (expression) => page.evaluate(expression);
  const facts = {
    sheet: [`[...document.querySelectorAll('.pick-sheet .label, .pick-sheet .slash-name')].map((node) => node.textContent.trim()).join('|') === 'Recent|dgv3|All|dgv-tools|Add project…' && [...document.querySelectorAll('.slash-option')].every((row) => Math.round(row.getBoundingClientRect().height) === 44) && Math.round(document.querySelector('.pick-sheet').getBoundingClientRect().bottom) === innerHeight`, "sheet: Recent, then the rest, Add project last; 44 px rows; on the bottom"],
    sheetkb: [`(() => { const box = document.querySelector('.pick-sheet').getBoundingClientRect(); return innerHeight === 844 && box.top >= 0 && Math.round(box.bottom) === 420 && !getComputedStyle(document.querySelector('.pick-sheet')).paddingBottom.startsWith('0'); })()`, "keyboard up (visible viewport 390x420 in a 390x844 layout): the whole sheet is above the keyboard's top edge, as main.js sets it"],
    hidden: [`[...document.querySelectorAll('.hidden-row')].length === 3 && [...document.querySelectorAll('.hidden-row')].every((row) => [...row.querySelectorAll('button')].map((b) => b.textContent.trim()).join() === 'Open,Close')`, "three hidden rows, each with Open and Close"],
    home: [`document.querySelector('.folder-name').textContent === 'Hidden (3)' && !document.querySelector('.hidden-row')`, "Hidden (3) folded: no hidden row shown"],
    name: [`document.querySelector('.field-note').textContent === 'Hidden chat' && document.querySelector('.button-primary').textContent === 'Bring back'`, "the note Hidden chat and Bring back"],
    add: [`[...document.querySelectorAll('.slash-option')].every((row) => row.classList.contains('list-row') && !row.hasAttribute('data-two') && Math.round(row.getBoundingClientRect().height) === 44)`, "Add project's list rows are one-line 44 px list rows"],
    new: [`document.querySelector('.field-pick').textContent.trim() === 'dgv3' && !document.querySelector('select[name=project]') && [...document.querySelectorAll('.sheet-actions .button')].every((b) => b.classList.contains('button-sm'))`, "the Project field is a button showing dgv3, no select; small Cancel and Create"],
  }[screen];
  if (facts && !(await read(facts[0]))) { console.log(`FAIL ${name}: ${facts[1]}`); failed = true; }
  // ^ With the keyboard up only the visible 420 px is the picture.
  fs.writeFileSync(path.join(here, `${name}-390.png`), await page.capture(name, screen === "sheetkb" ? { x: 0, y: 0, width: 390, height: 420, scale: 1 } : undefined));
}
fs.writeFileSync(path.join(work, "design-lint.json"), JSON.stringify(lints, null, 1));

await page.viewport(900, 2200, 2);
await open(`${base}/docs/design/home-hidden-chats/tui.html`, "document.getElementById('out').children.length > 0");
for (const [id, name] of [["home", "tui-home-folded"], ["home-open", "tui-home-open"], ["new", "tui-new-chat"], ["new-hidden", "tui-new-chat-hidden-name"]]) {
  const box = await page.evaluate(`(() => { const r = document.getElementById(${JSON.stringify(id)}).getBoundingClientRect(); return { x: 0, y: Math.floor(r.top + scrollY) - 8, width: Math.ceil(r.width) + 40, height: Math.ceil(r.height) + 24, scale: 1 }; })()`);
  fs.writeFileSync(path.join(here, `${name}.png`), await page.capture(name, box));
}
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
server.close();
process.exit(failed || lints.some((lint) => lint.findings.some((f) => f.level === "error" && !f.kept)) ? 1 : 0);
