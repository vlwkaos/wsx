// The browser half of capture.py: `<site-url> <pairing code> <out dir> <name> <chat> <topic>` opens the task's thread at 390 px
// (dark) and captures it twice: the whole thread on a tall phone and the newest look on a normal phone.
import path from "node:path";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir, name, chat, topic] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
await page.go("#/");
await page.evaluate("document.documentElement.dataset.scheme = 'dark'");
await page.go(`#/c/${chat}/thread/${topic}`);
await page.until("document.querySelectorAll('.thread-log .check-capture img').length >= 1", "the thread shows no picture", 100);
await pause(1200);
const seen = await page.evaluate(`(() => ({
  bubbles: [...document.querySelectorAll('.thread-log .bubble, .thread-log .stand-in-fold')].map((node) => node.className.split(' ')[0] + ': ' + node.innerText.replace(/\\s+/g, ' ').slice(0, 60)),
  strips: [...document.querySelectorAll('.thread-log .check-strip')].map((node) => [node.children.length, Math.round(node.getBoundingClientRect().height)]),
}))()`);
console.log(name, JSON.stringify(seen));
await page.evaluate("(() => { const log = document.querySelector('.thread-log'); log.scrollTop = log.scrollHeight; })()");
await pause(500);
await page.capture(`look-fold-${name}-390`);
await page.viewport(390, 3600, 1);
await pause(800);
await page.evaluate("(() => { const log = document.querySelector('.thread-log'); log.scrollTop = 0; })()");
await page.capture(`look-fold-${name}-tall-390`);
await page.cleanup();
