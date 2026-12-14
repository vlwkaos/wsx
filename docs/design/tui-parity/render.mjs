// Draws the pictures of README.md from tui.html: each screen at 120x40 and at 60x30 cells, 2x, dark.
//   node docs/design/tui-parity/render.mjs
// Inside a task boundary Chrome needs --no-sandbox: CHROME_BIN=a script that adds it.
// The run fails when a row is wider than its screen.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/tui-parity");
fs.mkdirSync(work, { recursive: true });
const SCREENS = ["chat-working", "approval-before-main", "approval-after-main", "approval-before-thread", "approval-after-thread",
  "help", "deploy-sheet", "home", "new-chat", "threads", "input", "history", "chat-scrolled"];
const SIZES = [[120, 40], [60, 30]];
const page = await launch({ captures: work, prefix: "", timeoutSeconds: 180 });
let failed = false;
await page.viewport(1200, 900, 2);
for (const screen of SCREENS) {
  for (const [w, h] of SIZES) {
    const url = `${pathToFileURL(path.join(here, "tui.html")).href}?screen=${screen}&w=${w}&h=${h}`;
    await page.send("Page.navigate", { url });
    await page.until(`document.readyState === 'complete' && window.mockReady === true`, url);
    const problems = await page.evaluate("window.problems");
    if (problems.length) { console.log(problems.join("\n")); failed = true; }
    const box = await page.evaluate(`(() => { const r = document.getElementById('screen').getBoundingClientRect(); return { x: Math.floor(r.left) - 6, y: Math.floor(r.top) - 6, width: Math.ceil(r.width) + 12, height: Math.ceil(r.height) + 12, scale: 2 }; })()`);
    fs.writeFileSync(path.join(here, `${screen}-${w}x${h}.png`), await page.capture(screen, box));
  }
}
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
process.exit(failed ? 1 : 0);
