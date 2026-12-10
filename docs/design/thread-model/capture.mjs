// The browser half of capture.py: `<site-url> <pairing code> <out dir> <scene>` captures the chat and the deploy
// thread at 390 px and (scene `working`) the Threads list the pill opens.
import path from "node:path";
import { animationsEnded, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, out, scene] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(out), prefix: "", timeoutSeconds: 200 });
await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });

const settle = async () => {
  await animationsEnded(page.until);
  await pause(900);
};
const visit = async (hash, ready) => {
  await page.go(hash);
  await page.until(ready, `${hash} did not show`);
  await settle();
};
const shot = async (name) => {
  await pause(300);
  await page.capture(name);
  console.log(`${name}.png`);
};

await visit("#/c/wsx", "!!document.querySelector('.log .thread-bar')");
await shot(`${scene}-chat-390`);
await visit("#/c/wsx/thread/reply-2", "!!document.querySelector('.thread-page .bubble')");
await shot(`${scene}-thread-390`);
if (scene === "working") {
  await visit("#/c/wsx", "!!document.querySelector('.pill[data-kind=\"threads\"]')");
  await page.evaluate("document.querySelector('.pill[data-kind=\"threads\"]').click()");
  await page.until("!!document.querySelector('.reservoir-list li')", "the Threads list did not open");
  await settle();
  await shot("pill-390");
}
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
process.exit(0);
