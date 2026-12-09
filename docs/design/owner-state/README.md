# Owner state: one model for To check, For you and threads

Steps 1-4 are built (owner wsx 7153, with the decisions at the end); step 5 is #620's. The rules as built are in [tasks.md](../../tasks.md) "Status", "Asks" and "Words"; the fault table and the inventory describe the code before the build. Owner wsx 7143. Holds the decisions 7125, 7130, 6638, 6639 and 6685. Every state, writer and screen today: [inventory.md](inventory.md).

**The stored files stay. The faults are in the reading: the same fact is worked out two or three times, differently.** wsx-core gets one list of asks, and every screen reads it.

## The model

```mermaid
stateDiagram-v2
  state "In progress" as P
  state "Your turn" as Y
  state "Stopped" as S
  state "Live" as L
  [*] --> P
  P --> Y : an ask opens
  Y --> P : you answer, task still open
  P --> S : lead tried and it is still stopped
  S --> P : Try again
  S --> Y : lead asks you
  P --> L : lands
  Y --> L : lands, nothing left open
  L --> Y : a To check item or approval is open
  S --> [*] : Close
  Y --> [*] : closed
  P --> [*] : closed
```

An **ask** is one of five things, and each says what the owner does:

| Ask | Comes from (stored) | Thread | Action |
|---|---|---|---|
| question | chat log `Reply{asks}` | the task's, else the message's | choices, Reply, Dismiss |
| land | `task.json` ready, nobody else holding it | the task's | Land or Close |
| approval | `approvals.jsonl` pending | the task's, else the lead's message that asked | Approve, Deny |
| check | `checks.jsonl` open | the task's | Reply, Fail, Pass |
| fix | `task.json` waiting on `disk`, or a failed sign-in | the task's | the words (free space, sign in); it then goes on by itself |

| Task word | Rule, first match wins | Thread word |
|---|---|---|
| `Your turn` | it has an open ask (also when it waits for another task, or has landed) | `Your turn` |
| `Live` | landed | `Done` |
| (not listed) | closed | `Done` |
| `Stopped` | failed or stopped on a need and the lead has tried, or stopped by request | `Your turn` (decision 1) |
| `In progress` | everything else | `Lead working` |

A thread with no task: `Your turn` with an open ask, `Lead working` while the owner wrote last, else `Done`. **For you** is the threads whose word is `Your turn`; its count is the number of rows. Colour marks only that.

## Old state to new

