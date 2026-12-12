// The browser half of capture.py: `<site-url> <pairing code> <out dir> <label>` captures Home at 390 px in dark and light (`data-scheme`, as Settings sets it) with
// "Later" folded, measures the folder headings from the page (the row and its button, px) and runs the design lint.
import fs from "node:fs";
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, outArg, label] = process.argv.slice(2);
const out = path.resolve(outArg);
const page = await launch({ captures: out, prefix: "", timeoutSeconds: 240 });
await page.viewport(390, 844, 2);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
await pair(page, url, code);
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: `folder-head-${label}` });
const measured = {};
// ^ A chat's news is unread only once this device has opened the chat (lib.js `unreadNews`): delta, in the folded folder, was.
await page.go("#/");
await page.until("document.querySelectorAll('.home-rows > li').length >= 2", "Home lists no chats");
const key = await page.evaluate(`document.querySelector('[data-key$="/c/delta"]').dataset.key.replace("/c/", "-c-")`);
await page.evaluate(`localStorage.setItem("wsx-read", JSON.stringify({ "project-${key}": { read: 1 } }))`);
for (const scheme of ["dark", "light"]) {
  await page.go("#/");
  await page.evaluate(`document.documentElement.dataset.scheme = ${JSON.stringify(scheme)}`); // ^ What Settings > Appearance sets.
  await page.until("document.querySelectorAll('.home-rows > li').length >= 2", "Home lists no chats");
  await page.until("document.querySelectorAll('.folder-head').length === 3", "Home lists no three headings");
  if (await page.evaluate(`document.querySelector('.folder-toggle[aria-expanded=false]') === null`)) {
    await page.evaluate(`[...document.querySelectorAll('.folder-toggle')].find((b) => b.textContent.includes('Later')).click()`);
  }
  await page.until("document.querySelector('.folder-toggle[aria-expanded=false] .news-mark')", "Later is not folded with its dot");
  await pause(900);
  // ^ The tap area as a finger finds it: what is under the button's top edge and bottom edge (1 px in), at the label's x.
  measured[scheme] = JSON.parse(await page.evaluate(`JSON.stringify([...document.querySelectorAll('.folder-head')].map((li) => {
    const button = li.querySelector('.folder-toggle'), style = getComputedStyle(button), box = button.getBoundingClientRect();
    const x = li.querySelector('.folder-name').getBoundingClientRect().left + 2;
    const hit = (y) => button.contains(document.elementFromPoint(x, y));
    return { name: button.textContent.trim(), row: li.getBoundingClientRect().height, button: box.height, tapTop: hit(box.top + 1), tapBottom: hit(box.bottom - 1), fontSize: style.fontSize, weight: style.fontWeight, transform: style.textTransform };
  }))`));
  for (const heading of measured[scheme]) if (!heading.tapTop || !heading.tapBottom) throw new Error(`${scheme}: a tap at the ${heading.tapTop ? "bottom" : "top"} edge of ${heading.name} misses its button`);
  await page.capture(`${label}-${scheme}`);
  await lint.lint(`home-${scheme}`);
}
fs.writeFileSync(path.join(out, `${label}-measure.json`), JSON.stringify(measured, null, 1) + "\n");
console.log(`${label}: ${JSON.stringify(measured)}`);
await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
process.exit(0);
