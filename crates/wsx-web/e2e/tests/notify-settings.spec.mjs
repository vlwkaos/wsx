// Settings > Notifications and what a push does on the phone (docs/web-client.md "Notifications").
// The browser's permission prompt and push service are stubbed: the subscription is the local
// receiver's, the server sends to it, and each payload it decrypts goes to the real sw.js as the
// push Chrome would deliver.
import fs from "node:fs";
import path from "node:path";
import { test, expect, pair, until } from "../fixtures.mjs";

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
  await pair(page, wsx);
  await page.goto(`${wsx.origin}/#/settings`);
  await expect(page.getByRole("switch")).toHaveCount(3);
}

const timing = (page) => page.locator('[aria-label="Reminder timing"] .option-row');
const stored = (page) => page.evaluate(() => fetch("api/push").then((r) => r.json()).then((data) => data.choices));

test("a waiting task's second reminder takes the first one's place, silent as chosen, and a tap opens its thread", async ({ page, context, wsx }) => {
  test.setTimeout(180_000);
  await settings(page, wsx, "Linux armv81");
  await expect(timing(page)).toHaveText(["RemindersOn", "First reminder after4 hours", "Then every24 hours"]);
  await page.getByRole("switch", { name: /^Reminders/ }).click();
  await page.getByRole("radiogroup", { name: "Sound of Reminders" }).getByText("Silent").click();
  await expect.poll(() => stored(page)).toEqual({ manager: false, agents: false, reminders: true, silent: ["reminders"] });

  // ^ A real task that waits on the owner (ready for them, or failed where no agent can start),
  // staged 5 h 30 min old: the sweep of the project's task service reminds of it. A check-in
  // starts that service and pushes nothing.
  wsx.cli("chat", "checkin", "-p", "demo", "--in", "7d", "--why", "starts the task service");
  wsx.json("task", "new", "WORK note.txt");
  const task = await until(() => {
    const now = wsx.json("task", "show", "1");
    return now.status.waits_on?.kind === "owner" && now;
  }, "#1 waits on the owner", 60);
  const record = path.join(path.dirname(task.log), "task.json");
  const since = Date.now() - 5.5 * 3_600_000;
  fs.writeFileSync(record, JSON.stringify({ ...JSON.parse(fs.readFileSync(record, "utf8")), state_unix_ms: since, created_unix_ms: since }));
  const reminder = (index) => until(() => wsx.push.received()[index], `reminder ${index + 1}`, 60);
  const first = await reminder(0);

  // ^ A lead shortens the repeat, with no restart: Settings shows it, and the wait's second step is due.
  const config = path.join(wsx.project, "wsx.config.yml");
  fs.writeFileSync(config, fs.readFileSync(config, "utf8").replace("tasks:\n", "tasks:\n  ownerReminder: { everyHours: 1 }\n"));
  await page.reload();
  await expect(timing(page).last()).toHaveText("Then every1 hour");
  const second = await reminder(1);

  for (const payload of [first, second]) {
    expect(payload).toMatchObject({ kind: "reminders", replace: true, silent: true, tag: first.tag });
    expect(payload.body).toMatch(/^demo #1 waits on you for 5 h 3\d min: /);
  }
  expect(first.tag).toMatch(/^wsx-e2e-remind-\d+-1$/);
  expect(second.url).not.toBe(first.url);

  const cdp = await context.newCDPSession(page);
  const registrations = [];
  cdp.on("ServiceWorker.workerRegistrationUpdated", (event) => registrations.push(...event.registrations));
  await cdp.send("ServiceWorker.enable");
  const scope = await page.evaluate(() => navigator.serviceWorker.ready.then((registration) => registration.scope));
  const { registrationId } = await until(() => registrations.find((found) => found.scopeURL === scope && !found.isDeleted), "Chrome names the service worker");
  const deliver = (payload) => cdp.send("ServiceWorker.deliverPushMessage", { origin: wsx.origin, registrationId, data: JSON.stringify(payload) });
  const worker = context.serviceWorkers()[0];
  const shown = () => worker.evaluate(async () => (await self.registration.getNotifications()).map((notice) => [notice.data.url, notice.silent]));
  const replaced = async () => {
    for (const payload of [first, second]) {
      await deliver(payload);
      await expect.poll(shown).toEqual([[payload.url, true]]);
    }
  };
  await replaced();

  // ^ The tap, as sw.js handles it. A made event is not trusted, so its `waitUntil` throws after the work started.
  await worker.evaluate(async () => {
    const [notification] = await self.registration.getNotifications();
    try { self.dispatchEvent(new NotificationEvent("notificationclick", { notification })); } catch { /* see above */ }
  });
  await expect.poll(() => page.evaluate(() => location.hash)).toBe(second.url);
  expect(second.url).toContain("/thread/");

  // ^ iOS ignores `tag` and keeps both (webkit.org/b/258922). Chrome cannot be told to, so a list
  // in the worker stands in for the phone's; each notice still says its tag.
  await worker.evaluate(() => {
    const list = [];
    self.registration.showNotification = async (title, options) => {
      const notice = { ...options, title, close: () => list.splice(list.indexOf(notice), 1) };
      list.push(notice);
    };
    self.registration.getNotifications = async () => [...list];
  });
  await replaced();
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
