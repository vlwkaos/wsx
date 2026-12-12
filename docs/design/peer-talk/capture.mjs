// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures iam-studio's main chat at 390 px, dark and
// light, with its two talk cards folded and then opened, by real presses, and asserts what the owner reads: a card says
// `from wsx` or `to wsx` with its message count, never `Talked to`; the two writers' names differ in color, a linked name's "(lead)" is not underlined; opened, every
// message is a bubble.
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
  await until("document.querySelectorAll('.talk .bubble').length === 2", "the cards did not open to bubbles");
  await pause(500);
  await toEnd();
  const writers = await page.evaluate("[...document.querySelectorAll('.talk .bubble .bubble-author')].map((node) => [node.textContent.trim(), getComputedStyle(node).color])");
  console.log(scheme, "opened", JSON.stringify(writers));
  if (writers.length !== 2 || writers[0][1] === writers[1][1]) throw new Error(`writers: ${JSON.stringify(writers)}`);
  const cards = await page.evaluate("[...document.querySelectorAll('.talk')].map((card) => [card.querySelector('.fold-count').textContent.trim().split(' · ')[0], card.querySelector('.bubble .bubble-author').textContent.trim(), card.querySelector('.bubble .bubble-box').textContent.trim().slice(0, 12)])");
  if (JSON.stringify(cards) !== JSON.stringify([["from wsx", "Rowan", "Beaver, wsx "], ["to wsx", "Beaver", "It takes mai"]])) throw new Error(`cards: ${JSON.stringify(cards)}`);
  const labels = await page.evaluate("[...document.querySelectorAll('.talk .bubble')].map((node) => node.getAttribute('aria-label'))");
  if (JSON.stringify(labels) !== JSON.stringify(["Rowan, lead", "Beaver, lead"])) throw new Error(`bubble labels: ${JSON.stringify(labels)}`);
  // ^ The linked name is underlined, the muted "(lead)" after it is not: the link itself has no line, its name span has.
  const lines = await page.evaluate("(() => { const link = document.querySelector('.talk a.bubble-author'); return [getComputedStyle(link).textDecorationLine, getComputedStyle(link.querySelector('span')).textDecorationLine, getComputedStyle(link, '::after').content]; })()");
  if (lines[0] !== "none" || !lines[1].includes("underline") || !lines[2].includes("(lead)")) throw new Error(`lead tag underline: ${JSON.stringify(lines)}`);
  await page.capture(`opened-${scheme}-390`);
  await lint.lint(`opened-${scheme}-390`);
}

await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
