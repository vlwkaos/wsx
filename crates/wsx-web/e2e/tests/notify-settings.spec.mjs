// Settings > Notifications and what a push does on the phone (docs/web-client.md "Notifications").
// Only the browser's permission prompt and push service are stubbed: the subscription is the local
// receiver's, the server sends to it, and each payload it decrypts goes to the real sw.js as the
// push Chrome would deliver.
import fs from "node:fs";
import path from "node:path";
import { test, expect, until } from "../fixtures.mjs";

// ^ The full browser: the headless shell keeps no notifications.
test.use({ channel: "chromium", permissions: ["notifications"] });

/** A paired page whose push subscription is the receiver's, at Settings. */
async function settings(page, wsx, platform) {
  await page.addInitScript(({ subscription, platform }) => {
    // ^ Playwright's Android keeps the Mac's `MacIntel`, which with touch reads as an iPad.
    Object.defineProperty(navigator, "platform", { get: () => platform });
    Notification.requestPermission = async () => "granted";
    const made = { toJSON: () => subscription, unsubscribe: async () => true };
    PushManager.prototype.getSubscription = async () => (sessionStorage.subscribed ? made : null);
    PushManager.prototype.subscribe = async () => { sessionStorage.subscribed = "1"; return made; };
  }, { subscription: wsx.push.subscription, platform });
  await page.goto(`${wsx.origin}/`);
  await page.locator("#pair-code").fill(wsx.pairCode());
  await page.locator("#pair-code").press("Enter");
  await expect(page.locator(".app")).toBeVisible();
  await page.goto(`${wsx.origin}/#/settings`);
  await expect(page.getByRole("switch")).toHaveCount(3);
}

const timing = (page) => page.locator('[aria-label="Reminder timing"] .option-row');
const stored = (page) => page.evaluate(() => fetch("api/push").then((r) => r.json()).then((data) => data.choices));

test("silent reminders: stored, shown silent by sw.js, one notice per task, and a tap opens its thread", async ({ page, context, wsx }) => {
  await settings(page, wsx, "Linux armv81");
  await expect(timing(page)).toHaveText(["RemindersOn", "First reminder after4 hours", "Then every24 hours"]);
  await page.getByRole("switch", { name: /^Reminders/ }).click();
  await page.getByRole("radiogroup", { name: "Sound of Reminders" }).getByText("Silent").click();
  await expect.poll(() => stored(page)).toEqual({ manager: false, agents: false, reminders: true, silent: ["reminders"] });

  // ^ A lead's change shows on the next visit, with no restart.
  const config = path.join(wsx.project, "wsx.config.yml");
  fs.writeFileSync(config, fs.readFileSync(config, "utf8").replace("tasks:\n", "tasks:\n  ownerReminder: { everyHours: 72 }\n"));
  await page.reload();
  await expect(timing(page).last()).toHaveText("Then every72 hours");

  const cdp = await context.newCDPSession(page);
  const registrations = [];
  cdp.on("ServiceWorker.workerRegistrationUpdated", (event) => registrations.push(...event.registrations));
  await cdp.send("ServiceWorker.enable");
  const scope = await page.evaluate(() => navigator.serviceWorker.ready.then((registration) => registration.scope));
  const { registrationId } = await until(() => registrations.find((found) => found.scopeURL === scope && !found.isDeleted), "Chrome names the service worker");
  const shown = () => page.evaluate(() => navigator.serviceWorker.ready.then((registration) => registration.getNotifications())
    .then((all) => all.map((notice) => [notice.body, notice.silent])));
  for (const [index, hours] of [4, 28].entries()) {
    const body = `demo #7 waits on you for ${hours} h: pick one`;
    wsx.run(path.resolve(import.meta.dirname, "../../../../target/debug/wsx"), ["task", "post", "-p", "demo", "--title", "waits on you", "--level", "warn"], `${body}\n`);
    const payload = await until(() => wsx.push.received()[index], `the push after ${hours} h`);
    expect(payload).toMatchObject({ kind: "reminders", replace: true, silent: true, body });
    await cdp.send("ServiceWorker.deliverPushMessage", { origin: wsx.origin, registrationId, data: JSON.stringify(payload) });
    await expect.poll(shown).toEqual([[body, true]]);
  }
  const [first, next] = wsx.push.received();
  expect(next.tag).toBe(first.tag);

  // ^ The tap, as sw.js handles it. A made event is not trusted, so its `waitUntil` throws after the work started.
  await context.serviceWorkers()[0].evaluate(async () => {
    const [notification] = await self.registration.getNotifications();
    try { self.dispatchEvent(new NotificationEvent("notificationclick", { notification })); } catch { /* see above */ }
  });
  await expect.poll(() => page.evaluate(() => location.hash)).toBe(next.url);
  expect(next.url).toContain("/thread/");
});

test.describe("on an iPhone", () => {
  test.use({ userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1" });

  test("there is no sound choice, only where iOS sets it", async ({ page, wsx }) => {
    await settings(page, wsx, "iPhone");
    await page.getByRole("switch", { name: /^Reminders/ }).click();
    await expect.poll(() => stored(page)).toMatchObject({ reminders: true });
    await expect(page.getByRole("radiogroup")).toHaveCount(0);
    await expect(page.locator('[aria-label="Notifications"] .option-note')).toHaveText("On iPhone the sound is set in iOS Settings > Notifications > wsx e2e.");
  });
});
