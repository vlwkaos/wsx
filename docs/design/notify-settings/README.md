# Notification settings: sound and reminder timing

Status: mock-ups and plan only. Nothing is built; the owner picks first (questions at the end).

The owner asked (wsx chat, 2026-12-07) to adjust notifications: no sound or vibration only, and the
reminder's timing. Reminders came too often (2026-12-05). The standing rule: no number is fixed, a lead
may change it at any time.

## What a phone does with `silent` and `vibrate`

| | Android Chrome | iPhone, installed Home Screen app |
|---|---|---|
| `silent: true` | supported (Chrome Android 43); no sound, no vibration | `Notification.silent` listed from Safari/iOS 16.6; **effect on an installed app's push not verified** |
| `vibrate: [..]` | **no effect on Android 8 (Oreo) and later**, whatever the Chrome version; the notification channel in Android settings decides | not supported (Safari/iOS: `false`) |
| Sound otherwise | the site's notification channel in Android settings | iOS Settings > Notifications > wsx (a web app is a notification source like any app) |

So "vibration only" cannot be asked of a web push on either phone: where `vibrate` still works (Android
7 and older) it is ignored on every current phone. What a page can choose is *with sound* (the phone's own
sound and vibration for wsx) or *silent* (the notice shows, nothing sounds or vibrates).

Sources:
- MDN browser-compat-data, `ServiceWorkerRegistration.showNotification` `options.vibrate`: Chrome Android
  `false` with the note "In Android Oreo and above, regardless of Chrome version, this parameter has no
  effect" (crbug.com/40630890), Safari/iOS `false`, deprecated and non-standard:
  <https://github.com/mdn/browser-compat-data/blob/main/api/ServiceWorkerRegistration.json>
- MDN browser-compat-data, `Notification.silent`: Chrome Android 43, Safari and Safari iOS 16.6, Firefox
  Android 132; `Notification.vibrate`: Chrome Android 53, Safari iOS `false`:
  <https://github.com/mdn/browser-compat-data/blob/main/api/Notification.json>
- WebKit, "Web Push for Web Apps on iOS and iPadOS": a web app's notifications are managed per web app in
  iOS Settings > Notifications, like any other app: <https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/>
  (the post says nothing of sound, silent or vibration).

Not shown by any of these sources: whether `silent` mutes a push on an installed iPhone app. The settings
therefore do not offer *Silent* on iPhone; they say where the sound is set. A real-device check can lift this.

## The pictures

`render.mjs` renders the real `app.css` and theme over the Notifications markup (`node
docs/design/notify-settings/render.mjs`; set `CHROME_BIN` to a no-sandbox wrapper inside a task).

| | 390 px dark | 390 px light | 1280 px dark | 1280 px light |
|---|---|---|---|---|
| Android | ![](android-390-dark.png) | ![](android-390-light.png) | ![](android-1280-dark.png) | ![](android-1280-light.png) |
| iPhone | ![](iphone-390-dark.png) | ![](iphone-390-light.png) | ![](iphone-1280-dark.png) | ![](iphone-1280-light.png) |

- Each switch is on or off as today. When on, and the device can do it, a *With sound / Silent* choice
  sits under it: sound, silent, off.
- *Reminders* is its own row, so a lead's reminder can be silent while a chat's need is loud.
- One plain line under the rows says what the device cannot do (Android: no vibration-only; iPhone: where
  the sound is set). No control that does nothing.
- *Reminder timing* shows the lead-set numbers, the same for every device.

## Plan (after the owner agrees)

Reminder timing (one owner for the values):
- `crates/wsx-core/src/model/workspace.rs` `TaskConfig`: `owner_remind_first_hours` 4,
  `owner_remind_every_hours` 24 (0 turns reminders off). These defaults are the only copy.
- `crates/wsx-core/src/config/project.rs`: keys `tasks.ownerRemindFirstHours`, `tasks.ownerRemindEveryHours`,
  read and range-checked like `dropIdleHours`; a lead edits `wsx.config.yml` (there is no `wsx config set`
  command in this tree; the keys are read at each sweep, as `dropIdleHours` is).
- `crates/wsx-core/src/task/stall.rs`: `OWNER_FIRST`/`OWNER_REPEAT` go; `owner_wait` takes the two durations
  from the config its caller loads (`crates/wsx/src/task/repo.rs` sweep, ~1535).
- Tag replacement: today a reminder is a level-`warn` post whose push tag is
  `wsx-<site>-alert-<project>-<reply id>` (`crates/wsx-web/src/tasks.rs` ~1640), unique per post, so reminders
  pile up. The reminder's event name becomes `#<task> waits on you` (`repo.rs` `remind_owner`, one helper
  in `stall.rs` builds and parses it); the alert's tag for such an event is `wsx-<site>-remind-<project>-<task>`.
  The same task's next reminder replaces the last one on the phone.

Sound (per device, beside `Choices`):
- `crates/wsx-web/src/push.rs`: `Switch` gains `Reminders`; `Choices` gains `reminders` and a `quiet` set
  (which switches are silent). `#597` also edits this file: build after it lands, read its `Choices`.
- Payload gets `"silent": true` for a quiet switch; `events.rs` and `tasks.rs` fill it through `deliver`
  (the one place that already holds the device's choices), not at each call.
- `crates/wsx-web/web/sw.js`: `silent: data.silent === true`; no `vibrate` is sent (no phone obeys it).
- `crates/wsx-web/web/settings.js`: the row's sound choice; hidden on iPhone with the one-line note. The device
  kind is read from the page (`navigator.userAgent`/standalone), as the existing iPhone hint is.
- `api/push` `GET`/`POST` carry `choices.reminders` and `choices.quiet`.
- Docs: `docs/web-client.md` "Notifications", `docs/tasks.md` (Stalls, Config).

Tests: unit tests for the config read and defaults (`project.rs`), the reminder tag (`tasks.rs`), the payload's
`silent` field (`push.rs`/`events.rs`); a web-client test for the settings; then real captures of the built screen.

## Questions for the owner

1. Is *Reminders* its own row (as drawn), or does it stay inside *A chat needs me*?
2. Reminder timing: show only (a lead changes it in `wsx.config.yml`, as drawn), or editable on this page
   for every device? Editing needs a write call from the web server into the config file.
3. iPhone: the page cannot promise *Silent* works there (unverified). OK to show only the "set it in iOS
   Settings" line until a real-device check says otherwise?
4. "Vibration only" is not possible on any current phone (above). OK to drop it, leaving sound / silent / off?
