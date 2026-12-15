// The browser half of capture.py: `<site-url> <pairing code> <out dir> limit|back`. The main chat of the lead at its usage limit
// (or back) at 390 and 1280 px, and the thread the stand-in answered in at 390 px.
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir, state] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: `stand-in-${state}` });
const shot = async (name) => { await pause(500); await page.capture(name); await lint.lint(name); };
const until = (test, what) => page.until(test, what, 100);
const text = (selector) => `[...document.querySelectorAll(${JSON.stringify(selector)})].map((node) => node.textContent.replace(/\\s+/g, " ").trim())`;
const end = "(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()";

await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
for (const [width, height] of [[390, 844], [1280, 800]]) {
  await page.viewport(width, height, 2);
  await page.go("#/c/lead");
  await until("document.querySelectorAll('.bubble').length >= 3", "the chat does not show its bubbles");
  await page.evaluate(end);
  console.log(state, width, JSON.stringify(await page.evaluate(text(".bubble-author, .held, .limit-line, .fold, .replying-words, .status-line, .bar-state"))));
  await shot(`${state}-main-${width}`);
}
await page.viewport(390, 844, 2);
await page.go("#/c/lead/thread/reply-10");
await until("!!document.querySelector('.thread-page .bubble')", "the thread did not open");
console.log(state, "thread", JSON.stringify(await page.evaluate(text(".thread-page .bubble-author, .thread-page .held, .limit-line, .thread-page .fold"))));
await shot(`${state}-thread-390`);
await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
