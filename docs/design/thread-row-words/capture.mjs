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
// ^ Each your-turn task row says what to check and, under it, which task it is, with no tap.
const says = (at, words) => { if (!words.every((word) => rows[at]?.includes(word))) throw new Error(`row ${at} lacks ${words}: ${rows[at]}`); };
says(0, ["#1: check The search box finds a chat by a word of its title", "Your turn", "#1 Search finds a chat by its title"]);
says(1, ["#2: check The scroll position stays after a reload", "+2 more", "Your turn", "#2 Settings keep their place"]);
await page.capture("threads-390-dark");
await lint.lint("threads-390-dark");
await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
