// The browser half of capture.py: `<site-url> <pairing code> <out dir> <name> <chat>` captures the main chat at 390 px (dark)
// with the talk card folded, and prints what the chat shows: the rows of the main chat, the thread bars and the card head.
import fs from "node:fs";
import path from "node:path";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir, name, chat, topic] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
await page.go("#/");
await page.evaluate("document.documentElement.dataset.scheme = 'dark'");
await page.go(`#/c/${chat}`);
await page.until("document.querySelectorAll('.talk').length >= 1", "the chat does not show its talk card", 100);
await pause(900);
await page.evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
await pause(500);
const seen = await page.evaluate(`(() => ({
  bubbles: [...document.querySelectorAll('.log .bubble, .log .talk, .log .thread-bar, .log [data-thread]')].map((node) => node.className.split(' ')[0] + ': ' + node.innerText.replace(/\\s+/g, ' ').slice(0, 90)),
  heads: [...document.querySelectorAll('.talk-head')].map((node) => [node.innerText.replace(/\\s+/g, ' '), Math.round(node.getBoundingClientRect().height)]),
}))()`);
console.log(name, JSON.stringify(seen, null, 1));
await page.capture(`topic-root-${name}-390`);
// ^ The phone audit (`scripts/mobile-audit.js`) over the card: nothing runs past the screen's edge.
await page.evaluate("globalThis.MOBILE_AUDIT_GUTTER = 16");
const audit = await page.evaluate(fs.readFileSync(new URL("../../../scripts/mobile-audit.js", import.meta.url), "utf8"));
const head = await page.evaluate("(() => { const box = document.querySelector('.talk-head').getBoundingClientRect(); const card = document.querySelector('.talk').getBoundingClientRect(); return { head: [box.left, box.right], card: [card.left, card.right] }; })()");
console.log(name, "mobile audit", JSON.stringify({ horizontalOverflow: audit.horizontalOverflow, head }));
// ^ The Threads list, and the thread its one row opens.
await page.go(`#/c/${chat}/threads`);
await pause(1200);
await page.capture(`topic-root-${name}-threads-390`);
await page.evaluate("[...document.querySelectorAll('a, button')].find((node) => /Working/.test(node.innerText))?.click()");
await pause(1500);
console.log(name, "thread", await page.evaluate("document.querySelector('.thread-log')?.innerText.replace(/\\s+/g, ' ').slice(0, 500)"));
await page.capture(`topic-root-${name}-thread-390`);
await page.cleanup();
