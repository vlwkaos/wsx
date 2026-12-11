# What waits on you: two places, one list (#634)

Design and drawings for the owner's look; nothing is built. `built/*-today-*` are real screens and presses,
`built/*-new-*` are drawings over them (web 390 px, TUI 80 columns). Redraw:
`python3 -B docs/design/approve-feedback/capture.py`. ref: owner 7345-7348, 7389, 7394, 7397, 7416-7422.

## How the screens relate

```mermaid
flowchart LR
  M["Main chat: you and the lead"] -- "marker on the bubble that asks" --> T["Thread: everything of one subject"]
  K["a task"] -- "is one thread, with a state" --> T
  L["Threads: the one list<br/>filter 'your turn' = For you"] -- "tap" --> T
```

Gone: the Tasks list and its pill, the task page, the To check sheet. Buttons are only in a thread.

## What goes wrong today

| Report | Cause |
|---|---|
| "Your turn" under a reply, Approve elsewhere (7389) | a main chat approval has a tag and a thread bar; the tag opens the Threads list (`showNeed`), the thread holds a second copy of the ask |
| Approve, Deny, Land leave nothing (7348) | a decided ask is in no list, and `task-api.js` drops the notice for approve, deny and land |
| Reply on a To check item closes the thread (7397) | `CheckRow` runs `closest("dialog")?.close()`; in a thread that dialog is the thread (`f-today`, `f-new`) |
| Threads and Tasks are nearly the same (7416) | two lists and two pages over one subject: a task is in Tasks while it runs, in Threads when it asks |
| A flick stutters (7394) | `flick.mjs`: when the log's height changes mid-flick, `useFollowEnd` writes the flick back (4 writes of -40 px; 0 in the four other cases). Assuming: that is the phone's case; not tried on an iPhone |

## A thread

```mermaid
flowchart TD
  S["a task's thread only: its state<br/>where it stands · what changed · More"] --> B["bubbles in time order: questions, Approve/Deny,<br/>To check items, Land — each leaves its outcome"]
  B --> C["composer: what you type goes to this thread"]
```

The state is the first row of the thread, and scrolls with it. The ask below says only what it asks.

Where the task page's parts go:

| On the task page today | In the thread |
|---|---|
| title, where it stands, what changed | the state on top |
| Land, Close, Approve, Deny | the bubble that asks |
| Answer | gone: type in the thread |
| Take over, Hand back, All passed (2 or more open) | the state on top |
| To check items | their bubbles |
| report, shared files, history, usage | More, under the state |

A task's thread opens for any task, also one older than the chat rows that are read.

## The one list

| State | The task | In the list |
|---|---|---|
| Your turn | asks you | until you answer |
| Stopped | only you can move it on | until you do |
| In progress | runs or waits | while open |
| Live | landed (and deployed) | until you have read it |

A lead's thread with no task is listed as today: your turn, the lead working, or unread. Order: your turn,
stopped, in progress, live. The pill counts the first three. Home's For you and the TUI's For you are this list on
"your turn". The TUI's `T` opens it; `t` (tasks) goes.

## The model

```mermaid
flowchart LR
  S[("stored: approvals, chat log, task, checks<br/>+ asks.jsonl: each press and its outcome")] --> A["wsx-core: one Ask each<br/>thread · buttons · state"]
  K["kind table: one match, no default"] --> A
  A --> D["web and TUI draw it in its thread"]
  A --> N["markers and push open its thread at it"]
  D -- "press(ask, button)" --> S
  D -. "open a thread, reply, back, close" .-> V["one navigation module<br/>a press never calls it"]
```

```mermaid
stateDiagram-v2
  [*] --> Asked
  Asked --> Pressed: press (the button reads …ing)
  Pressed --> Done: outcome stored
  Pressed --> Asked: it could not (why, in the failure colour, over the buttons)
  Asked --> Done: decided another way (said in chat, task closed, dropped)
  Done --> Done: an approved run ends, its exit code
```

- `Ask` is the type wsx-core already has, with a stored thread, its buttons and its state. Nothing else makes one.
- Its thread: the task's, else the thread of the reply that asks. That reply stores the approval's id as it is
  written; the guess by time (`chat::carrier`) goes.
- `asks.jsonl` holds only what no file holds today: that you pressed, and what came of it. One function writes it,
  for the web, the TUI and the CLI. So a button cannot act without leaving its line.

## The kinds

| Kind | Thread | Buttons | While pressed | Stays on the bubble |
|---|---|---|---|---|
| approval | task, or the reply that asked | Deny, Approve | Denying… Approving… | `Approved run: <command> · 22:19`, `… · failed (exit 1)`, `Denied …` |
| question | task, or the reply that asks | its choices, Dismiss | Sending… Dismissing… | `You chose: <words> · 22:19`, `Dismissed · 22:19` |
| stopped | task | Try again, Close it | Sending… | `You chose: Try again · 22:19` |
| land | task | Land or Close | Landing… Closing… | `Landed #1 · 22:19`, `Closed #1 · 22:19`, or why not |
| check | task | Reply, Fail, Pass | buttons off | `Passed · 22:19`, `Failed …`, `Replied …` |
| fix | task | none: free the disk or sign in | | goes when the task goes on |

## Markers

Every marker opens the thread at the asking bubble.

| Marker | Today | After |
|---|---|---|
| `Your turn: <approval>` tag under a reply | Threads list | gone: one bar, `Your turn · <approval>` |
| `Your turn · 1 reply` bar | the thread, with a second copy of the ask | the thread; the ask once |
| main chat task row | the thread | the same |
| `#n` chip | task page | the task's thread |
| list row | the thread | the same |
| push | the thread, or the project's main chat | the thread |
| TUI heading `Your turn: a1` | no ids elsewhere | `Your turn` |

## Scrolling

Only these write `scrollTop`: opening a log (its saved place), Jump to latest and your own send, a tap on a quote
or a find, following the end while you are at it, and the correction that holds your row while content above it
changes. The last two wait until no finger or momentum is on the log (nothing but the page moved it for
`HOLD_QUIET_MS`, 300 ms): the log adds up how far the held row moved and writes that once. A box that only
changes height moves no row, so it writes nothing.

Until the flick stops, a picture that draws above you moves the text by its height. `overflow-anchor` is not used:
Safari on iPhone does not support it ([WebKit 298514](https://bugs.webkit.org/show_bug.cgi?id=298514)).

## Build, and what proves it

| Test | Fails when |
|---|---|
| Rust, over every kind | a kind has no thread, its marker leads elsewhere, or a press stores no pressed and outcome line. A new kind with no table row does not compile |
| Rust, the list | an open task or an unread Live one has no row, or its state word is wrong |
| `.mjs`, over every kind | its thread has no buttons, a press leaves no line, or a press changes the route or closes the dialog |
| `follow.test.mjs` | a flick makes any `scrollTop` write (today: 4), or the held row is not put back after it |
| TUI | `y` in the thread leaves no line under the bubble |

Removed: the Tasks list and its pill, the task page, the To check sheet, the TUI's tasks list and task detail,
`NeedTags`, `showNeed`, the second copy of a main chat approval, `chat::carrier`, the success notices and their
suppression in `task-api.js`, the dialog close in `CheckRow`.
