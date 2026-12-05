// Captures mock.html, today's list and the variants A, B, C at 390 px, dark and light, as one
// picture per list (at.png, tasks.png), measures the rows and lints each variant.
// Run: node docs/design/mention-list/render.mjs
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
const [WIDTH, HEIGHT, CROP] = [390, 844, 360];
const shot = async (list, variant, scheme) => {
  const name = `${list}-${variant}-${scheme}`;
  await page.viewport(WIDTH, HEIGHT, 2);
  await open(`${pathToFileURL(path.join(here, "mock.html"))}?list=${list}&v=${variant}${scheme === "light" ? "&light" : ""}`, "!!document.querySelector('.composer')");
  await page.evaluate(`(() => { const sheet = new CSSStyleSheet(); sheet.replaceSync(${JSON.stringify(theme)}); document.adoptedStyleSheets = [sheet]; })()`);
  // ^ The theme arrives after the first paint: its colour transitions end before a lint or a capture.
  await page.evaluate("document.fonts.ready.then(() => true)");
  await animationsEnded(page.until);
  const sizes = await page.evaluate(`(() => {
    const rows = [...document.querySelectorAll('.slash-option')];
    const box = document.querySelector('.slash').getBoundingClientRect();
    const cut = rows.flatMap((row) => [...row.querySelectorAll('.m-handle, .m-key, .m-state, .m-chip')]).filter((node) => node.scrollWidth > node.clientWidth + 1 || node.getClientRects().length > 1);
    return { rows: rows.map((row) => Math.round(row.getBoundingClientRect().height)), list: Math.round(box.height),
      whole: rows.filter((row) => row.getBoundingClientRect().bottom <= box.bottom + 0.5).length, cut: cut.length,
      long: rows.map((row) => row.querySelector('.m-name, .slash-name')).filter((node) => node.textContent.startsWith('Release notes')).map((node) => node.clientWidth + ' of ' + node.scrollWidth + ' px')[0] };
  })()`);
  console.log(`${name}: rows ${sizes.rows.join(" ")} px, list ${sizes.list} px, ${sizes.whole} whole rows shown, ${sizes.cut} marks cut or wrapped${sizes.long ? `, long title shows ${sizes.long}` : ""}`);
  if (variant !== "now") {
    await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: true, gutter: 16, keep })}`);
    const result = await page.evaluate(lintSource);
    console.log(`  lint: ${result.counts.error} errors, ${result.counts.warn} warns`);
    for (const finding of result.findings.filter((finding) => !finding.kept)) console.log(`  ${finding.level} ${finding.rule} ${finding.element} "${finding.text}"`);
  }
  await page.capture(name);
  return { src: pathToFileURL(path.join(work, `${name}.png`)).href, row: Math.max(...sizes.rows), whole: sizes.whole };
};
// One picture per list: the columns Today, A, B, C; the rows light and dark. The crop is the screen's foot, where the composer is.
const LABELS = { now: "Today", a: "A · two columns", b: "B · dot rail", c: "C · chip and key" };
for (const [list, file] of [["chats", "at"], ["tasks", "tasks"]]) {
  const figures = [];
  for (const scheme of ["light", "dark"]) {
    for (const [variant, label] of Object.entries(LABELS)) {
      const { src, row, whole } = await shot(list, variant, scheme);
      figures.push(`<figure style="margin:0"><figcaption style="margin-bottom:6px">${label} · row ${row} px · ${whole} whole rows</figcaption><div style="width:${WIDTH}px;height:${CROP}px;overflow:hidden;border-radius:8px"><img src="${src}" style="display:block;width:${WIDTH}px;height:${HEIGHT}px;margin-top:${CROP - HEIGHT}px"></div></figure>`);
    }
  }
  const source = path.join(work, `${file}.html`);
  fs.writeFileSync(source, `<!doctype html><meta charset="utf-8"><body style="margin:0;padding:12px;display:grid;grid-template-columns:repeat(4,${WIDTH}px);gap:16px;background:#7a7f87;font:600 14px system-ui;color:#fff">${figures.join("")}</body>`);
  await page.viewport(WIDTH * 4 + 16 * 3 + 24, (CROP + 23) * 2 + 16 + 24, 2);
  await open(pathToFileURL(source).href, "[...document.images].every((image) => image.complete && image.naturalWidth)");
  await page.capture(file);
  fs.copyFileSync(path.join(work, `${file}.png`), path.join(here, `${file}.png`));
}
await page.cleanup();
