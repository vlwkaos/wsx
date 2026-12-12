// Renders mock.html (web, 390 px dark, 2x) and tui.html (80 columns) into built/, and lints each web screen with
// scripts/design-lint.js. Run: node docs/design/deploy-indicator/render.mjs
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
const page = await launch({ captures: built, prefix: "", timeoutSeconds: 120 });
const open = async (file, query) => {
  const url = `${pathToFileURL(path.join(here, file))}?${query}`;
  await page.send("Page.navigate", { url });
  await page.until("document.readyState === 'complete' && document.body.innerText.length > 0", url);
};
let bad = 0;
const web = [["a", "deploying", ""], ["a", "deploying", "kb"], ["a", "live", ""], ["a", "failed", ""],
  ["b", "deploying", ""], ["b", "deploying", "kb"], ["b", "live", ""], ["b", "failed", ""], ["b", "scrolled", "kb"]];
for (const [opt, state, kb] of web) {
  await page.viewport(390, 844, 2);
  await open("mock.html", `opt=${opt}&state=${state}${kb ? "&kb" : ""}`);
  await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: true, gutter: 16, keep })}`);
  const result = await page.evaluate(lintSource);
  const errors = result.findings.filter((finding) => finding.level === "error" && !finding.kept);
  console.log(`lint web-${opt}-${state}${kb ? "-kb" : ""}: ${errors.length} errors, ${result.counts.warn} warns`);
  for (const error of errors) { bad++; console.log(`  ${error.rule} ${error.element} "${error.text}"`); }
  await page.capture(`web-${opt}-${state}${kb ? "-keyboard" : ""}-390`);
}
for (const opt of ["a", "b"]) for (const state of ["deploying", "live", "failed"]) {
  await page.viewport(707, 20 * 19 + 32, 1);
  await open("tui.html", `opt=${opt}&state=${state}`);
  await page.capture(`tui-${opt}-${state}-80`);
}
await page.cleanup();
process.exit(bad ? 1 : 0);
