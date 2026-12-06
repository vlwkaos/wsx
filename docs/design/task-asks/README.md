# Task asks: one row in the chat, everything else in the task's thread

Design of task 602 (owner, wsx chat, 2026-12-07). Builds on the threads of #589. Nothing is built; this is for the owner to agree to or change.

| Part | Measured before any build (14 days of the `wsx` chat, `audit.py`) | Result |
|---|---|---|
| Task lines that need nothing | 181 task status lines over 35 tasks | **151 (83%)** ask nothing of the owner |
| The same ask in two places | tasks that reached the owner | **14 of 17** by two or more paths (4 by three) |
| Retold by the lead | 30 lines that ask, a lead reply names the task within 60 min | **27 of 30** (25 of 30 within 30 min) |
| To check next to a retelling | 8 tasks with To check items | **6 of 8** also had a lead reply that asks, pings or shows a picture |

## Audit: every path by which a task reaches the owner

| # | Path | Code owner | In 14 days |
|---|---|---|---|
| 1 | A task waits on the owner (`waits_on.kind = owner`/`asks`/`plan`: a blocked question, a plan stop, a mockup turn that stops) as a status line | `task::status` `waits_on`, `wakes_its_chat`; `chat_host` event lines | 30 lines, 25 stops (a task and an hour) |
| 2 | The lead retells it in a chat reply, often with `![..](task/<n>/<path>)` and a table | lead instructions, `task/instructions.rs` (lines "show an open task's picture in chat", "first question"); `ChatEvent::Reply { asks }` | 172 lead replies: 26 ask, 13 carry a task picture, 34 carry a table |
| 3 | A pushed need: "#N waits on you for 4 h 0 min" as a chat reply (`post`) | `ChatEvent::Reply { post }` | 43 posts, 39 of them these reminders |
| 4 | To check items after a land: pass / fail / reply | `task::checks` `CheckItem`, `checks.jsonl`; web `CheckingRow`, bubble `check-<id>`; TUI `Item::Check` | 19 items over 8 tasks, 18 with pictures; 12 passed, 6 replied, 1 failed |
| 5 | Approvals (deploy, release, push) | `approvals.jsonl`; `YouSource::Approval` | 0 requests in the window |
| 6 | Task event lines (`#N waiting`, `ready`, `landed`...) | `chat_host` shorts, `thread::fold_tasks` (one row per task since #589) | 181 lines: waiting 95, ready 53, landed 23, closed 6, failed 3 |
| 7 | For you list and its pill | `task::needs` `Attention`, `YouItem` (kinds `waiting` `failed` `land` `approval` `ask` `check`); web `foryou.js` with two row kinds `NeedRow`, `CheckingRow`; TUI `task_chat.rs` | one item per need |
| 8 | Push | `needs::pushes`, the `wakes` mark of an event line | same needs as 1 |

`audit.py` is a proxy: a need is an event line whose full text says the task waits on `owner`, `asks`, `plan` or `you`, or carries "Question for the owner"; "retold" is a lead reply that names `#N` (or `task/N/`) within the gap. Nobody read each reply. Approvals show 0: the last request in `approvals.jsonl` is older than 14 days.

What the owner sees is one fact in up to four shapes: a state line, the lead's reply, a pushed reminder, a For you row (and for a landed task, a To check bubble). They differ in wording ("waits on you", "asks you", "to check"), in where the answer goes (the chat box, a button, a sheet) and in what shows (pictures only in the lead's reply or a To check sheet).

## Proposal: one kind of item, one row, one thread

`YouItem` (`task::needs`) already is one item with a `kind`. The proposal makes it the only thing the owner meets, in the chat, the thread and For you. A question with options, a picture review, a To check and an approval are its **variants**, not flows:

| Variant | Raised by | The owner answers with | Source it is derived from (nothing new stored) |
|---|---|---|---|
| question | a task stop that asks (`blocked`, a done summary that asks, a plan stop) | an option, or words | `record.waiting` Owner/Asks and the stop's summary |
| look | a mockup turn that stops: the pictures are the ask | pass / fail / reply, or an option | the same stop, its pictures |
| check | a landed task's `human_verify` | pass / fail / reply per item | `checks.jsonl` |
| approval | `wsx task approve` request | approve / deny | `approvals.jsonl` |

```mermaid
stateDiagram-v2
    [*] --> Quiet: the task starts
    Quiet --> Open: a stop, a To check, an approval asks the owner
    Open --> Open: it asks again: the row moves to the chat's end
    Open --> Quiet: answered, passed or failed, approved, or the task closes
    Quiet --> [*]: landed or closed
```

**Chat.** One row per task. A task that needs nothing is **quiet**: its title and its state word (`wsx_core::task::status`), in the place where it began, updated in place, never a new line. A task that needs the owner is a **needs you** row: its first line is what to do and for which task (`#598: pick 4 layout choices`, `#601: look at the settings mockups`, `#483: approve the release`), its second the task's title, `asks you` and the age. It moves to the chat's end when it asks again and turns quiet when answered. Tap opens the thread. This is `thread::fold_tasks` plus the open-ask move that `thread::place` already does; the row's words are the change.

