// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures the built Settings > Notifications at
// 390 px, dark and light, with the reminder on (4 hours) and off (0).
import crypto from "node:crypto";
import path from "node:path";
import { animationsEnded, designLint, launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code, out] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(out), prefix: "", timeoutSeconds: 200 });
await page.viewport(390, 844, 2);
const lint = designLint({ evaluate: page.evaluate, captures: process.env.WSX_TEST_WORK, file: "notifications" });
await pair(page, url, code);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });

// ^ A stored subscription with both switches on: a headless browser cannot make a real one. The endpoint is on an
// allowed push service and never called.
const ecdh = crypto.createECDH("prime256v1");
ecdh.generateKeys();
const keys = { p256dh: ecdh.getPublicKey().toString("base64url"), auth: crypto.randomBytes(16).toString("base64url") };
const subscription = { endpoint: "https://fcm.googleapis.com/fcm/send/demo", keys };
const saved = await page.evaluate(`fetch("api/push", { method: "POST", headers: { "content-type": "application/json" },
  body: JSON.stringify({ subscription: ${JSON.stringify(subscription)}, choices: { manager: true, agents: true, silent: [] } }) }).then((r) => r.status)`);
if (saved !== 200) throw new Error(`api/push answered ${saved}`);

const shot = async (scheme, name) => {
  // ^ The page's own scheme setting, and a reload so the reminder is read again.
  await page.evaluate(`localStorage.setItem("wsx-scheme", ${JSON.stringify(scheme)}); location.reload()`);
  await pause(1500);
  await page.go("#/settings");
  await page.until("!!document.querySelector('.remind input')", "the reminder row did not show");
  await page.until("!!document.querySelector('.notify input[type=checkbox]:checked')", "the switches did not load");
  await animationsEnded(page.until);
  await pause(600);
  await page.capture(name);
  await lint.lint(name);
  console.log(`${name}.png`);
};
for (const hours of [4, 0]) {
  const status = await page.evaluate(`fetch("api/push/reminders", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ hours: ${hours} }) }).then((r) => r.status)`);
  if (status !== 200) throw new Error(`api/push/reminders answered ${status}`);
  for (const scheme of ["dark", "light"]) await shot(scheme, `built-390-${scheme}${hours ? "" : "-off"}`);
}
await lint.finish((message) => { throw new Error(message); });
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
process.exit(0);
