// Captures the unified Front/workstream screens (Home, Front, companion, New epic) at
// 390x844 touch and 1280x800, running the ui-view-standards design lint on each:
//   node capture.mjs <site-url> <pairing code> <out dir>
// Against a scratch dev site (scripts/dev.sh layout) seeded with a Front, one epic and
// one owned workstream. Waits seeded in that state keep the runner from spending turns.
import fs from "node:fs";
import path from "node:path";
import { designLint, launch, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, outArg] = process.argv.slice(2);
const out = path.resolve(outArg);
fs.mkdirSync(out, { recursive: true });
const page = await launch({ captures: out, prefix: "", timeoutSeconds: 240 });
const shot = (name) => page.capture(name);
const lint = designLint({ evaluate: page.evaluate, captures: out, file: "workstream-front" });

await page.viewport(390, 844, 2);
await page.send("Emulation.setEmulatedMedia", {
  features: [
    { name: "prefers-color-scheme", value: "dark" },
    { name: "prefers-reduced-motion", value: "reduce" },
  ],
});
const { pair } = await import("../../../scripts/web-cdp.mjs");
await pair(page, url, code);
await page.go("#/");
await page.until("document.querySelectorAll('.home-rows > li').length >= 1", "Home lists no project");
await pause(900);
await shot("home-390");
await lint.lint("home");
await page.viewport(1280, 800, 1);
await pause(400);
await shot("home-1280");
await lint.lint("home");

const ids = await page.evaluate(`(async () => {
  const row = document.querySelector('.home-rows > li a');
  const project = Number((row?.getAttribute('href') ?? '').match(/#\\/w\\/(\\d+)/)?.[1]);
  const state = await (await fetch('api/workstreams/' + project)).json();
  return { project, companion: state.state?.companions?.[0]?.id };
})()`);
if (!ids.project) throw new Error("no project id on Home");
console.log(`project ${ids.project}, companion ${ids.companion}`);

await page.viewport(390, 844, 2);
await page.go(`#/w/${ids.project}`);
await page.until("document.querySelectorAll('.log .bubble').length >= 1", "Front shows no bubbles");
await pause(600);
await shot("front-390");
await lint.lint("front");
await page.viewport(1280, 800, 1);
await pause(400);
await shot("front-1280");
await lint.lint("front");

if (ids.companion != null) {
  await page.viewport(390, 844, 2);
  await page.go(`#/w/${ids.project}/companion/${ids.companion}`);
  await page.until("document.querySelectorAll('.log .bubble').length >= 1", "Epic shows no bubbles");
  await pause(600);
  await shot("companion-390");
  await lint.lint("companion");
  await page.viewport(1280, 800, 1);
  await pause(400);
  await shot("companion-1280");
  await lint.lint("companion");
}

await page.viewport(390, 844, 2);
await page.go(`#/w/${ids.project}/epic`);
await page.until("document.querySelector('dialog[open]')", "New epic dialog did not open");
await pause(600);
await shot("epic-390");
await lint.lint("epic");

await lint.finish((message) => { throw new Error(message); });
await page.cleanup();
process.exit(0);