**Thread** (the task's thread, opened as #589 opens a thread: beside the chat when wide, over it on a phone). The ask whole: the stop's words, its pictures, its options as buttons, each To check item with its pictures and Pass / Fail / Reply, an approval's buttons, and one box to answer in. The lead may add one line (its pick) as a thread reply. An option button sends its words as a thread reply (sugar for typing); it is read from a list in the ask, and an ask with no list has no buttons.

**The lead's chat reply points to the row.** "Two tasks need you, #598 and #601. My pick is in the thread of #598." It does not retell the question, paste the pictures or copy the table. The instructions say so; the pictures a worker made are shown by the thread from the stop's summary and `captures`, so the lead no longer has to paste them to be seen.

**For you.** One row per task that needs the owner, the same words as the chat row, a tap opens the thread. One row kind, not `NeedRow` and `CheckingRow`. Buttons are in the thread only.

**Push.** Its words are the row's first line; a tap opens the thread. A reminder that a task still waits is the row's age, not a new chat reply.

### What is deleted, and what is not stored

| Deleted | Why |
|---|---|
| The per-change task status lines in the chat (151 of 181 needed nothing) | the quiet row shows the state |
| The `post` chat reply for a task need (39 of 43 posts): "waits on you for 4 h 0 min" | the row shows the age; the push stays |
| The lead's retelling of a task ask (27 of 30), its picture pasting and its table | the thread holds them; `instructions.rs` loses the "show a task's picture in chat" rule and gains one sentence: point to the row |
| The bubble `check-<id>` in the chat and `check_key` as a separate root | a To check item is in its task's thread |
| `CheckingRow` beside `NeedRow` in For you; `Item::Check`, `Item::Ask`, `Item::Approval` as three TUI renderings | one row kind; the variant picks the buttons in the thread |
| The wording variants "waits on you", "asks you", "to check", "needs input" for one thing | one wording from `wsx_core::task::status` |

**Not stored anew:** no field, no file, no record. The row, the thread and the options are read from what the log, `waiting`, `checks.jsonl` and `approvals.jsonl` already hold. The ask's thread key is the task's key; a thread is still only a view (#589).

### Files, named for the plan after agreement

| File | Change |
|---|---|
| `crates/wsx-core/src/task/thread.rs` | the task row is the thread root of a task's ask, items and replies; `check_key` goes; a quiet row keeps its place |
| `crates/wsx-core/src/task/status.rs` | the ask line (what to do): one function, with the state words; `wakes_its_chat` stays |
| `crates/wsx-core/src/task/checks.rs` | items read as a task's thread entries; no format change |
| `crates/wsx-core/src/task/needs.rs` | `YouItem.label` becomes the ask line for every kind |
| `crates/wsx-core/src/task/chat.rs`, `chat_host.rs` | no `post` reply for a task need; fewer event lines |
| `crates/wsx-web/web/bubbles.js`, `tasks.js`, `foryou.js`, `app.css` | the task row (quiet / needs you), the thread's ask with pictures, options, item buttons; one For you row |
| `crates/wsx/src/ui/task_chat.rs` | the same rows and thread; `1`-`4` pick an option, `p` `f` `r` on a To check item, `o` opens a picture (names only; the TUI draws no picture) |
| `crates/wsx/src/task/instructions.rs` | the lead points to the row and does not retell |
| `docs/tasks.md`, `docs/web-client-tasks.md` | the model, in the owner's words |

## Mockups

Made with the web client's own components and `app.css` (`mock.js`, new rules only in `mock.css`) and the TUI as text (`tui-frames.mjs`); `node docs/design/task-asks/render.mjs` redraws them and lints the web ones (0 errors).

| | 390 px dark | 390 px light | 1280 px dark | 1280 px light |
|---|---|---|---|---|
| Chat: a quiet row, two needs-you rows | ![](chat-390-dark.png) | ![](chat-390-light.png) | ![](chat-1280-dark.png) | ![](chat-1280-light.png) |
| Thread of #598: question, pictures, options | ![](thread-390-dark.png) | ![](thread-390-light.png) | ![](thread-1280-dark.png) | ![](thread-1280-light.png) |
| Thread of #601: look at pictures, pass / fail / reply | ![](check-390-dark.png) | ![](check-390-light.png) | ![](check-1280-dark.png) | ![](check-1280-light.png) |
| For you | ![](foryou-390-dark.png) | ![](foryou-390-light.png) | ![](foryou-1280-dark.png) | ![](foryou-1280-light.png) |

| TUI | 80 columns | 160 columns |
|---|---|---|
| Chat | ![](tui-chat-80.png) | ![](tui-chat-160.png) |
| Thread of #598 | ![](tui-thread-80.png) | ![](tui-thread-160.png) |
| Thread of #601 | ![](tui-look-80.png) | ![](tui-look-160.png) |
| For you | ![](tui-for-you-80.png) | ![](tui-for-you-160.png) |

## How it is checked

- **Replay decides.** The built rule runs on the same 14 days (`wsx-core` example, as `chat_threads` does for #589) and prints: task status lines drawn as their own line, tasks that reach the owner in two or more places, lead replies that retell a need. Pass when: status lines for tasks that need nothing 151 → 0 (a quiet row updates in place); tasks in two or more places 14 of 17 → 0; lead replies that retell a task ask 27 → 0 in the chat (they sit in the thread).
- An integration test on one log fixture (a question with pictures, a To check, an approval, a quiet task): one chat row per task; the open one last; the thread holds the rest.
- The TUI test of `task_chat.rs` opens a needs-you row and answers an option.
- Built captures replace these mockups when built, at the same sizes.

## Decisions for the owner

1. **Quiet rows stay.** A task that needs nothing keeps one muted row in place (state shown, no line per change). Alternative: no row at all until it needs you. Recommended: keep the row, so a running task is still visible.
2. **Option buttons** are read from a list in the ask and send their words as a reply. Alternative: no buttons, only the box. Recommended: buttons; they cost nothing stored.
3. **Pass / Fail / Reply only in the thread**, not in For you. Recommended: fewer places to answer.
