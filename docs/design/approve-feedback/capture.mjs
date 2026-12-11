// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures the built chat at 390 px, with real presses.
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 240 });
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "approve-feedback" });
const shot = async (name) => { await pause(500); await page.capture(name); await lint.lint(name); };

await page.viewport(390, 844, 2);
await pair(page, url, code);
// ^ No chat agent starts inside a task's boundary: the host's line that says so is not part of the screen.
await page.evaluate(`new MutationObserver(() => document.querySelectorAll('.note').forEach((node) => { if (node.textContent.includes('cannot start the chat agent')) node.style.display = 'none'; })).observe(document.body, { subtree: true, childList: true, characterData: true })`);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
const open = async (hash, ready) => {
  await page.go("#/");
  await page.go(hash);
  await page.until(`!!document.querySelector(${JSON.stringify(ready)})`, `${hash}: no ${ready}`, 30);
  await pause(900);
};
const click = (selector, words) => page.evaluate(`[...document.querySelectorAll(${JSON.stringify(selector)})].filter((node) => node.textContent.trim().startsWith(${JSON.stringify(words)})).at(-1).click()`);
const until = (test, what) => page.until(test, what, 40);
const bottom = (log) => page.evaluate(`(() => { const log = document.querySelector(${JSON.stringify(log)}); log.scrollTop = log.scrollHeight; })()`);

await open("#/c/lead", ".bubble .ask-options");
await shot("a-asked-390");
await click(".bubble .ask-options button", "Approve");
await until("document.querySelectorAll('.bubble [data-done]').length === 1", "the install has no line");
await page.evaluate(`[...document.querySelectorAll('.bubble .ask-options button')].find((node) => node.textContent.trim() === 'Approve').click()`);
await until("document.querySelectorAll('.bubble [data-done]').length === 2 && [...document.querySelectorAll('.bubble [data-done]')].some((node) => node.textContent.includes('failed'))", "the check has no failure");
await bottom(".log");
await shot("b-decided-390");
// ^ From the owner's message about the failed task: the reply with its card, then the pointer's.
await page.evaluate("document.querySelector('.thread-card').closest('article').previousElementSibling.scrollIntoView({ block: 'start' })");
// ^ Past the first lines, so the floating button covers no control.
await page.evaluate("document.querySelector('.log').scrollTop += 110");
await shot("l-card-390");
await bottom(".log");

await open("#/c/lead/thread/task-1", ".thread-state .story");
// ^ As it opens: at what it asks, not at its end.
await shot("c-thread-asks-390");
await page.evaluate("document.querySelector('.thread-log').scrollTop = 0");
await shot("h-thread-390");
await click(".thread-page .ask-options button", "Land");
await until("[...document.querySelectorAll('.thread-log .status-line')].some((node) => node.textContent.startsWith('Landed #1'))", "no Landed line");
await bottom(".thread-log");
await shot("d-landed-390");
await page.evaluate("document.querySelector('.thread-log .check-item button[title=Pass]')?.click()");
await pause(1500);
await bottom(".thread-log");
await shot("e-passed-390");

await open("#/c/lead", ".pill[data-kind=threads]");
await page.evaluate("document.querySelector('.pill[data-kind=threads]').click()");
await until("!!document.querySelector('.reservoir-past')", "no Past threads line");
await page.evaluate("document.querySelector('.reservoir-past button').click()");
await page.evaluate("(() => { const list = document.querySelector('.reservoir-scroll'); list.scrollTop = list.scrollHeight; })()");
await shot("g-threads-390");
await click(".reservoir-head button", "Activity");
await shot("k-chat-activity-390");

await open("#/", ".home-views");
await click(".home-views button", "Activity");
await until("!!document.querySelector('[aria-label=Activity] .row')", "no activity row");
await shot("j-home-activity-390");
await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
