# Notifications that fit the thread model (#640)

Status: built (wsx 7537); [As built](#as-built) lists what differs from the plan. The plan's mockups: [dark](settings-390-dark.png), [light](settings-390-light.png), [dark, 0 = off](settings-390-dark-off.png), [light, 0 = off](settings-390-light-off.png) (made by `mock.py` from the real `app.css` and theme tokens, 390 px).

The rule in one line: **a push is one thread, or the main chat. Title `<chat> · <thread>`, body the line, a tap opens that place.** The Threads list is the notification center ([chat-places.md](chat-places.md), owner 7426); a push is only its knock at the door.

## Today

| Push | Source | Title / body | `url` | Switch |
|---|---|---|---|---|
| Merged "items need you" | `flush_needs` (`tasks.rs:1775`): a task waits on the owner, an approval, To check items, a chat asks on its own, a digest | `<n> items need you: <projects>`, one body line per item | one item: its thread; one project: `#/p/<project>`; else `#/` (`tasks.rs:1863-1866`) | A chat needs me |
| Post with a level, answer to the owner | `Alert` via `flush_alerts` (`tasks.rs:1764`) | `<chat> · <thread>` over the first line | its thread, or `#/c/<chat>` | A chat needs me |
| Reminder | `Alert.reminder` | `<project>: waits on you` over `... waits on you for <time>: <reason>` | its thread | Reminders |
| Agent session | `events.rs:395-440` | one: `<project> › <branch>`; several: `3 agents need input: a, b, c` | one: `session_id` → `#/s/<id>/chat`; several: `#/sessions` | An agent needs me |

Private chats push `#/p/<project>` and no name (`tasks.rs:1611-1614`).

## Why it no longer fits

- A merged push names no thread, yet the owner works in threads. Its three fallbacks (`#/p/<project>`, `#/`, the project) are routes the page replaces on arrival: `App` turns `#/p/<id>` into the project's main chat (`main.js:134-141`), or Home when the project has none. So "3 items need you" opens a chat that may hold none of them, and a private chat's push opens the project's main chat, not the private chat.
- `Open.count` and `Key::Checks` exist only to fold To check items into one line (`tasks.rs:1900-1920`). A To check item is a row of a thread; the thread is the item.
- Two notice shapes (merged text, and `Alert`) say one thing twice. `Key::Wrote` already carries title-less text, url and `also`: it is an `Alert` that was never named so.
- Reminders are a switch, a separate tag, `replace`, `renotify` and a settings block: a reminder is a push about a thread that still waits. The number below is its whole setting.

## What changes

| Now | After |
|---|---|
| `Open`, `Key`, `flush_needs` merging, `notice_body`, `names`/`several` | one `Alert` for every push; `wrote` and `attention` build `Alert`s; no merge text |
| `Open.count`, `Key::Checks`, the `2 to check` line | gone: a task with To check items waits on the owner, so its own push covers it (to confirm at build: `counts.needs` counts it) |
| `merge_seconds` merges several items | the window stays as a per-push delay: an item answered inside it is no news (same code that drops answered items today) |
| Agent pushes: merged `3 agents need input`, `#/sessions` | one push per session, tag `wsx-<site>-agent-<session>`, url `#/s/<id>/chat` |
| Switch "Reminders" | removed: reminders ride "A chat needs me"; the number turns them off |
| Private chat url `#/p/<project>` | `#/c/<private chat>`; the title says `Private chat`, the body no words, as today. The chat id stays out of the title and body. (Open point: the id in the encrypted payload, see below) |
| `#/p/<project>` routes of pushes | none sent; the route stays for old links and bookmarks |

What stays: `badge` (what needs the owner), presence (no push where the page shows the place: `showing`), `silent`, mute, `service_origins`, tags that replace the last notice of the same thread.

Open point on private chats: the push is encrypted end to end to the device, so the chat's id in `url` is not read by the push service. The old rule avoided it anyway. Recommendation: send the real url (the owner's rule: a tap opens that place); title and body stay words-free. Say if you want the old hiding instead.

## Deleted

| What | Proof it is dead |
|---|---|
| `OldTopic`, `ChoicesRead`, `Subscription::migrate`, `topics` (`push.rs:31`, `50-78`, `117`, `134-143`) | the one `push.json` on this Mac (1 device) has keys `choices, device_id, endpoint, keys, muted`; no `topics`; `choices` already has `manager, agents, reminders, silent`. Checked by key names only, no endpoint or key read. An unknown key in a body is already ignored (`Choices` has no `deny_unknown_fields`) |
| `choices.reminders` | the switch goes; a stored `reminders` key is ignored the same way |
| `Open.count`, `Key::Checks`, `Key::Wrote`/`Open` split, the merged text | above |
| `events.rs` merged-agents text, `counted`, `list` | one push per session |
| `ReminderTiming`'s read-only facts, `GET api/push/reminders`'s per-project list | one number (below) |

