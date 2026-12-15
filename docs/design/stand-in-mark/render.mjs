// Draws the pictures of README.md: the web mock (mock.html) at 390 and 1280 px and the TUI mock (tui.html) at 120x40 and 60x30
// cells, 2x, dark, into built/. The web screens go through scripts/design-lint.js; a TUI row wider than its screen fails the run.
//   node docs/design/stand-in-mark/render.mjs      (inside a task boundary CHROME_BIN = a script that adds --no-sandbox)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const built = path.join(here, "built");
fs.mkdirSync(built, { recursive: true });
const lintSource = fs.readFileSync(path.join(root, "scripts/design-lint.js"), "utf8");
const keep = JSON.parse(fs.readFileSync(path.join(root, "scripts/design-lint-keep.json"), "utf8"));
const page = await launch({ captures: built, prefix: "", timeoutSeconds: 180 });
const open = async (file, query) => {
  const url = `${pathToFileURL(path.join(here, file))}?${query}`;
  await page.send("Page.navigate", { url });
  await page.until("document.readyState === 'complete' && document.body.innerText.length > 0", url);
};
let bad = 0;
const WEB = [[390, 844, ["limit", "thread", "back", "push"]], [1280, 800, ["limit", "back"]]];
for (const [width, height, states] of WEB) {
  for (const state of states) {
    await page.viewport(width, height, 2);
    await open("mock.html", `state=${state}`);
    await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: width < 600, gutter: 16, keep })}`);
    const result = await page.evaluate(lintSource);
    const errors = result.findings.filter((finding) => finding.level === "error" && !finding.kept);
    console.log(`lint web-${state}-${width}: ${errors.length} errors, ${result.counts.warn} warns`);
    for (const error of errors) { bad++; console.log(`  ${error.rule} ${error.element} "${error.text}"`); }
    await page.capture(`web-${state}-${width}`);
  }
}
await page.viewport(1200, 900, 2);
for (const screen of ["limit-main", "limit-thread", "back-main"]) {
  for (const [w, h] of [[120, 40], [60, 30]]) {
    await page.send("Page.navigate", { url: `${pathToFileURL(path.join(here, "tui.html")).href}?screen=${screen}&w=${w}&h=${h}` });
    await page.until("document.readyState === 'complete' && window.mockReady === true", screen);
    const problems = await page.evaluate("window.problems");
    if (problems.length) { console.log(problems.join("\n")); bad++; }
    const box = await page.evaluate(`(() => { const r = document.getElementById('screen').getBoundingClientRect(); return { x: Math.floor(r.left) - 6, y: Math.floor(r.top) - 6, width: Math.ceil(r.width) + 12, height: Math.ceil(r.height) + 12, scale: 2 }; })()`);
    await page.capture(`tui-${screen}-${w}x${h}`, box);
  }
}
await page.cleanup();
if (bad) { console.log(`${bad} problems`); process.exit(1); }
