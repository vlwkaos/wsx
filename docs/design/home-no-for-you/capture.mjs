// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures Home at 390 px (dark), asserts that its list
// starts with the chats and runs the design lint; `--tui <cells dir> <out dir>` draws the TUI's screens (capture.py's cell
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
  await page.until("document.querySelectorAll('.home-rows > li').length >= 2", "Home lists no chats");
  await pause(900);
  const rows = JSON.parse(await page.evaluate(`JSON.stringify([...document.querySelectorAll('.home-rows > li')].map((row) => row.textContent))`));
  if (rows.some((text) => /for you/i.test(text))) throw new Error(`a For you row is left: ${JSON.stringify(rows)}`);
  await shot("home-390");
  const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "home" });
  await lint.lint("home");
  await lint.finish((message) => { throw new Error(message); });
  console.log(`web 390: Home starts with ${JSON.stringify(rows[0])}`);
}
await page.cleanup();
process.exit(0);
