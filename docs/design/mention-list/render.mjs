// Captures mock.html, now and proposed, at 390 and 1280 px, dark and light, as one
// "Now | Proposed" picture each, and lints the proposal. Run: node docs/design/mention-list/render.mjs
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { animationsEnded, launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const work = path.join(root, ".work/mention-list");
fs.mkdirSync(work, { recursive: true });
const toml = fs.readFileSync(path.join(root, "crates/wsx-web/web/themes/default/theme.toml"), "utf8");
const tokens = (table) => [...toml.split(`\n[${table}]\n`)[1].split("\n[")[0].matchAll(/^([\w-]+) = "(.*)"$/gm)].map(([, name, value]) => `--${name}:${value};`).join("");
const theme = `:root{color-scheme:light;${tokens("tokens")}}:root:not([data-scheme="light"]){color-scheme:dark;${tokens("tokens_dark")}}`;
const lintSource = fs.readFileSync(path.join(root, "scripts/design-lint.js"), "utf8");
const keep = JSON.parse(fs.readFileSync(path.join(root, "scripts/design-lint-keep.json"), "utf8"));

const page = await launch({ captures: work, prefix: "", timeoutSeconds: 120 });
const open = async (url, ready) => {
  await page.send("Page.navigate", { url });
  await page.until(`location.href === ${JSON.stringify(url)} && document.readyState === 'complete' && ${ready}`, url);
};
const shot = async (name, query, width, height) => {
  await page.viewport(width, height, 2);
  await open(`${pathToFileURL(path.join(here, "mock.html"))}?${query}`, "!!document.querySelector('.composer')");
  await page.evaluate(`(() => { const sheet = new CSSStyleSheet(); sheet.replaceSync(${JSON.stringify(theme)}); document.adoptedStyleSheets = [sheet]; })()`);
  // ^ The theme arrives after the first paint: its colour transitions end before a lint or a capture.
  await page.evaluate("document.fonts.ready.then(() => true)");
  await animationsEnded(page.until);
  const sizes = await page.evaluate("({ rows: [...document.querySelectorAll('.slash-option')].map((row) => Math.round(row.getBoundingClientRect().height)), list: Math.round(document.querySelector('.slash').getBoundingClientRect().height) })");
  console.log(`${name}: rows ${sizes.rows.join(" ")} px, list ${sizes.list} px`);
  if (query.includes("new")) {
    await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: width < 600, gutter: 16, keep })}`);
    const result = await page.evaluate(lintSource);
    console.log(`  lint: ${result.counts.error} errors, ${result.counts.warn} warns`);
    for (const finding of result.findings.filter((finding) => !finding.kept)) console.log(`  ${finding.level} ${finding.rule} ${finding.element} "${finding.text}"`);
  }
  await page.capture(name);
  return pathToFileURL(path.join(work, `${name}.png`)).href;
};
// `crop`: the bottom part of each capture, where the composer is.
const pair = async (file, shots, { width, height, crop, stacked }) => {
  const html = `<!doctype html><body style="margin:0;padding:12px;display:flex;flex-direction:${stacked ? "column" : "row"};gap:16px;background:#7a7f87;font:600 14px system-ui;color:#fff">`
    + shots.map(([label, src]) => `<figure style="margin:0"><figcaption style="margin-bottom:6px">${label}</figcaption><div style="width:${width}px;height:${crop}px;overflow:hidden;border-radius:8px"><img src="${src}" style="display:block;width:${width}px;height:${height}px;margin-top:${crop - height}px"></div></figure>`).join("")
    + "</body>";
  const source = path.join(work, `${file}.html`);
  fs.writeFileSync(source, html);
  const count = shots.length;
  await page.viewport(stacked ? width + 24 : width * count + 16 * (count - 1) + 24, stacked ? (crop + 23) * count + 16 * (count - 1) + 24 : crop + 23 + 24, 2);
  await open(pathToFileURL(source).href, "[...document.images].every((image) => image.complete && image.naturalWidth)");
  await page.capture(file);
  fs.copyFileSync(path.join(work, `${file}.png`), path.join(here, `${file}.png`));
};
for (const scheme of ["dark", "light"]) {
  const light = scheme === "light" ? "&light" : "";
  for (const [width, height, crop, wide] of [[390, 844, 520, ""], [1280, 800, 380, "&wide"]]) {
    const now = await shot(`now-${width}-${scheme}`, `list=chats${wide}${light}`, width, height);
    const next = await shot(`new-${width}-${scheme}`, `list=chats&new${wide}${light}`, width, height);
    await pair(`at-${width}-${scheme}`, [["Now", now], ["Proposed", next]], { width, height, crop, stacked: width > 600 });
  }
}
const others = [];
for (const list of ["skills", "tasks"]) {
  for (const [label, query] of [["Now", ""], ["Proposed", "&new"]]) others.push([`${label} ${list === "skills" ? "/" : "#"}`, await shot(`${list}${query && "-new"}`, `list=${list}${query}`, 390, 844)]);
}
await pair("skills-tasks-390-dark", others, { width: 390, height: 844, crop: 300 });
await page.cleanup();
