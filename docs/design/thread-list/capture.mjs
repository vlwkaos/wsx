// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures the main chat, its Threads list and the
// thread the "replying in" line opens, at 390 px.
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "thread-list" });
const shot = async (name) => { await pause(500); await page.capture(name); await lint.lint(name); };
const until = (test, what) => page.until(test, what, 30);

await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });

await page.go("#/c/lead");
await until("!!document.querySelector('.log .replying')", "no replying line in the main chat");
await pause(900);
await page.evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
await shot("chat-replying-390");
await page.evaluate("document.querySelector('.log .replying').click()");
await until("location.hash.includes('thread') && !!document.querySelector('[role=dialog] .typing, dialog .typing')", "the line did not open the thread with its typing bubble");
console.log("opened", await page.evaluate("location.hash"));
await shot("thread-working-390");

await page.go("#/");
await page.go("#/c/lead/threads");
await until("!!document.querySelector('.reservoir-past')", "no Threads list");
console.log("rows", await page.evaluate("document.querySelectorAll('.reservoir .need').length"));
await shot("threads-390");

await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
