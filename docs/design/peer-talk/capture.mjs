// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures iam-studio's main chat at 390 px, dark and
// light, with its two talk cards folded and then opened, by real presses, and asserts what the owner reads: a card says
// `from wsx` or `to wsx` with its message count, never `Talked to`; the two writers' names differ in color; opened, every
// message is `Name: text` like the folded preview, with no bubble in the card, and this chat's lead (Beaver) has a peer color
// in its own bubbles and in the card, the same one.
import path from "node:path";
import { designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "peer-talk" });
const until = (test, what) => page.until(test, what, 100);
const toEnd = () => page.evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
const heads = () => page.evaluate("[...document.querySelectorAll('.talk .fold-count')].map((node) => node.textContent.trim())");

await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });

for (const scheme of ["dark", "light"]) {
  await page.go("#/");
  await page.evaluate(`document.documentElement.dataset.scheme = ${JSON.stringify(scheme)}`); // ^ What Settings > Appearance sets.
  await page.go("#/c/iam-studio");
  await until("document.querySelectorAll('.talk').length === 2", "the chat does not show its two talk cards");
  await pause(900);
  await toEnd();
  const folded = await heads();
  console.log(scheme, "folded", JSON.stringify(folded));
  if (folded[0] !== "from wsx · 1 message" || folded[1] !== "to wsx · 1 message") throw new Error(`card heads: ${folded}`);
  if (await page.evaluate("document.body.innerText.includes('Talked to')")) throw new Error("the chat still says Talked to");
  await pause(500);
  await page.capture(`folded-${scheme}-390`);
  await lint.lint(`folded-${scheme}-390`);

  await page.evaluate("document.querySelectorAll('.talk .fold-toggle').forEach((button) => button.click())");
  await until("document.querySelectorAll('.talk .talk-said').length === 2", "the cards did not open to their messages");
  await pause(500);
  await toEnd();
  if (await page.evaluate("document.querySelectorAll('.talk .bubble, .talk .bubble-author').length")) throw new Error("an opened card holds a bubble");
  const said = await page.evaluate("[...document.querySelectorAll('.talk .talk-said')].map((node) => [node.firstElementChild.className, node.firstElementChild.textContent.trim(), getComputedStyle(node.firstElementChild).color, node.textContent.trim().slice(0, 14)])");
  console.log(scheme, "opened", JSON.stringify(said));
  if (said.length !== 2 || said.some(([cls]) => cls !== "talk-writer") || said[0][1] !== "Rowan:" || said[1][1] !== "Beaver:") throw new Error(`lines: ${JSON.stringify(said)}`);
  const accent = await page.evaluate("(() => { const probe = document.createElement('i'); probe.style.color = 'var(--color-accent)'; document.body.append(probe); const color = getComputedStyle(probe).color; probe.remove(); return color; })()");
  const text = await page.evaluate("getComputedStyle(document.body).color");
  if (said[0][2] === said[1][2] || said.some(([, , color]) => color === accent || color === text)) throw new Error(`writer colors: ${JSON.stringify(said)}`);
  // ^ Beaver's own bubbles name it in the same color as its line in the card.
  const own = await page.evaluate("(() => { const names = [...document.querySelectorAll('.bubble[data-speaker=manager] .bubble-author')]; return names.length ? getComputedStyle(names[0]).color : null; })()");
  if (own !== said[1][2]) throw new Error(`this chat's lead: ${own} against ${said[1][2]}`);
  await page.capture(`opened-${scheme}-390`);
  await lint.lint(`opened-${scheme}-390`);
}

await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
