// The browser half of capture.py: `<site-url> <pairing code> <out dir> <scene>` captures the chat and the deploy
// thread at 390 px as built, then (scene `working`) edited into the proposal, and the two choices of the Threads pill.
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

// ^ The page's policy refuses a style element and a style attribute, not a built sheet. `mark` puts a message's
// state where its time stands.
const MOCK = `(() => {
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('.thread-bar .typing-dots .typing-dot { width: var(--space-1); height: var(--space-1); }'
    + '.bubble[data-side="out"] .mock-state { align-self: flex-end; }');
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  window.mark = (id, word) => {
    const bubble = document.querySelector('dialog[open] [data-id="' + id + '"]') ?? document.querySelector('.log [data-id="' + id + '"]');
    const time = bubble.querySelector(':scope > .bubble-time');
    if (time) time.textContent = word + ' · ' + time.textContent;
    else bubble.insertAdjacentHTML('beforeend', '<p class="bubble-time mock-state">' + word + '</p>');
  };
})()`;
const DOTS = '<span class="typing-dots"><span class="typing-dot"></span><span class="typing-dot"></span><span class="typing-dot"></span></span>';

await visit("#/c/wsx", "!!document.querySelector('.log .thread-bar')");
const suffix = scene === "working" ? "-today" : "";
await shot(`${scene}-chat-390${suffix}`);
// ^ Each thread the turn reads has the dots on its bar; the message that waits says so; no bubble guesses.
const propose = async () => {
  await page.evaluate(MOCK);
  await page.evaluate(`for (const id of [2, 4]) document.querySelector('.log [data-id="' + id + '"] .thread-count').insertAdjacentHTML('afterend', '${DOTS}');
    window.typing = document.querySelector('.log .bubble-box.typing')?.closest('.bubble');
    window.typing?.setAttribute('hidden', '');
    mark(9, 'Waiting')`);
};
if (scene === "working") {
  await propose();
  await shot("working-chat-390-after");
}

await visit("#/c/wsx/thread/reply-2", "!!document.querySelector('.thread-page .bubble')");
await shot(`${scene}-thread-390${suffix}`);
if (scene === "working") {
  await page.evaluate(`mark(7, 'Read');
    if (window.typing) {
      const dots = window.typing.cloneNode(true);
      dots.removeAttribute('hidden');
      document.querySelector('.thread-log').append(dots);
      document.querySelector('.thread-log').scrollTop = 1e6;
    }`);
  await shot("working-thread-390-after");

  // The Threads pill. A: as built, the owner's turns. B: also the threads the lead works on.
  const open = async () => {
    await visit("#/c/wsx", "!!document.querySelector('.pill[data-kind=\"threads\"]')");
    await page.evaluate("document.querySelector('.pill[data-kind=\"threads\"]').click()");
    await page.until("!!document.querySelector('.reservoir-list li')", "the Threads list did not open");
    await settle();
    await propose();
  };
  await page.send("Page.reload");
  await pause(1200);
  await open();
  await shot("pill-a-390");
  await page.evaluate("[...document.querySelectorAll('.reservoir-head button')].find((button) => button.textContent === 'All').click()");
  await settle();
  await page.evaluate(`document.querySelector('.pill[data-kind="threads"] .pill-count').textContent = String(document.querySelectorAll('.reservoir-list li').length)`);
  await shot("pill-b-390");
}
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
process.exit(0);
