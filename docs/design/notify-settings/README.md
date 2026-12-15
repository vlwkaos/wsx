# Notification settings: sound and reminder timing

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/notify-settings` names it)._

Status: built (task 601). The behaviour is described in [web-client.md](../../web-client.md)
"Notifications" and [tasks.md](../../tasks.md) "Chat host"; this folder keeps the platform findings
and the pictures the build followed. The lead picked: *Reminders* is its own row, sound / silent / off
per switch, timing shown here and changed by a lead, no vibration-only.

The owner asked (wsx chat, 2026-12-07) to adjust notifications: no sound or vibration only, and the
reminder's timing. Reminders came too often (2026-12-05). The standing rule: no number is fixed, a lead
may change it at any time.

## What a phone does with `silent` and `vibrate`

| | Android Chrome | iPhone, installed Home Screen app |
|---|---|---|
| `silent: true` | supported (Chrome Android 43); no sound, no vibration | `Notification.silent` listed from Safari/iOS 16.6; **effect on an installed app's push not verified** |
| `vibrate: [..]` | **no effect on Android 8 (Oreo) and later**, whatever the Chrome version; the notification channel in Android settings decides | not supported (Safari/iOS: `false`) |
| `tag` replaces a shown notice | yes (Chrome Android 42) | **no**: "can be set, but has no effect" (webkit.org/b/258922), so `sw.js` closes the old one |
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

Mock-ups from before the build (the real styles over hand-written markup).

| | 390 px dark | 390 px light | 1280 px dark | 1280 px light |
|---|---|---|---|---|
| Android | android-390-dark.png | android-390-light.png | android-1280-dark.png | android-1280-light.png |
| iPhone | iphone-390-dark.png | iphone-390-light.png | iphone-1280-dark.png | iphone-1280-light.png |

- Each switch is on or off as today. When on, and the device can do it, a *With sound / Silent* choice
  sits under it: sound, silent, off.
- *Reminders* is its own row, so a lead's reminder can be silent while a chat's need is loud.
- One plain line under the rows says what the device cannot do (Android: no vibration-only; iPhone: where
  the sound is set). No control that does nothing.
- *Reminder timing* showed the lead-set numbers; since #640 it is one number, *Remind me after N hours*, the owner's (docs/design/notifications), and *Reminders* is no longer a switch.
