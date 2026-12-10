# What waits on you: one record, one home, one way to move (#634)

Design and drawings for the owner's look; nothing is built. `built/*-today-*` are real presses (a78c9826),
`built/*-new-*` are drawings over them (web 390 px, TUI 80 columns). Redraw:
`python3 -B docs/design/approve-feedback/capture.py`.

## How the screens relate

```mermaid
flowchart LR
  M["Main chat: you and the lead"] -- "replies under one bubble" --> T["Thread"]
  K["a task"] -- "has one thread: its questions, Land, To check" --> T
  P["▷ Tasks: every open task"] -- "tap" --> S["Task page: where it stands"]
  L["↩ Threads: every thread"] -- "tap" --> T
  L -- "only those on your turn" --> F["For you"]
```

A running task is in Tasks and has a thread. Tasks answers "what is running", the thread is where you talk about
it and answer it. For you is not another place: it is Threads, filtered.

## What goes wrong today

| Report | Cause |
|---|---|
| "Your turn" under a reply, Approve elsewhere (7389) | a main chat approval's buttons are in a thread under the reply (`needs::approval_ask`); the tag opens the Threads list (`showNeed`) |
| Approve, Deny, Land leave nothing (7348) | a decided ask is in no list, and `task-api.js` drops the notice for approve, deny and land |
| Reply on a To check item closes the thread (7397) | `CheckRow` runs `closest("dialog")?.close()`; in a thread that dialog is the thread. The address still says thread (`f-today`; without that call the same press gives `f-new`) |
| A flick stutters (7394) | measured with `flick.mjs`: when the log's height changes mid-flick, `useFollowEnd` writes the flick back (4 writes of -40 px; 0 in the four other cases). Assuming: that is the phone's case; not tried on an iPhone |

They share one shape: each screen works out for itself where an ask is, what its buttons are, and what a press does
to the view.

## The model

```mermaid
flowchart LR
  S[("stored: approvals, chat log, task, checks<br/>+ asks.jsonl: each press and its outcome")] --> A["wsx-core: one Ask each<br/>home · buttons · state"]
  K["kind table: one match, no default"] --> A
  A --> D["web and TUI draw it on its home bubble"]
  A --> N["markers and push link to its home"]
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

- `Ask` is the type wsx-core already has, with a stored home, its buttons and its state. Nothing else makes one.
- Home: the bubble that asks, in the main chat or a thread (#630's stored places). The reply that asks stores the
  approval's id as it is written; the guess by time (`chat::carrier`) goes.
- `asks.jsonl` holds only what no file holds today: that you pressed, and what came of it. One function writes it,
  for the web, the TUI and the CLI. So a button cannot act without leaving its line.

## The kinds

| Kind | Home | Buttons | While pressed | Stays on the bubble |
|---|---|---|---|---|
| approval | the reply that asked; a task's, in its thread | Deny, Approve | Denying… Approving… | `Approved run: <command> · 22:19`, `… · failed (exit 1)`, `Denied …` |
| question | the reply that asks; a task's, in its thread | its choices, Dismiss | Sending… Dismissing… | `You chose: <words> · 22:19`, `Dismissed · 22:19` |
| stopped | the task's thread | Try again, Close it | Sending… | `You chose: Try again · 22:19` |
| land | the task's thread | Land or Close | Landing… Closing… | `Landed #1 · 22:19`, `Closed #1 · 22:19`, or why not |
| check | the task's thread, and the To check sheet | Reply, Fail, Pass | buttons off | `Passed · 22:19`, `Failed …`, `Replied …`; the sheet keeps the row until closed |
| fix | the task's thread | none: free the disk or sign in | | goes when the task goes on |

## Markers

Every marker takes you to the ask's home and marks that bubble.

| Marker | Today | After |
|---|---|---|
| `Your turn: <approval>` tag under a reply | Threads list | gone: the buttons are there |
| `Your turn · 1 reply` bar of a main chat approval | a thread holding the buttons | gone |
| task row in the main chat, thread bar | the thread | the same |
| Threads and For you rows | a thread, also for a main chat ask | the home bubble |
| push for an approval with no task | the project's main chat | the home bubble |
| TUI heading `Your turn: a1` | no ids elsewhere | `Your turn` |

## Scrolling

Only these write `scrollTop`: opening a log (its saved place), Jump to latest and your own send, a tap on a quote
or a find, and following the end while you are at it, no finger or momentum on the log, and something grew. The
correction that holds your row while content changes above, which writes the flick back, goes. The browser holds
the row instead (`overflow-anchor`).

Cost: Safari is not listed as supporting it ([caniuse](https://caniuse.com/css-overflow-anchor),
[WebKit 298514](https://bugs.webkit.org/show_bug.cgi?id=298514)). On an iPhone, a picture that finishes drawing
above where you read moves the text by its height.

## Build, and what proves it

| Test | Fails when |
|---|---|
| Rust, over every kind | a kind has no home row, its marker leads elsewhere, or a press stores no pressed and outcome line. A new kind with no table row does not compile |
| `.mjs`, over every kind | its home bubble has no buttons, a press leaves no line, or a press in a thread changes the route or closes the dialog |
| `follow.test.mjs` | a flick with renders makes any `scrollTop` write (today: 4) |
| TUI | `y` on a main chat approval leaves no line under its bubble |

Removed: `NeedTags`, `showNeed`, the second copy of a main chat approval, `chat::carrier`, the success notices and
their suppression in `task-api.js`, the dialog close in `CheckRow`, the scroll correction.
