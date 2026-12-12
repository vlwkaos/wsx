// The browser half of capture.py: `<site-url> <pairing code> <out dir> <journey> <lead-replies file>`, at 390 px.
// `screens` captures the main chat, its Threads list and the thread the "replying in" line opens. `answer` answers a
// thread that asks, by real presses, and asserts its row and the main chat's end before and after the lead replies.
import fs from "node:fs";
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir, journey, leadReplies] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: `thread-list-${journey}` });
const shot = async (name) => { await pause(500); await page.capture(name); await lint.lint(name); };
const until = (test, what) => page.until(test, what, 100);
const press = (selector) => page.evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);

await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });

if (journey === "screens") {
  // ^ Both schemes, as Settings > Appearance sets one; the dark captures keep their names.
  for (const scheme of ["dark", "light"]) {
    const tag = scheme === "dark" ? "" : "-light";
    await page.go("#/");
    await page.evaluate(`document.documentElement.dataset.scheme = ${JSON.stringify(scheme)}`);
    await page.go("#/c/lead");
    await until("!!document.querySelector('.log .replying')", "no replying line in the main chat");
    await pause(900);
    await page.evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
    // ^ The working mark is one dot where the words already say who works: the header, the thread's bar, the replying line.
    const marks = await page.evaluate("['.bar-state', '.thread-bar', '.replying'].map((at) => [at, document.querySelectorAll(`${at} .typing-dot`).length])");
    console.log("typing marks", JSON.stringify(marks));
    if (JSON.stringify(marks) !== JSON.stringify([[".bar-state", 1], [".thread-bar", 0], [".replying", 1]])) throw new Error(`typing marks: ${JSON.stringify(marks)}`);
    if (await page.evaluate("!!document.querySelector('.thread-unread')")) throw new Error("an unread dot is still drawn");
    await shot(`chat-replying${tag}-390`);
    await press(".log .replying");
    await until("location.hash.includes('thread') && !!document.querySelector('dialog .typing')", "the line did not open the thread with its typing bubble");
    console.log("opened", await page.evaluate("location.hash"));
    await shot(`thread-working${tag}-390`);
    await page.go("#/");
    await page.go("#/c/lead/threads");
    await until("!!document.querySelector('.reservoir-past')", "no Threads list");
    console.log("rows", await page.evaluate("document.querySelectorAll('.reservoir .need').length"));
    await shot(`threads${tag}-390`);
  }
} else {
  const ROW = ".reservoir .need[data-key=reply-81]";
  const text = (selector) => `(document.querySelector(${JSON.stringify(selector)})?.textContent ?? "").replace(/\\s+/g, " ").trim()`;
  const rowSays = async (words) => {
    await until(`${text(`${ROW} .thread-line`)}.includes(${JSON.stringify(words)})`, `the row does not say ${words}`);
    const at = await page.evaluate(`[...document.querySelectorAll('.reservoir .need')].map((row) => row.dataset.key).indexOf("reply-81") + 1`);
    const unread = await page.evaluate(`!!document.querySelector(${JSON.stringify(`${ROW} .thread-line[data-unread]`)})`);
    console.log(`  row ${at}${unread ? ", unread" : ""}: ${await page.evaluate(text(`${ROW} .thread-line`))}`);
    console.log(`  main chat ends: ${await page.evaluate(text(".log .replying")) || "(no replying line)"}`);
  };

  await page.go("#/c/lead/threads");
  await until(`!!document.querySelector(${JSON.stringify(ROW)})`, "no row for the thread that asks");
  console.log("before the answer");
  await rowSays("Your turn");
  await press(`${ROW} .row-open`);
  await until("!!document.querySelector('dialog .composer-field')", "the row did not open its thread");
  await page.evaluate("document.querySelector('dialog .composer-field').focus()");
  await page.send("Input.insertText", { text: "Yes, push quiet posts too." });
  await pause(300);
  await press("dialog .composer-send");
  await until("!!document.querySelector('dialog .typing')", "the thread does not show the lead typing");
  // ^ The way a person leaves the thread: its Back, then the Threads pill.
  await page.evaluate("history.back()");
  await until("!document.querySelector('dialog .composer-field')", "the thread did not close");
  if (!(await page.evaluate("!!document.querySelector('.reservoir')"))) await press(".pill[data-kind=threads]");
  console.log("after the answer");
  await rowSays("You: Yes, push quiet posts too.");
  await until("!!document.querySelector('.log .replying')", "no replying line after the answer");
  await page.evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
  await shot("answered-390");
  fs.writeFileSync(leadReplies, "");
  console.log("after the lead replies");
  await until("!document.querySelector('.log .replying')", "the replying line stayed after the reply");
  await rowSays("Rowan: Quiet posts push too now.");
  await shot("replied-390");
}

await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
