# Reply and thread: one way to answer a message

Owner wsx 7063: "reply and thread are very confused in this version". Today Reply on a bubble writes a quote that stays in the main chat, while a thread holds task talk and To check answers; the owner cannot tell where a reply goes. This file lists every path a reply takes (read from `thread::place`, `chat::placed`, web `reply.js`, `tasks.js`, `threads.js`, the TUI's `r`) and the one path after. The thread rules are in [../task-threads.md](../task-threads.md).

## Paths today

| # | Where | What the owner does | Written | Where it lands | Where the lead's answer lands |
|---|---|---|---|---|---|
| 1 | Web main chat, any bubble (also an asking one) | double tap → **Reply** → quote chip over the composer (`useReply`, `replyTo`) | `> message <id>` | **main chat**, with a quote line (`place`: "a quote of a main-chat row stays in the main chat") | main chat, with its own quote |
| 2 | Web main chat, a To check bubble | Reply on the item (`CheckRow`) | `> check <id>` | thread `check-<id>`, under the task's row `task-<n>` (`group_checks`) | that thread |
| 3 | Web To check list or task sheet | Reply on an item (`replyFrom`: closes the sheet, puts the chip in the **main** composer) | `> check <id>` | as 2, though the owner wrote in the main chat | that thread |
| 4 | Web For you, an open question | Reply (`NeedRow`) | opens thread `reply-<id>`, the composer in it | thread `reply-<id>` | that thread |
| 5 | Web thread bar | tap | opens the thread | – | – |
| 6 | Web thread composer | write | `> thread <key>` and a quote of the thread's newest lead row (`threadReply`) | that thread | that thread; one turn that answers several places is cut per answered message (`split_reply`) |
| 7 | Web, inside a thread page | double tap on a row | no menu: a row in a thread cannot be replied to | – | – |
| 8 | Web session chat (an agent's session) | double tap → Reply | `> <line>` | the session's own chat, no threads | – |
| 9 | Web main composer, no quote | write | plain text | main chat; answers the newest open question | main chat |
| 10 | TUI, on the selected question or To check item | `r` | `Reply to “…”:` in the message line; `> message <id>` or `> check <id>` | **main chat** (as 1) or the check's thread (as 2) | as 1 or 2 |
| 11 | TUI, on a question | Enter | opens thread `reply-<id>`; `i` writes in it | that thread | that thread |
| 12 | TUI, a plain message | – | nothing: only a question or a To check item can be replied to | – | – |
| 13 | Either, a task's line | answer in the task's thread | `> #<n>: <what to do>` or the thread's `> thread task-<n>` | thread `task-<n>` | that thread |

Why it confuses: Reply is one gesture with three outcomes (1 stays in the main chat, 2 and 3 go to a thread, 4 and 11 open one), and 3 and 10 write in one place and land in another.

## The one path after

```mermaid
flowchart LR
  A[Reply on a message M<br/>web double tap · TUI r] --> B[M's thread opens<br/>M is the root, or the thread M is in]
  B --> C[owner writes in it<br/>> thread key]
  C --> D[lead answers in the thread<br/>to links the message]
  D --> E[main chat: M with its bar<br/>state · count · newest reply]
  F[main composer] --> G[a new main-chat message]
```

- Reply on any message opens that message's thread with the composer in it. Nothing is stored until something is written there. A message in a thread stays there, with no quote line (the root is above it); the host still gives the lead `> message <id>`.
- The main chat shows the root with its bar. The main composer writes a new main message, never a quote.
- A task's thread (`task-<n>`) and its To check answers are as built; Reply on a To check item opens the task's thread (paths 2 and 3 become one, written where it lands).
- The TUI's `r` on a question or a To check item opens its thread with the message line focused (path 10 = 11).

Deleted by it: the quote chip and `reply` state of the manager composer and `replyFrom` in `tasks.js` (`leaveFor` stays: a task's Answer uses it); the TUI's `reply_to`, `Answers` in the message line and its "Reply to “…”:" prompt; the main-chat quote sentence of the row rule in `docs/tasks.md`. Kept: `split_reply` (one lead turn can answer messages of several threads); the quote reader in `place` and `Quote` (old logs hold main-chat quotes, and the lead's own replies quote); `reply.js`'s menu, `QuoteChip` and `Quote` for the session chat (8), which has no threads.

## Pictures (the real build, 390 px; the proposal's screens are the thread page the build already has, with the log the proposal writes)

| Today: Reply on a bubble | Reply puts a quote over the composer | The answer stays in the main chat |
|---|---|---|
| ![menu](reply-pick/today-1-menu.png) | ![quote chip](reply-pick/today-2-reply.png) | ![main chat](reply-pick/today-3-main.png) |

| After: Reply opens the thread, composer in it | What is written there stays there | The main chat afterwards: root and its bar |
|---|---|---|
| ![thread](reply-pick/after-1-thread.png) | ![exchange](reply-pick/after-2-thread.png) | ![main chat](reply-pick/after-3-main.png) |

| TUI today: `r` on a question | TUI after: `r` opens the thread | TUI main chat afterwards |
|---|---|---|
| ![r](reply-pick/tui-today-r.png) | ![thread](reply-pick/tui-after-thread.png) | ![main](reply-pick/tui-after-main.png) |

`CHROME_BIN=<a script adding --no-sandbox> node docs/design/task-threads/reply-pick/render.mjs` (after `cargo build -p wsx -p wsx-daemon`) writes them; `tui.py` paints the terminal's.

## Built (the owner picked A, wsx 7197)

Web: `replyTo` in `tasks.js` opens the thread (`openThread`) of the row's key, or its thread when it is in one, or the task's for a To check item, and `focusThread` focuses its composer; `reply.js`'s menu passes the row's `data-key`. The manager composer has no quote chip and no `reply` state; the thread composer's `reply` is the fixed quote that keeps the lead's answer there (`threadReply`). TUI: `r` calls `reply_in` (opens `reply-<id>` or the item's `task-<n>`, message line focused); `reply_to`, the `reply` field and the "Reply to “…”:" prompt are gone; a To check item's Reply keeps the item as what the thread's next message answers (web `aimed`, TUI `answers_check`, used once), so `> check <id>` is still sent in `task-<n>` and closes it as replied. Core: `place` is unchanged (a thread's `thread` key already places the message and the lead's answer); a quote of a main-chat row with no thread (an older log) still stays in the main chat. Kept as decided: the session chat's quote Reply, the TUI replying only to a question or a To check item. Proof: `a_reply_from_the_main_chat_lands_in_that_messages_thread` in `crates/wsx-core/tests/chat_threads.rs`; the pictures below come from the build.

| Reply menu on a bubble | Reply opened the thread, composer focused | What is written there stays there | The main chat: root and its bar |
|---|---|---|---|
| ![menu](reply-built/built-1-menu.png) | ![thread](reply-built/built-2-thread.png) | ![exchange](reply-built/built-3-thread.png) | ![main chat](reply-built/built-4-main.png) |

| TUI: `r` on a question | TUI main chat afterwards |
|---|---|
| ![thread](reply-built/tui-built-thread.png) | ![main](reply-built/tui-built-main.png) |

`CHROME_BIN=<a script adding --no-sandbox> node docs/design/task-threads/reply-built/render.mjs` (after `cargo build -p wsx -p wsx-daemon`) writes them.