## 1. The reminder number

"Remind me after [ N ] hours." Repeats every N hours while the thread still waits. 0 turns reminders off. One number input, saved when it changes (blur or Enter), the same on every device.

**Per owner, not per project (recommended).**
- Settings is the owner's page, not a project's; the page has no project in hand, and the old block had to group projects by equal value to cope.
- A project's `wsx.config.yml` is the repository's, usually committed. A phone should not write to it. The owner config `~/.config/wsx/wsx.config.yml` is already the owner's place, and `load_task_config` already falls back to it for `workflow` and `chats.standIns` (`config/project.rs:498-509`). `ownerReminder` gets the same fallback.
- A project that names its own `tasks.ownerReminder` still wins, as with the workflow (none sets it in this repo). The page does not show that case; docs say so.

Write path: a `set_owner_reminder(hours)` beside `set_workflow_prompt` (`config/workflow.rs`): the same in-place edit of the owner file (comments stay), `parse_yaml` on the result before the atomic write, refusal with "nothing was written" when the block is not in a shape it can change. N in `1..=720` (`OwnerReminderConfig::MAX_HOURS`, the same bound as `config/project.rs:690`) writes `ownerReminder: { enabled: true, firstHours: N, everyHours: N }`; 0 writes `{ enabled: false }`. The page reads `first_hours` (0 when disabled). API: `GET api/push/reminders` → `{hours}`, `PUT api/push/reminders {hours}` (needs `push` and `task_act`, since it writes the owner's file).

One coupling to know: `firstHours` also decides when a stalled task with no reply from its lead turns `Stopped` (`task/status.rs:235`), so the number changes that wait too, and 0 leaves it at its last value. Today's defaults are 4 and 24; saving 4 once also makes the repeat 4 hours.

## 2. Pushes, one by one

| Event | Title | Body | Tap opens | Tag (replaces) |
|---|---|---|---|---|
| A task waits on the owner, an approval is new | `<chat> · <thread>` | the row's line (`#4: pick a layout`, `Approve land #5`) | `#/c/<chat>/thread/task-<n>` | per thread |
| The lead asks on its own | `<chat>` or `<chat> · <thread>` | the question's first line | that thread or `#/c/<chat>` | per reply |
| The lead answers the owner (no page shows it) | same | first line of the answer | that thread or `#/c/<chat>` | per reply |
| A post with a level, a digest | same | first line | the post's thread or chat | per reply |
| A thread still waits after N hours | same | `waits on you for <time>: <reason>` | its thread | per thread, `replace` |
| An agent session needs input or failed | `<project> › <branch>` | the question or the error | `#/s/<id>/chat` | per session |

Verified at build by crate tests: which events push and with which `url`; and a test (`.mjs`, run by `tests/interact.rs` like `back.test.mjs`) that every url a push can carry parses to a real route (`parseRoute` of `store.js`: `chat` with `sheet: "thread"`, or `session`), never the `home` fallthrough.

## 3. A tap does not open its place: the cause

`sw.js:77-90`, the only handler for every kind of push:

```js
const target = session ? `${scope}#/s/${session}/chat` : url?.startsWith("#/") ? `${scope}${url}` : scope;
... matchAll({ type: "window", includeUncontrolled: true }) ...
return open ? open.navigate(target).then((client) => client?.focus()) : self.clients.openWindow(target);
```

What I proved (no device here):

| Question | Result | Source |
|---|---|---|
| Does each `url` name a real route? | Chat and thread urls do: `#/c/main/thread/task-5` → `{screen:"chat", sheet:"thread", item:"task-5"}`; `#/s/3/chat` → session. `#/p/1` → `project`, which the page then replaces by the main chat or Home. | `node` over `store.js` `parseRoute` with the test loader of `back.test.mjs` (run in this task; the table of urls above) |
| Which pushes send a url that lands in the wrong place? | merged ones (`#/p/<project>`, `#/`, `#/sessions`) and every private chat's (`#/p/<project>` → main chat) | `tasks.rs:1611-1614`, `1863-1866`; `events.rs:395-396`; `main.js:134-141` |
| Is there a fallback when `navigate` fails? | No. One promise chain; a rejection rejects `waitUntil`, and nothing opens. | `sw.js:84-86` |
| Can `navigate` fail on a window it picked? | Yes, by the Service Workers spec (`WindowClient.navigate`): it rejects with a `TypeError` when the client is not controlled by this worker. `includeUncontrolled: true` (`sw.js:84`) is what lets such a window be picked: a page opened before the worker claimed it, or after a forced reload. | spec text, not run here |
| Does it work in an installed iOS Home Screen app? | Reported unreliable (the app stays where it was, or `focus()` is refused outside a user gesture). Not verified here: needs the owner's phone. | reports named in the task; marked for a device check |

So the cause is one design choice with no fallback: the tap relies on `WindowClient.navigate()` to carry a hash route into a running page, which is the call that fails for uncontrolled windows and is the least reliable one on iOS; when it fails nothing else is tried. The merged and private urls add a second, separate fault (wrong place when the tap does open).

```mermaid
flowchart LR
  tap[notificationclick] --> find{window of this scope?}
  find -- yes --> post["postMessage({open: hash}), focus()"] --> page["page sets location.hash"] --> route[parseRoute: the thread]
  find -- no --> open["openWindow(scope + hash)"] --> route
```

Fix, in that one place for every kind of push: `notificationclick` posts `{open: "#/..."}` to the open window and focuses it (`focus` failure ignored), and calls `openWindow(scope + hash)` only when no window exists; `main.js` listens for the message and sets `location.hash` (only a value starting with `#/`; history entry as a link tap makes, so Back works as `stackUnder` already treats outside entries). The same handler ends the `navigate` chain: no other call site. If a cold start on iOS drops the hash of `openWindow`, a second step is a note the worker keeps for the page's first load; that is built only if the device check shows it, not before.

Proof at build: a `.mjs` test with a fake `self` (a window whose `navigate` rejects → the message is posted, nothing is lost; no window → `openWindow` with scope + hash; `session_id` and `url` both handled); the page's message handler sets the hash. A real phone check stays with the owner.

**Follow-up (the owner's iPhone, after the fix above).** The tap still opened only the app: an installed iOS app is suspended when the tap arrives, so the message to its window is lost, and `openWindow` opens the start URL without the hash. The worker now keeps the tapped `{hash, at}` in its cache (`sw.js` `remember`) and the page asks for it on start, on becoming visible and on focus (`askPlace`); the worker answers once, within 30 s (`take`). The message stays as the fast path. Each reply push's `url` also names its message (`#/c/<chat>/thread/reply-<id>`), and `ThreadPage` scrolls to that row and marks it. Not verified on a phone.

**Second follow-up (still the owner's iPhone, 12-14).** Two failures the tests had not modelled. A page that asked for the place while the worker was still writing it got none, and the message that carried the place was lost to the suspended page, so nothing asked again; and the thread's aim at its row ran before the sheet's dialog opened, where `scrollIntoView` does nothing, and was then spent. Now the kept place is the only way a place reaches the page (the worker sends `{tapped: true}` to a live window, which asks), keeping and taking go through one queue in the worker, and the thread aims once its log has a height (`push-tap.test.mjs`, `thread-aim.test.mjs`). The `postMessage({open})` of the diagram above is gone. `trace_taps` logs each step of a tap when a phone still disagrees (docs/web-client.md "Notifications").

## Questions for the owner

1. Drop the "Reminders" switch (the number covers it)? Recommended: yes.
2. Drop the "N to check" push (a task's own push covers it)? Recommended: yes, after the build confirms `counts.needs` includes tasks with To check items.
3. Reminder number per owner (owner config), as above? Recommended: yes.
4. Private chat: real url (recommended) or none?

## As built

Built as planned, with these differences:

- **To check stays a push, as one push per task thread** (`Key::Checks(task)`, body the item's check text or `<n> to check`, tag `wsx-<site>-check-<project>-<task>`). The plan dropped it on the condition that `counts.needs` covers tasks with To check items; it does not (the badge counts what asks, not To check items, `tasks.rs` `watch_overview`), so dropping it would lose news. `Open.count` and the folded `2 to check` line of a project are gone.
- **Private chats** push the real `#/c/<chat>` url (question 4); title `A private chat needs you`, no body.
- **A stored `silent: ["reminders"]`** reads as `manager` (`#[serde(alias)]`): one attribute, so an old file or open page cannot make `push.json` unreadable and drop every device.
- The reminder row needs `task_view` and `task_act` (it writes the owner's file); the number is written to the owner config and a project's own `tasks.ownerReminder` still wins.
- Captures of the built page: [dark](built-390-dark.png), [light](built-390-light.png), [dark, 0](built-390-dark-off.png), [light, 0](built-390-light-off.png), from `capture.py`. The headless browser looks like an iPad to the page, so the Sound rows of the mockups are replaced by the iOS note there.
- **Tap in a real browser** (`tap.mjs`, run by `capture.py`): a real service worker shows a notification and runs its own `notificationclick` handler; an open page on Settings ends at `#/c/wsx/thread/task-4`, `#/c/wsx` and `#/s/12/chat`, with no second window. Chrome cannot click a notification from a script, so the event is dispatched in the worker with `waitUntil` collecting the handler's promise. With no window open, a new page loaded at `scope + hash` boots into `#/c/wsx/thread/task-4` and `#/s/12/chat` with the app rendered (what `openWindow` loads; Chrome refuses a script's own `openWindow` without a user gesture, so the call itself is covered by `push-tap.test.mjs`). Not covered: the iPhone Home Screen app itself.
