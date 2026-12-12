// A tap in a real browser: `<site-url> <pairing code>`. The page is open on another screen, the real service worker
// (web/sw.js) runs its own `notificationclick` handler for a notification it really shows, and the real page must end
// up at the notification's place. Chrome cannot click a notification from a script, so the event is dispatched in the
// worker with `waitUntil` collecting the handler's promise; everything the handler calls (`clients.matchAll`,
// `postMessage`, `focus`) is the browser's. The iPhone Home Screen app is not covered here.
import fs from "node:fs";
import path from "node:path";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const [url, code] = process.argv.slice(2);
const page = await launch({ captures: path.resolve(process.env.WSX_TEST_WORK), prefix: "", timeoutSeconds: 120 });
await page.viewport(390, 844, 2);
await pair(page, url, code);
await page.evaluate("navigator.serviceWorker.ready.then(() => true)").catch(() => {});
// ^ The worker claims the page on its first activation; a reload makes sure this page is controlled.
await page.evaluate("location.reload()");
await pause(2000);
await page.until("!!document.querySelector('.app') && !!navigator.serviceWorker.controller", "the page is not controlled by the worker");

// ^ A second connection to the same browser, for the worker's own target (the launcher keeps its socket private).
const profile = fs.readdirSync(process.env.WSX_TEST_WORK).find((name) => name.startsWith("wsx-web-chrome-"));
const [port, endpoint] = fs.readFileSync(path.join(process.env.WSX_TEST_WORK, profile, "DevToolsActivePort"), "utf8").trim().split("\n");
const socket = new WebSocket(`ws://127.0.0.1:${port}${endpoint}`);
await new Promise((resolve) => socket.addEventListener("open", resolve));
let next = 0;
const waiting = new Map();
socket.addEventListener("message", (event) => {
  const message = JSON.parse(event.data);
  if (message.id && waiting.has(message.id)) { waiting.get(message.id)(message); waiting.delete(message.id); }
});
const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
  const id = ++next;
  waiting.set(id, (message) => (message.error ? reject(new Error(JSON.stringify(message.error))) : resolve(message.result)));
  socket.send(JSON.stringify({ id, method, params, sessionId }));
});
await send("Browser.grantPermissions", { permissions: ["notifications"], origin: new URL(url).origin });
const { targetInfos } = await send("Target.getTargets");
const worker = targetInfos.find((target) => target.type === "service_worker" && target.url.endsWith("/sw.js"));
if (!worker) throw new Error(`no service worker target in ${JSON.stringify(targetInfos.map((t) => t.type))}`);
const { sessionId } = await send("Target.attachToTarget", { targetId: worker.targetId, flatten: true });
const inWorker = async (expression) => {
  const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, sessionId);
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
};

const tap = (hash) => inWorker(`(async () => {
  await self.registration.showNotification("tap", { tag: "tap", data: { url: ${JSON.stringify(hash)} } });
  const [notice] = await self.registration.getNotifications({ tag: "tap" });
  if (!notice) return "no notification was shown";
  let pending;
  const real = ExtendableEvent.prototype.waitUntil;
  ExtendableEvent.prototype.waitUntil = function (promise) { pending = promise; };
  try { self.dispatchEvent(new NotificationEvent("notificationclick", { notification: notice })); } finally { ExtendableEvent.prototype.waitUntil = real; }
  await pending;
  return "handled";
})()`);

const windows = async () => (await send("Target.getTargets")).targetInfos.filter((target) => target.type === "page" && target.url.startsWith(url)).length;
const before = await windows();
const results = [];
for (const hash of ["#/c/wsx/thread/task-4", "#/c/wsx", "#/s/12/chat"]) {
  await page.evaluate('location.hash = "#/settings"');
  await pause(300);
  const said = await tap(hash);
  await pause(500);
  results.push({ tapped: hash, handler: said, pageAt: await page.evaluate("location.hash"), windows: await windows() });
}
// ^ No window open: `openWindow(scope + hash)` makes a new page at that address. A new target at the same address is
// what the browser then loads; it must boot into the place, not into the start page.
const cold = [];
for (const hash of ["#/c/wsx/thread/task-4", "#/s/12/chat"]) {
  const { targetId } = await send("Target.createTarget", { url: `${url}/${hash}` });
  const { sessionId: coldSession } = await send("Target.attachToTarget", { targetId, flatten: true });
  await pause(2500);
  const { result } = await send("Runtime.evaluate", { expression: "location.hash + '|' + !!document.querySelector('.app')", returnByValue: true }, coldSession);
  cold.push({ opened: hash, pageAt: result.value.split("|")[0], app: result.value.endsWith("true") });
  await send("Target.closeTarget", { targetId });
}
console.log(JSON.stringify({ windowsBefore: before, results, cold }, null, 1));
const wrong = [...results.filter((one) => one.pageAt !== one.tapped || one.windows !== before),
  ...cold.filter((one) => one.pageAt !== one.opened || !one.app)];
await page.cleanup();
if (wrong.length) { console.error("FAIL", JSON.stringify(wrong)); process.exit(1); }
process.exit(0);
