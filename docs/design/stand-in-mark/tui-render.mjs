// Draws the TUI pictures from the cell dump `tui_dump.rs` writes (the real `ui::task_chat::render` on a TestBackend):
//   node docs/design/stand-in-mark/tui-render.mjs <dump.json>      (inside a task boundary CHROME_BIN = a script that adds --no-sandbox)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const built = path.join(here, "built");
const screens = JSON.parse(fs.readFileSync(process.argv[2], "utf8"));
const NAMED = { Black: "#000", Red: "#c33", Green: "#3a3", Yellow: "#cb3", Blue: "#36c", Magenta: "#a3a", Cyan: "#3aa", Gray: "#aaa", DarkGray: "#666", White: "#fff", LightRed: "#f66", LightGreen: "#6f6", LightYellow: "#ff6", LightBlue: "#69f", LightMagenta: "#f6f", LightCyan: "#6ff" };
const color = (text, fallback) => {
  const rgb = /^Rgb\((\d+), (\d+), (\d+)\)$/.exec(text);
  return rgb ? `rgb(${rgb[1]},${rgb[2]},${rgb[3]})` : NAMED[text] ?? fallback;
};
const esc = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const html = (screen) => {
  const rows = screen.rows.map((row) => `<div class="r">${row.map(([symbol, fg, bg, modifier]) => {
    const reversed = modifier.includes("REVERSED");
    let [front, back] = [color(fg, "#e0e5ed"), color(bg, "")];
    if (reversed) [front, back] = [back || "#0b0d10", front];
    const style = `${front ? `color:${front};` : ""}${back ? `background:${back};` : ""}${modifier.includes("BOLD") ? "font-weight:bold;" : ""}${modifier.includes("UNDERLINED") ? "text-decoration:underline;" : ""}${modifier.includes("DIM") ? "opacity:.6;" : ""}`;
    return `<span style="${style}">${esc(symbol)}</span>`;
  }).join("")}</div>`).join("");
  return `<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#0b0d10;padding:6px;width:max-content}
.r{font:14px/18px Menlo,"DejaVu Sans Mono",monospace;white-space:pre;height:18px;color:#e0e5ed}.r span{display:inline-block;width:1ch;overflow:visible}</style><div id="s">${rows}</div>`;
};
const page = await launch({ captures: built, prefix: "", timeoutSeconds: 120 });
await page.viewport(1000, 900, 2);
for (const screen of screens) {
  const file = path.join(process.env.WSX_TEST_WORK ?? "/tmp", "tui-screen.html");
  fs.writeFileSync(file, html(screen));
  await page.send("Page.navigate", { url: `file://${file}` });
  await page.until("document.readyState === 'complete'", screen.name);
  const box = await page.evaluate(`(() => { const r = document.getElementById('s').getBoundingClientRect(); return { x: 0, y: 0, width: Math.ceil(r.width) + 12, height: Math.ceil(r.height) + 12, scale: 2 }; })()`);
  await page.capture(`tui-${screen.name}`, box);
}
await page.cleanup();
