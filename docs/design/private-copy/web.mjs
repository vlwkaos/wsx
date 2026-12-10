// The web pictures of README.md, run by capture.py: node web.mjs <site url> <pairing code> <a file of the
// project that the copy changed>. Each is linted with scripts/design-lint.js.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch, pair } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const [site, code, changed] = process.argv.slice(2);
const lintSource = fs.readFileSync(path.join(root, "scripts/design-lint.js"), "utf8");
const keep = JSON.parse(fs.readFileSync(path.join(root, "scripts/design-lint-keep.json"), "utf8"));
const page = await launch({ captures: path.join(root, ".work/private-copy"), prefix: "", timeoutSeconds: 120 });
let errors = 0;
const rest = () => new Promise((resolve) => setTimeout(resolve, 900));
const shot = async (name, width) => {
  await rest();
  await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: width < 900, gutter: 16, keep })}`);
  const found = (await page.evaluate(lintSource)).findings.filter((finding) => finding.level === "error" && !finding.kept);
  errors += found.length;
  console.log(`lint ${name}: ${found.length} errors`);
  for (const error of found) console.log(`  ${JSON.stringify(error)}`);
  fs.writeFileSync(path.join(here, `${name}.png`), await page.capture(name));
};
const go = async (hash, ready) => {
  await page.evaluate(`location.hash = ${JSON.stringify(hash)}`);
  await page.until(ready, `${hash} did not show`);
};
const press = (words) => page.evaluate(`[...document.querySelectorAll("button")].find((button) => button.textContent.trim() === ${JSON.stringify(words)}).click()`);
const card = "!!document.querySelector('.copy-files li')";

await page.viewport(390, 844, 2);
await pair(page, site, code);
for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
  await page.viewport(width, height, scale);
  await go("#/", "document.body.textContent.includes('not applied')");
  await shot(`home-${width}`, width);
  await go("#/c/diary", card);
  await shot(`chat-${width}`, width);
}
await page.viewport(390, 844, 2);
await rest();
await page.evaluate(`document.querySelectorAll(".copy-files details")[1].open = true`);
await shot("diff-390", 390);
await page.evaluate(`document.querySelectorAll(".copy-files details")[1].open = false`);
await page.evaluate(`document.querySelector(".bar [aria-haspopup]").click()`);
await rest();
await press("Close chat");
await page.until("!!document.querySelector('dialog[open]')", "no close sheet");
await shot("close-390", 390);
await press("Cancel");
fs.writeFileSync(changed, "# Plan\n\n- Taxes in April\n- Dentist\n");
await press("Apply");
await page.until("!!document.querySelector('.check-item [role=alert]')", "Apply was not refused");
// ^ The refusal starts the chat's host, whose agent cannot start inside a task's sandbox: that row is not the product's.
await rest();
await page.evaluate(`[...document.querySelectorAll(".log > *")].filter((row) => row.textContent.includes("sandbox-exec")).forEach((row) => row.remove())`);
await shot("refused-390", 390);
fs.writeFileSync(changed, "# Plan\n\n- Taxes in March\n- Dentist\n");
await press("Apply");
await page.until("!document.querySelector('.copy-files') && document.body.textContent.includes('Applied 3 files')", "Apply did not finish");
await shot("applied-390", 390);
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
process.exit(errors ? 1 : 0);
