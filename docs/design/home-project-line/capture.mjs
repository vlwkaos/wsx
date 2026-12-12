// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures Home at 390 px (dark, light), asserts that a
// chat row's project is on its first line and not its second and runs the design lint; `--tui <cells dir> <out dir>` draws the TUI's screens (capture.py's cell
// files) as pictures.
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
  await page.viewport(390, 844, 2);
  await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }, { name: "prefers-reduced-motion", value: "reduce" }] });
  await pair(page, url, code);
  await page.go("#/");
  await page.until("document.querySelectorAll('.home-rows > li').length >= 4", "Home lists no chats");
  await pause(900);
  // ^ A chat shows an unread message once this device has read it up to an earlier time (lib.js `unreadNews`).
  const keys = JSON.parse(await page.evaluate(`JSON.stringify([...document.querySelectorAll('.chat-row')].map((row) => row.closest('li').dataset.key))`));
  const read = Object.fromEntries(keys.map((key) => { const [project, chat] = key.split("/c/"); return [`project-${project}-c-${chat}`, { read: 1 }]; }));
  const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "home" });
  for (const scheme of ["dark", "light"]) {
    await page.evaluate(`localStorage.setItem("wsx-read", ${JSON.stringify(JSON.stringify(read))}); localStorage.setItem("wsx-scheme", "${scheme}")`);
    await page.send("Page.reload", {});
    await page.until("document.querySelectorAll('.chat-row [data-news]').length >= 2", "Home shows no unread message");
    await pause(900);
    const lines = JSON.parse(await page.evaluate(`JSON.stringify([...document.querySelectorAll('.chat-row')].map((row) => [row.querySelector('.row-label').textContent, row.querySelector('.row-context').textContent]))`));
    const row = lines.find(([first]) => first.startsWith("web-income"));
    if (!row || row[0] !== "web-income · iam-studio" || row[1].includes("iam-studio")) throw new Error(`the project is not on line 1: ${JSON.stringify(lines)}`);
    const main = await page.evaluate(`document.querySelectorAll('.home-row .row-proj').length`);
    if (main !== 0) throw new Error(`a main chat row names a project: ${main}`);
    // ^ Line 2 of an unread chat is bold; the long project is cut (its line overflows) while the name and time are whole; the project is muted (not the name's colour).
    const look = JSON.parse(await page.evaluate(`JSON.stringify([...document.querySelectorAll('.chat-row')].map((row) => {
      const name = row.querySelector('.row-name'), box = name.getBoundingClientRect(), time = row.querySelector('.time').getBoundingClientRect();
      return { weight: Number(getComputedStyle(row.querySelector('.row-context')).fontWeight), cut: name.scrollWidth > name.clientWidth, noOverlap: box.right <= time.left,
        proj: getComputedStyle(row.querySelector('.row-proj')).color !== getComputedStyle(row.querySelector('.row-label')).color };
    }))`));
    if (!look.every((row) => row.weight >= 600 && row.noOverlap && row.proj) || look.map((row) => row.cut).join() !== "false,true") throw new Error(`row look: ${JSON.stringify(look)}`);
    await shot(`home-390-${scheme}`);
    await lint.lint(`home-${scheme}`);
    console.log(`web 390 ${scheme}: ${JSON.stringify(lines)}`);
  }
  await lint.finish((message) => { throw new Error(message); });
}
await page.cleanup();
process.exit(0);
