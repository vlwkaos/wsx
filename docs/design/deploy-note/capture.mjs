// The browser half of capture.py: `<site-url> <pairing code> <out dir>`, at 390 px. Opens each deploy note of the main chat
// by a real press and captures the chat and the sheets: the note that put two tasks live (with its commits), the one of no
// task (commits only) and the failed one (its output).
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "deploy-note" });
const shot = async (name) => { await pause(500); await page.capture(name); await lint.lint(name); };
const until = (test, what) => page.until(test, what, 100);
const text = (selector) => `[...document.querySelectorAll(${JSON.stringify(selector)})].map((node) => node.textContent.replace(/\\s+/g, " ").trim())`;

await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
await page.go("#/c/lead");
await until("document.querySelectorAll('.note-link').length === 3", "the chat does not show its three deploy notes");
await page.evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
console.log("notes", JSON.stringify(await page.evaluate(text(".note-link"))));
await shot("chat-390");

const open = async (index, name, parts) => {
  await page.evaluate(`document.querySelectorAll('.note-link')[${index}].click()`);
  await until("!!document.querySelector('dialog .deploy-view')", "the note did not open its sheet");
  await until(`document.querySelectorAll('dialog .deploy-part-title').length >= ${parts.length}`, "the sheet did not read");
  const seen = await page.evaluate(text("dialog .deploy-part-title"));
  console.log(name, JSON.stringify({ hash: await page.evaluate("location.hash"), parts: seen,
    tasks: await page.evaluate(text("dialog .row-link")), commits: await page.evaluate(text("dialog .deploy-commit")) }));
  if (JSON.stringify(seen) !== JSON.stringify(parts)) throw new Error(`${name}: parts ${JSON.stringify(seen)}`);
  await shot(name);
  await page.evaluate("history.back()");
  await until("!document.querySelector('dialog .deploy-view')", "the sheet did not close");
};
await open(0, "sheet-tasks-390", ["Put live", "Commits"]);
await open(1, "sheet-commits-390", ["Commits"]);
await open(2, "sheet-failed-390", ["Output", "Commits"]);
await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
