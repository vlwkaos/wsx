// Renders the mockups of docs/design/reply-progress.md with headless Chrome: web.html at 390 px (2x), dark and light, four states side by side,
// and tui.html at 80 columns. Run from the repository root: node docs/design/reply-progress/render.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { execFileSync } from "node:child_process";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/reply-progress");
fs.mkdirSync(work, { recursive: true });
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
// ^ One headless Chrome per picture; --no-sandbox because a nested sandbox refuses its own.
const shot = (url, width, height, out) => execFileSync(CHROME, ["--headless=new", "--no-sandbox", "--disable-gpu", "--disable-crash-reporter", "--no-first-run",
  `--user-data-dir=${path.join(work, "profile")}`, "--force-device-scale-factor=2", "--hide-scrollbars", "--virtual-time-budget=2000", `--window-size=${width},${height}`, `--screenshot=${out}`, url], { stdio: "ignore" });
const STATES = [["before", "Before: reply starts with its progress line; the next turn repeats the label"], ["running", "After, turn running: the bubble shows the latest progress line"], ["done", "After, turn done: answer only; the owner wrote after it, so the name stays"], ["joined", "After, lead's bubble is the last row: the bubble joins it, no name"]];
const HEIGHT = 700;
for (const scheme of ["dark", "light"]) {
  for (const [state] of STATES) {
    shot(`${pathToFileURL(path.join(here, "web.html"))}?state=${state}${scheme === "light" ? "&light" : ""}`, 500, HEIGHT, path.join(work, `${state}-${scheme}.png`));
  }
  const bg = scheme === "light" ? "#d9dbdf" : "#3a3d42";
  const html = `<!doctype html><body style="margin:0;padding:12px;display:flex;gap:24px;background:${bg};font:600 13px system-ui;color:${scheme === "light" ? "#16181c" : "#fff"}">`
    + STATES.map(([state, label]) => `<figure style="margin:0"><figcaption style="margin-bottom:8px;width:390px">${label}</figcaption><div style="width:390px;height:${HEIGHT}px;overflow:hidden;border-radius:8px"><img src="${pathToFileURL(path.join(work, `${state}-${scheme}.png`))}" style="display:block;width:500px;height:${HEIGHT}px"></div></figure>`).join("") + "</body>";
  const file = path.join(work, `strip-${scheme}.html`);
  fs.writeFileSync(file, html);
  shot(pathToFileURL(file).href, 390 * STATES.length + 24 * (STATES.length - 1) + 24, HEIGHT + 12 + 36 + 12, path.join(here, `web-390-${scheme}.png`));
}
shot(pathToFileURL(path.join(here, "tui.html")).href, 720, 700, path.join(here, "tui-80.png"));
