// Captures the built chat (docs/design/task-asks/README.md) on a running web site of this build, whose project
// chat `<chat>` holds the staged log of stage-built.py: the main chat (each thread once, as its root's bar with its
// state), the Threads list over it, and a thread opened from its bar; 390 px (2x) and 1280 px, dark and light.
//   node docs/design/task-asks/capture-built.mjs <site-url> <pairing code> <chat> <out dir>
import fs from "node:fs";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, chat, out] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
const page = await launch({ captures: out, prefix: "", timeoutSeconds: 240 });
const { send, evaluate, until, viewport, capture, go, cleanup } = page;
await viewport(390, 844, 2);
await pair(page, url, code);
const scheme = (value) => evaluate(value === "light" ? "document.documentElement.dataset.scheme = 'light'" : "delete document.documentElement.dataset.scheme");
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
const settle = () => pause(600);
for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
  await viewport(width, height, scale);
  for (const dark of ["dark", "light"]) {
    await scheme(dark);
    const name = (screen) => `${screen}-${width}-${dark}`;
    await go(`#/c/${chat}`);
    await until("document.querySelectorAll('.thread-bar').length >= 3", "the chat shows fewer than three thread bars");
    await settle();
    await capture(name("chat"));
    // ^ The Threads pill opens the list of threads that ask, wait for the lead or have an unread reply.
    await evaluate("document.querySelector('.pill[data-kind=threads]').click()");
    await until("!!document.querySelector('.reservoir[aria-label=Threads] .need')", "the Threads list is empty");
    await settle();
    await capture(name("threads"));
    await evaluate("document.querySelector('.reservoir[aria-label=Threads] .row-open').click()");
    await until("!!document.querySelector('.thread-page .thread-log article')", "the thread did not open");
    await settle();
    await capture(name("thread"));
  }
}
console.log(`captured into ${out}`);
await cleanup();
process.exit(0);
