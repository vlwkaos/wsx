// Renders the mockups at 390 px (2x), lints each with scripts/design-lint.js, and writes
// "before | after" pictures next to this file. Before: the real client's captures from the
// `web` scenario (.work/web-captures). Run: node docs/design/web-polish/render.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const before = (name) => path.join(root, ".work/web-captures", name);
const work = path.join(root, ".work/web-polish");
fs.mkdirSync(work, { recursive: true });
// name, page, height, scheme, the real client's capture of the same state
const SCREENS = [
  ["tray", "tray.html", 560, "dark", "tasks-390x560-reservoir-many-running-390x560.png"],
  ["attach", "attach.html", 844, "dark", "tasks-390x844-manager-attach.png"],
  ["typing", "typing.html", 844, "dark", "tasks-390x844-typing.png"],
  ["talk", "chat.html", 844, "dark", "tasks-390x844-chat-390-dark.png"],
  ["talk-light", "chat.html", 844, "light", "tasks-390x844-chat-390-light.png"],
];
const lintSource = fs.readFileSync(path.join(root, "scripts/design-lint.js"), "utf8");
const keep = JSON.parse(fs.readFileSync(path.join(root, "scripts/design-lint-keep.json"), "utf8"));

const page = await launch({ captures: work, prefix: "", timeoutSeconds: 120 });
const open = async (url) => {
  await page.send("Page.navigate", { url });
  await page.until("document.readyState === 'complete' && !document.querySelector('i[data-icon]')", url);
};
const lints = [];
for (const [name, file, height, scheme, real] of SCREENS) {
  await page.viewport(390, height, 2);
  await open(`${pathToFileURL(path.join(here, file))}${scheme === "light" ? "?light" : ""}`);
  await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: true, gutter: 16, keep })}`);
  const result = await page.evaluate(lintSource);
  const errors = result.findings.filter((finding) => finding.level === "error" && !finding.kept);
  lints.push({ name, counts: result.counts, findings: result.findings });
  console.log(`lint ${name}: ${result.counts.error} errors, ${result.counts.warn} warns`);
  for (const error of errors) console.log(`  ${error.rule} ${error.element} "${error.text}" ${JSON.stringify(error.rect)}`);
  await page.capture(`after-${name}`);
  // ^ Side by side, each at its CSS size, labelled.
  const pair = `<!doctype html><body style="margin:0;padding:12px;display:flex;gap:24px;background:#3a3d42;font:600 14px system-ui;color:#fff">`
    + [["Before", pathToFileURL(before(real))], ["After", pathToFileURL(path.join(work, `after-${name}.png`))]]
      .map(([label, src]) => `<figure style="margin:0"><figcaption style="margin-bottom:8px">${label}</figcaption><img src="${src}" style="display:block;width:390px;height:${height}px;object-fit:cover;object-position:top;border-radius:8px"></figure>`).join("")
    + "</body>";
  const pairFile = path.join(work, `pair-${name}.html`);
  fs.writeFileSync(pairFile, pair);
  await page.viewport(390 * 2 + 24 + 24, height + 12 + 30 + 12, 2);
  await open(pathToFileURL(pairFile).href);
  await page.until("[...document.images].every((image) => image.complete && image.naturalWidth)", "images");
  fs.writeFileSync(path.join(here, `${name}.png`), await page.capture(`pair-${name}`));
}
fs.writeFileSync(path.join(work, "design-lint.json"), JSON.stringify(lints, null, 1));
await page.cleanup();
