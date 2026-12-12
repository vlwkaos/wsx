// The browser half of capture.py: `<site-url> <pairing code> <out dir>`, at 390 px in the dark. It opens the chat's
// Threads list and captures it, printing each row's words.
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "thread-row-words" });

await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }, { name: "prefers-color-scheme", value: "dark" }] });
await page.go("#/c/lead/threads");
await page.until("document.querySelectorAll('.reservoir .need').length >= 2", "no task rows in the Threads list", 100);
await pause(600);
const rows = await page.evaluate("[...document.querySelectorAll('.reservoir .need')].map((row) => row.innerText.replace(/\\s+/g, ' ').trim())");
console.log(rows.join("\n"));
// ^ Each row is two lines: what the thread is about, then where it stands. The owner's turn says what to check.
const says = (at, words) => { if (!words.every((word) => rows[at]?.includes(word))) throw new Error(`row ${at} lacks ${words}: ${rows[at]}`); };
const find = (title) => rows.findIndex((row) => row.startsWith(title));
const check = (title, words) => { const at = find(title); if (at < 0) throw new Error(`no row ${title}: ${rows.join(" | ")}`); says(at, words); };
check("#1 Search finds a chat by its title", ["Your turn", "Check 1: The search box finds a chat by a word of its title"]);
check("#2 Settings keep their place after a reload", ["Your turn", "Check 3: The scroll position stays after a reload"]);
check("#3 Web push says who wrote", ["In progress", "Rowan: Reading how a push names its writer."]);
check("#4 Old chats get a title", ["Live", "Rowan: Old chats have a title now."]);
await page.capture("threads-390-dark");
await lint.lint("threads-390-dark");
await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
