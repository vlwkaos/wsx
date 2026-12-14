// Measures the web composer's bottom row at 390 px and takes a picture of each case.
//   node docs/design/composer-bottom-row/measure.mjs <site-url> <pairing code> <out dir> <label>
// `<site-url>` and the code are a running site's (`scripts/dev.sh web`, then `wsx web pair`; docs/web-client.md). The
// page's own app.css and theme draw a fixture of the composer built the way chat.js builds it (ComposerBox), so every case
// is one state: an empty field, three lines, with pills, with a quote row, with both. Run it once on the commit before
// the change (label `before`) and once after (`after`); the pictures are `<out dir>/composer-<label>-<case>-390.png`.
// Every number is px. Left and right gap: the attach glyph's drawn left edge (the svg path's box plus half its stroke) to
// the card's left edge; Send's circle (.send-mark) right edge to the card's right edge. Bottom gaps: the glyph's drawn
// bottom, each pill's border box and the circle, to the card's inner (padding box) bottom edge. Exit 1 unless left and
// right agree within 1 px, every bottom gap agrees within 1 px, and the attach and Send hit boxes are 44 px or more.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, dir, label] = process.argv.slice(2);
if (!label) throw new Error("usage: measure.mjs <site-url> <pairing code> <out dir> <label>");
const lib = fs.readFileSync(fileURLToPath(new URL("../../../crates/wsx-web/web/lib.js", import.meta.url)), "utf8");
const iconPath = (name) => new RegExp(`^\\s*${name}: "([^"]+)"`, "m").exec(lib)[1];
fs.mkdirSync(dir, { recursive: true });

const icon = (name) => `<svg class="icon" viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(name)}"/></svg>`;
const pills = `<div class="pills" role="group">${["unchecked", "play", "routines"].map((name) => `<button class="pill" type="button">${icon(name)}<span class="pill-count">2</span></button>`).join("")}</div>`;
const quote = `<div class="reply-quote"><span class="reply-quote-mark">${icon("send")}</span><span class="reply-quote-text">A quoted line</span></div>`;
const card = ({ lines, withPills, withQuote }) => `
  <div class="composer"><div class="composer-row">
    ${withQuote ? quote : ""}
    <button class="icon-button" type="button" aria-label="Attach files">${icon("attach")}</button>
    ${withPills ? pills : ""}
    <div class="composer-input"><textarea class="composer-field" rows="${lines}">${Array(lines).fill("line").join("\n").slice(lines === 1 ? 4 : 0)}</textarea></div>
    <button class="button button-primary composer-send" type="button" aria-label="Send"><span class="send-mark" aria-hidden="true">${icon("send")}</span><span class="send-text">Send</span></button>
  </div></div>`;
const CASES = {
  empty: { lines: 1 }, "three-lines": { lines: 3 }, pills: { lines: 1, withPills: true },
  quote: { lines: 1, withQuote: true }, "pills-quote-three-lines": { lines: 3, withPills: true, withQuote: true },
};

const page = await launch({ captures: path.resolve(dir), prefix: "", timeoutSeconds: 120 });
await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });

const read = (selector) => `(() => { const r = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect(); return r && { left: r.left, right: r.right, top: r.top, bottom: r.bottom }; })()`;
let failed = false;
for (const [name, spec] of Object.entries(CASES)) {
  await page.evaluate(`(() => {
    document.getElementById("composer-fixture")?.remove();
    const host = document.createElement("div");
    host.id = "composer-fixture"; host.className = "app";
    host.style.cssText = "position:fixed;left:0;right:0;bottom:0;display:block;height:auto;min-height:0;z-index:99;background:var(--color-bg)";
    host.innerHTML = ${JSON.stringify(card(spec))};
    document.body.append(host);
  })()`);
  await pause(300);
  const m = await page.evaluate(`(() => {
    const box = (selector) => { const r = document.querySelector(selector)?.getBoundingClientRect(); return r && { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height }; };
    const card = document.querySelector("#composer-fixture .composer");
    const border = parseFloat(getComputedStyle(card).borderBottomWidth);
    const stroke = parseFloat(getComputedStyle(document.querySelector("#composer-fixture .icon-button path")).strokeWidth) / 2;
    return {
      card: box("#composer-fixture .composer"), border, stroke,
      attachPath: box("#composer-fixture .icon-button path"), attachHit: box("#composer-fixture .icon-button"),
      mark: box("#composer-fixture .send-mark"), sendHit: box("#composer-fixture .composer-send"),
      pills: [...document.querySelectorAll("#composer-fixture .pill")].map((p) => { const r = p.getBoundingClientRect(); return { bottom: r.bottom }; }),
    };
  })()`);
  const innerBottom = m.card.bottom - m.border;
  const left = m.attachPath.left - m.stroke - m.card.left;
  const right = m.card.right - m.mark.right;
  const bottoms = { attach: innerBottom - (m.attachPath.bottom + m.stroke), send: innerBottom - m.mark.bottom, ...Object.fromEntries(m.pills.map((p, at) => [`pill${at + 1}`, innerBottom - p.bottom])) };
  const values = Object.values(bottoms);
  const hits = [m.attachHit.width, m.attachHit.height, m.sendHit.width, m.sendHit.height];
  const ok = Math.abs(left - right) <= 1 && Math.max(...values) - Math.min(...values) <= 1 && hits.every((size) => size >= 43.99);
  failed ||= !ok;
  const fixed = (value) => Math.round(value * 100) / 100;
  console.log(`${ok ? "ok  " : "FAIL"} ${name}: left ${fixed(left)}  right ${fixed(right)}  bottoms ${JSON.stringify(Object.fromEntries(Object.entries(bottoms).map(([key, value]) => [key, fixed(value)])))}  hit boxes ${hits.map(fixed).join("x")}`);
  await page.capture(`composer-${label}-${name}-390`, { x: 0, y: m.card.top - 12, width: 390, height: 844 - m.card.top + 12, scale: 2 });
}
await page.cleanup();
process.exit(failed ? 1 : 0);
