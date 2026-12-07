// Draws the screens capture-tui.py wrote (built/tui-<screen>-<columns>.json) as pictures (built/tui-<screen>-<columns>.png),
// each cell with its own foreground, background and bold, as the TUI painted it.   node docs/design/task-asks/capture-tui.mjs <dir>
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { launch } from "../../../scripts/web-cdp.mjs";

const dir = path.resolve(process.argv[2]);
const server = http.createServer((request, response) => {
  const name = decodeURIComponent(new URL(request.url, "http://x").pathname.slice(1));
  if (!name.endsWith(".json")) { response.writeHead(404); return response.end(); }
  const rgb = (color, fallback) => (color ? `rgb(${color.join(",")})` : fallback);
  const escape = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const lines = JSON.parse(fs.readFileSync(path.join(dir, name), "utf8")).map((cells) => {
    const spans = [];
    for (const [char, fg, bg, bold] of cells) {
      const style = `color:${rgb(fg, "#e0e5ed")};background:${rgb(bg, "#08090b")}${bold ? ";font-weight:700" : ""}`;
      if (spans.length && spans[spans.length - 1][0] === style) spans[spans.length - 1][1] += char;
      else spans.push([style, char]);
    }
    return spans.map(([style, text]) => `<span style="${style}">${escape(text)}</span>`).join("");
  });
  response.writeHead(200, { "content-type": "text/html" });
  response.end(`<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#08090b;font:14px/20px Menlo,monospace}pre{margin:0;padding:16px;white-space:pre}</style><pre>${lines.join("\n")}</pre>`);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const page = await launch({ captures: path.resolve(".work/tui-captures"), prefix: "", timeoutSeconds: 120 });
for (const file of fs.readdirSync(dir).filter((name) => /^tui-.*\.json$/.test(name))) {
  const cols = Number(/-(\d+)\.json$/.exec(file)[1]);
  const rows = JSON.parse(fs.readFileSync(path.join(dir, file), "utf8")).length;
  await page.viewport(Math.ceil(cols * 8.43) + 32, rows * 20 + 32, 2);
  await page.send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/${file}` });
  await page.until("document.readyState === 'complete'", file);
  fs.writeFileSync(path.join(dir, file.replace(/\.json$/, ".png")), await page.capture(file));
}
await page.cleanup();
server.close();
process.exit(0);
