// Captures the built threads (docs/design/task-threads.md) on a running web site of this build,
// whose project chat `<chat>` holds the staged log of stage-built.py: the main chat, a thread
// opened from its root's bar, and For you opening the thread of an open ask; 390 px (2x) and
// 1280 px, dark and light.
//   node docs/design/task-threads/capture-built.mjs <site-url> <pairing code> <chat> <out dir>
import fs from "node:fs";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, chat, out] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
const page = await launch({ captures: out, prefix: "", timeoutSeconds: 240 });
const { send, evaluate, until, viewport, capture, go, cleanup } = page;
await viewport(390, 844, 2);
await pair(page, url, code);
// ^ As web-tasks-check.mjs `inScheme`: the page is dark unless the root says light.
const scheme = (value) => evaluate(value === "light" ? "document.documentElement.dataset.scheme = 'light'" : "delete document.documentElement.dataset.scheme");
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
const settle = () => pause(600);
for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
  await viewport(width, height, scale);
  for (const dark of ["dark", "light"]) {
    await scheme(dark);
    const name = (screen) => `${screen}-${width}-${dark}`;
    await go(`#/c/${chat}`);
    await until("document.querySelectorAll('.thread-bar').length >= 2", "the chat shows no thread bars");
    await settle();
    // ^ The chat's end: the open ask of a thread is last; the first root's bar is above it.
    await capture(name("chat"));
    // ^ A tap on the first root's bar opens its thread.
    await evaluate("document.querySelector('.thread-bar:not([data-asks])').click()");
    await until("!!document.querySelector('.thread-page .thread-log article')", "the thread did not open");
    await settle();
    await capture(name("thread"));
    await go("#/for-you");
    await until("!!document.querySelector('.foryou .need')", "For you shows no item");
    await evaluate("[...document.querySelectorAll('.foryou button')].find((b) => /^Reply/.test(b.getAttribute('aria-label') ?? '')).click()");
    await until("location.hash.includes('/thread/reply-') && !!document.querySelector('.thread-page .thread-log article')", "For you did not open the thread");
    await settle();
    await capture(name("foryou"));
  }
}
console.log(`captured into ${out}`);
await cleanup();
process.exit(0);