| Today | New |
|---|---|
| `Stage` `working / needs_you / done / closed` | the four task words |
| `NeedKind`, `TaskNeed`, `YouItem`, `YouSource` | one `Ask {kind, task, thread, words, choices, since}` |
| `ChatCounts.needs`, `.check`, `.asks` | counted from the asks |
| `ThreadState` `Asks / Working / Done` | `Your turn / Lead working / Done`; a task thread follows its task, not who wrote last |
| For you rows of its own (web `foryou.js`, TUI `you_lines`) | Threads list, filtered |
| `failed` waits on the owner at once | held by the lead, then `Stopped` |
| 3rd and later stop of a task goes to the owner | every stop goes to the lead first |
| `plan`, interrupted | held by the lead (`In progress`) |
| stopped by request | `Stopped` at once: someone chose it |
| usage limit counted as your turn | `In progress`; a failed sign-in and a full disk are the `fix` ask |
| `stuck` (only one task's sheet knows it, `server:638`) | `In progress` in lists until its lead stops it or asks |
| work by hand | `In progress`, as today |
| held, land stopped, review not passed | the land ask, words from `ReadyAsk` |
| `WaitOn::Asks` | merged into `WaitOn::Owner` (`ready` tells them apart) |
| `Holder`, status sentences | kept, shown only inside the thread |

## Who holds a stop, and what the owner reads

A stop is a task that cannot go on: blocked, orphan, interrupted, failed, a plan, nothing to land.

```mermaid
flowchart TD
  A[task stops] --> B[lead is woken, holds it]
  B -->|lead sends add| P[In progress]
  B -->|lead asks you| Y[Your turn: the lead's question and choices]
  B -->|lead replies, task still stopped| S[Stopped]
  B -->|no reply for ownerReminder.firstHours| S
  S --> R[you read: why in plain words, what the lead said, Try again, Close]
```

`CHAT_ANSWERS` stays, with a new meaning: past 2 stops the lead's wake says "ask the owner or close". It no longer hands the task to the owner. This is the kaos #9 case: one `blocked` and five orphans in its log, past the cap, shown as `asks you` with no question, choices or button. In this model an ask that does not say what the owner does cannot be built.

`Try again` and `Close` send those words to the chat, as choice buttons do today (`AskActions.send`).

## One owner per fact

| Fact | Stored in | Only writer | Read through |
|---|---|---|---|
| where the work is, `after`, `hold` | `task.json` | task host | `status::waits_on` |
| review verdict, why a turn ended | task `log.jsonl` | task host | `status` |
| check item and verdict | `checks.jsonl` | `checks.rs` | `needs` |
| approval | `approvals.jsonl` | `cmd/approve.rs`, decisions in `repo.rs` | `needs` |
| question, answer, dismiss, thread read | chat log | `chat.rs` | `needs`, `thread` |
| asks, task word, thread word, For you | nowhere (derived) | `needs` | web, TUI, ledger, push, reminder |
| where a row sits in the chat | nowhere (derived) | `thread` | web, TUI |

"The lead has tried" is read from the chat log: a lead reply to that task event after the task entered its state. No new field.

## What was wrong before the build

| # | Fault | Proof |
|---|---|---|
| 1 | A question of a task that waits for another is nobody's turn: not yours, and the lead is not woken | `status.rs:165` sends it to `Holder::Task`; `wakes_its_chat` needs no `after` (`:609`). Ledger: wsx #620 waits on `owner` with 4 choices and `after` #619 |
| 2 | A dismissed or 7-day-old task question leaves the task with the lead, who is not woken, and no reminder fires | `lead_ask` finds none → `Holder::Lead` (`status.rs:136-144`); reminder only for `Holder::Owner` (`stall.rs:68`) |
| 3 | A failed task is your turn at once; the lead never tries | `status.rs:176`; `failed` is not in `wakes_its_chat` |
| 4 | Past 2 stops you get `asks you` with nothing asked | `status.rs:602-640`; kaos #9 log. Its cause is fixed (`9c1b7d33`), the rule is not |
| 5 | A task's approval is not in its thread, which can say `Done` while it waits | `task_needs` skips the task (`needs.rs:303`), approvals make no thread row |
| 6 | A thread says `Done` while its task still runs | `set_states` looks only at who wrote last (`thread.rs:336`) |
| 7 | For you says one number and draws other rows | web counts every check item (`trays.js:49`), draws one row per task (`foryou.js:31`); TUI draws a row per check item and one for the task (`home.rs:1150`) |
| 8 | A lead's task question shows twice in the TUI chat | `wsx/task_chat.rs:1243` adds every open ask; `Attention` filters those already told (`needs.rs:520`) |
| 9 | A bare Fail closes the item and nobody hears: no fix task, no lead turn | `cmd/check.rs:72`. Ledger: c117, c125, c138, c150, c154, c155, c164 |
| 10 | A usage limit counts as your turn, though the host resumes by itself | `needs.rs:54` |
| 11 | Closing a ready task with nothing to land leaves its items open on a closed task | `host.rs:1183`. Intended; under the model it is a `Your turn` thread of a closed task |
| 12 | Rules written twice | rank in `NeedKind::rank` and a closure (`needs.rs:95,345`); placement in `thread.rs:411,502` and again in `bubbles.js:28`, `threads.js:13,59`; state words differ per screen |
| 13 | Dead and wrong colour | `blocked` kind that nothing produces (`task-words.js:164`, `trays.js:47`); `tone` colours `waiting` and `ready` as yours when they may not be (`status.rs:643`) |

Two examples from the task were checked: Land does not pass To check items (`checks::landed` rewrites the commit only), and "under review" with no review is fixed (`d2e28b71`).

## Deleted and merged

- Deleted: For you's own rows and their per-kind count words; the TUI's pinned items block (#620); the web's copy of row placement and thread listing; `blocked`; the rank closure; `ASKS_WITHIN_MS` for task questions (it stays for questions with no task).
- Merged: `Stage` + `NeedKind` + `TaskNeed` + `YouItem` + `ChatCounts` needs → `Ask`; `WaitOn::Asks` → `WaitOn::Owner`.

## Migration

No file is rewritten.

- `task.json`: `waiting.on = "asks"` reads as `owner` (serde alias).
- `checks.jsonl`, `approvals.jsonl`, chat logs: same lines. An approval gets its thread at read time. Past bare fails stay closed.
- A task already failed when this lands has no lead turn: it shows `Stopped` after the reminder hours, by the same rule.
- The ledger keeps the field `for_you`, now holding asks.

## Build steps

Tests sit at the feature's owner (AGENTS.md "Test placement").

| Step | Change | Decided by |
|---|---|---|
| 1 | No ask hidden, no stop with nobody (faults 1-4, 10) | `wsx-core/tests/task_needs.rs`: one fixture each for parked with a question, dismissed question, failed (lead, then `Stopped`), six orphans (never a row that does not say what to do), usage limit |
| 2 | One `Ask` list; approvals in their thread (5, 7, 8) | `task_for_you.rs`: per chat, count = rows = `Your turn` threads |
| 3 | Task and thread words from core; `WaitOn` merge; colour (6, 13) | core table test over `TaskState` × `WaitOn` × open ask; old `asks` record reads; design lint |
| 4 | Web stops placing rows itself (12) | `chat_threads.rs`: the server's rows carry need, ask and check; the JS copies are gone |
| 5 | For you as the Threads filter, screens from #620 | captures at 390 and 1280 px, TUI 80 and 160 columns: the owner looks |

Fault 9 goes in step 1 if decision 2 is yes.

## What changes in #619 and #620

| Plan | Keep | Change |
|---|---|---|
| #619 Reply opens the thread | all of option A | approvals need a thread root too; the bar's state comes from core, not from who wrote last |
| #620 chat reads like a chat | For you as a filter, four words, one colour, thread for an approval | "waiting on another task" is `In progress` only with no open ask; a stuck task is not `Stopped` in a list; landed with open items is `Your turn`; keep Approve and Deny only in the thread (7125, 6638: never two places); build after steps 1-2, or its screens count the wrong things |

## Decisions (owner wsx 7153)

1. A `Stopped` task is in For you, with the colour.
2. A bare Fail wakes the lead.
3. A stop the lead does not answer within `tasks.ownerReminder.firstHours` shows as `Stopped`.
4. `Live` is per repository: deployed where the project has `tasks.deploy.command`, else landed. Lists read it from the deploy record (`deploys.jsonl`, field `live`).

## What the build does differently

| Proposed | Built | Why |
|---|---|---|
| a dismissed question wakes the lead again | the task is `Stopped` for the owner | the lead had its try; no new way to wake a chat |
| `ChatCounts` needs, check and asks are replaced | kept, counted from the asks, plus `turns` (the For you rows) | the TUI marks and Home show them |
| the web drops its copies of placement and thread listing | placement and the Threads list come from the server; the page still folds thread rows out of the main chat (`threadsOf`) | it draws the rows of several reads |
