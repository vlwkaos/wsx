// Draws the screens capture-tui.py wrote (built/tui-<screen>-<columns>.txt) as pictures (built/tui-<screen>-<columns>.png),
// in the colors of the TUI's capture (render.mjs).   node docs/design/task-asks/capture-tui.mjs <dir>
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { launch } from "../../../scripts/web-cdp.mjs";

const dir = path.resolve(process.argv[2]);
const server = http.createServer((request, response) => {
  const name = decodeURIComponent(new URL(request.url, "http://x").pathname.slice(1));
  if (!name.endsWith(".txt")) { response.writeHead(404); return response.end(); }
  const text = fs.readFileSync(path.join(dir, name), "utf8").replace(/&/g, "&amp;").replace(/</g, "&lt;");
  response.writeHead(200, { "content-type": "text/html" });
  response.end(`<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#0f0f11;color:#d4d4d8;font:14px/20px Menlo,monospace}pre{margin:0;padding:16px;white-space:pre}</style><pre>${text}</pre>`);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const page = await launch({ captures: path.resolve(".work/tui-captures"), prefix: "", timeoutSeconds: 120 });
for (const file of fs.readdirSync(dir).filter((name) => /^tui-.*\.txt$/.test(name))) {
  const cols = Number(/-(\d+)\.txt$/.exec(file)[1]);
  const rows = fs.readFileSync(path.join(dir, file), "utf8").split("\n").length;
  await page.viewport(Math.ceil(cols * 8.43) + 32, rows * 20 + 32, 2);
  await page.send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/${file}` });
  await page.until("document.readyState === 'complete'", file);
  fs.writeFileSync(path.join(dir, file.replace(/\.txt$/, ".png")), await page.capture(file));
}
await page.cleanup();
server.close();
process.exit(0);
