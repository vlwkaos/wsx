# A task is a thread; To check is asked after live

Design only (task 580, owner wsx 6325 and 6345). Nothing is built.

| Part | Measured before any build | Result |
|---|---|---|
| To check after live | 24 items of the last 30 landed tasks: 0 answered before their land, 8 between land and live, 16 after | 8 answers would have waited for the deploy; none of the 24 was asked early enough to be answered before its land |
| Task thread | 7 days of the `wsx` chat: rows drawn 216 → 182–189; lead tokens 6.2 → 5.7–6.2 M a day | rows drop; tokens are not proven to drop |

## To check

```mermaid
stateDiagram-v2
  state "open, not asked (captures only)" as Quiet
  state "open, asked (in For you)" as Asked
  state "fix task" as Fix
  state "add to the same task" as Add
  [*] --> Quiet: ready (collect_verify)
  Quiet --> Asked: deploy succeeded and holds its commit
  Quiet --> Asked: held task, preview up
  Quiet --> withdrawn: newer revision or discard
  Asked --> passed: check pass
  Asked --> skipped: check skip, or a reply of x
  Asked --> replied: a reply with words
  Asked --> failed: check fail
  failed --> Fix: the change is live
  failed --> Add: held, not landed
```

- **Asked is not stored.** wsx-core derives it from the open item's `commit` and `deploys.jsonl` (a successful deploy holds the commit, the test `made_live` applies), or from a held task's running preview. With no `tasks.deploy`, the land is live. For you (`needs::Attention`), the ledger, `check` and the release gate read that one function.
- **Before the land** a ready task's sheet shows the captures: no Pass or Fail, no For you item, no count. `check pass|fail` refuses an item that is not asked.
- **Events.** The ready event names no items. `deploy of <sha> succeeded: #579 live; 1 to check` is pushed to the owner, also for an auto deploy.
- **Fail** on a live item always starts the fix task (today only with `--note`). On a held task it goes to that task as an add, and its next revision asks again.
- **Release** waits for every open item of a landed task; one not asked yet needs the deploy first. A ready task's items no longer hold it: its change is not in the release. `--owner-said` waives as today.
- **Replaces** asking at `ready` (#574). `checks.jsonl`, `check` and the carry of answers across a rebase stay.

## Held task preview

There is nothing to reuse. `wsx task preview` and `tasks.preview` were removed on 2026-11-23 (`97e21b0b`: no use in 30 days, "preview is designed again from scratch"), a day after wsx 6043 had listed `preview` as a keep for wsx 5772 (long sessions the owner can run and check). [internal-state.md](internal-state.md) still lists it.

```mermaid
stateDiagram-v2
  [*] --> off: task held and ready
  off --> starting: owner taps Try
  starting --> up: ready URL answers
  starting --> off: command exits, or 180 s
  up --> off: new revision, land, hold off, close, 60 min idle, Stop
```

- `tasks.preview.command` runs with `$PORT` in the task's copy, in its own process group; `tailscale serve` gives the phone a URL. The removed host (`git show 97e21b0b^:crates/wsx/src/task/preview.rs`) is the reference for this lifecycle, not code to restore.
- wsx's command is `scripts/dev.sh` without its browser and TUI: its own `wsxd` and web under the copy's `.work/dev`. The phone pairs with it.
- One file, `preview.json` in the task folder (URL, port, pid, revision), there only while up.
- It starts on a tap, not at `ready`: each one is a build and two processes.
- A project with no `tasks.preview`: a held task's items are asked after live, like any other.

## Task thread

**The one rule that keeps this from becoming #507: a thread is one task seen as a conversation. No command opens, names, tags, moves, merges or closes a thread, and no record stores a thread id.** Whoever needs one of those needs a task or a chat.

| | Topic threads (#507, deleted in #550) | Task threads |
|---|---|---|
| Made by | the owner or lead: `task thread`, `--thread`, a placing turn | `wsx task new` |
| Holds | any chat rows tagged into it | one task's log and To check items |
| Answered by | the lead | the task's worker |
| Stored | a `thread` field on rows, tasks and memory records; thread events | nothing new |
| Ends | closed or merged by hand | when its task is done |

```mermaid
stateDiagram-v2
  state "moving (row says what the worker does)" as Moving
  state "asks you (For you opens it here)" as Asks
  state "landed, items open" as Check
  state "closed (one muted row)" as Done
  [*] --> Moving: wsx task new
  Moving --> Asks: waits on owner, held or asking ready, failed
  Asks --> Moving: task add, from the thread or the lead
  Moving --> Check: lands with open items
  Moving --> Done: lands with none, or closes
  Asks --> Check: lands with open items
  Asks --> Done: lands with none, or closes
  Check --> Done: last item answered
```

| | In the lead chat | In the thread |
|---|---|---|
| `task new` | one row at that time: title, `#n`, state, newest words, age | the prompt |
| The worker's words, results, checks, revisions, land | the row changes | messages and muted lines |
| A question or blocked stop | the row asks | the question |
| The owner's and the lead's adds | nothing | messages |
| Deploy | its one line, as today | `#n live`, then its items |
| To check items | a count on the row | the items |
| Replies to the owner, chat questions, talk with other chats | unchanged | nothing |

**Writing in a thread** goes to the task, and the worker's result is the answer. A worker already moves to a fresh session when its context fills (`tasks.agent.rotateTokens`).

| Task | The words become |
|---|---|
| A turn runs | `task add --now` |
| Waits, ready, failed | `task add` |
| Worked by hand | refused, as today |
| Landed or closed (`add` refuses) | no composer; an item's Reply goes to the lead, as today |

**For you** opens the thread (`#/c/<chat>/task/<n>`) at the question, approval or item. A chat's own question still opens the chat.

**Closing** is derived: landed or closed with no open item. The row turns muted. A fix task is its own task, so its own row.

**The lead's context** gets what it gets today as events (ready, failed, blocked, one result line at the land) and a turn when a worker stops on a need, at most `CHAT_ANSWERS` (2) times; its answer is an add, shown in the thread. It never gets the thread's messages; it pulls them with `wsx task why`, `task show` or `chat search --task`. So a rule the owner states only in a thread is not in the lead's log: `--owner-said` cannot name it, and only the task's memo and memory keep it.

### Records

| Owner | Change | Deleted |
|---|---|---|
| `task.json` | none; the row and the thread read it | |
| task `log.jsonl` | `message` gains `by` (`owner` or `chat:<name>`) | |
| chat `log.jsonl` | none; task events are still logged for the lead's turns | |
| `checks.jsonl` | none | asking at `ready` |
| `chat_rows` | a task row, made from the owned tasks | one line per task event, marks on quiet replies, To check bubbles and their resolution lines |
| Web task sheet | becomes the thread: state line and actions stay on top, the log reads as messages, a composer sits below | the Messages and History folds, Answer's `#n` mention in the lead's composer |
| TUI | same rows from `chat_rows`; `Enter` on a row or a For you item opens the task as its thread with the message line; Pass, Fail, Reply on asked items; Try on a held task | |

## Verification

```sh
python3 -I docs/design/task-threads/measure.py --until 1796202156253
```

It reads the chat log, task logs, `checks.jsonl` and `deploys.jsonl`, writes nothing and prints counts. Tokens are input, output and cache tokens together. `--days`, `--tasks`, `--rows` and `--items` vary it.

### Thread: the last 7 days of the `wsx` chat, replayed

Rule set before measuring: the thread form wins only if the lead chat's rows and the lead's tokens a day both drop. 7 tasks were opened and the owner sent 25 messages. Two readings of which messages move into a thread:

- **Strict**, tied to a task by a record: task event lines, the lead's quiet remarks on them, and an owner message that answers a To check item, starts with `#n` or quotes one of those (1 of 25).
- **Loose**, also: an owner message whose turn only added to, landed, held or stopped one task (4 of 25), and the lead's longer reports on task events.

| 7 days | Today | Strict | Loose |
|---|---|---|---|
| Rows drawn in the lead chat (web folds applied) | 216 | 189 (−13%) | 182 (−16%) |
| of them muted lines and replies, before folds | 113 | 63 | 63 |
| Lead tokens, M a day | 6.2 | 6.2 (0%) | 5.7 (−9%) |
| Lead cost, $ a day | 2.86 | 2.86 | 2.61 |

| 14 days (`--days 14`) | Today | Strict | Loose |
|---|---|---|---|
| Rows drawn | 907 | 741 (−18%) | 638 (−30%) |
| Lead tokens, M a day | 17.1 | 16.6 (−3%) | 15.7 (−8%) |

**Result: rows drop; the token half of the rule fails in the strict 7-day reading and passes narrowly in the others.** The saving is only as large as what the owner writes in threads instead of to the lead. If the lead also took no turn on a task event, loose would reach −14% in 7 days; the one more turn that goes answered a stopped worker.

- Not modelled: the lead's smaller context on the turns that remain (favours threads).
- Workers of these tasks use 21.7 M tokens a day either way. A thread adds a worker turn for a message the lead would have answered alone: 1 in 7 days, median turn $0.37.
- Uneven week: one day (12-02) holds 87 of the 216 rows and 33 of the 44 M lead tokens.
- Method: the script's copy of `chat_rows` gave the same rows by kind as wsx-core's for the 7 and 14 days (compared once, with a test that was not kept).
- After a build: 7 days of real use must show fewer rows and fewer lead tokens a day than today's column, per owner message.

### To check: the last 30 landed tasks (#510 to #579)

9 of them had items, 24 in all. "Captures were enough" is judged by hand, one reason per item in [labels.tsv](task-threads/labels.tsv).

| Items, by when answered | Before the land | Between land and live | After live | All |
|---|---|---|---|---|
| Captures were not enough | 0 | 2 | 1 | 3 |
| Captures were enough | 0 | 6 | 15 | 21 |
| All | 0 | 8 | 16 | 24 |

- The 3: c157 (the capture hid what was asked about), c165 (the capture was not the changed screen), c166 (a real iPhone). The two answered before live got a reply, not a verdict; c166 passed after live.
- Land to live took a median 24 min: what asking after live adds before the ask.
- **The 0 before the land says nothing about early asking:** none of the 170 items ever (`--tasks 2000`) was added more than a minute before its land, also none since #574 (ask at `ready`) landed.

## Mockups

`node docs/design/task-threads/render.mjs` draws them with the client's `app.css` and its bubbles, composer, For you rows and To check item; [mock.js](task-threads/mock.js) composes the screens. The new styles are the task row and the place of the actions ([mock.css](task-threads/mock.css)).

| Screen | 390 px | 1280 px |
|---|---|---|
| Lead chat: a running and an asking task row | [dark](task-threads/chat-390-dark.png), [light](task-threads/chat-390-light.png) | [dark](task-threads/chat-1280-dark.png), [light](task-threads/chat-1280-light.png) |
| For you, the tapped task marked | [dark](task-threads/foryou-390-dark.png), [light](task-threads/foryou-390-light.png) | [dark](task-threads/foryou-1280-dark.png), [light](task-threads/foryou-1280-light.png) |
| The thread it opens, at the question, with the reply box | [dark](task-threads/thread-390-dark.png), [light](task-threads/thread-390-light.png) | [dark](task-threads/thread-1280-dark.png), [light](task-threads/thread-1280-light.png) |
| To check asked after a deploy | [dark](task-threads/asked-390-dark.png), [light](task-threads/asked-390-light.png) | [dark](task-threads/asked-1280-dark.png), [light](task-threads/asked-1280-light.png) |

## Open questions

| | Question | Recommendation |
|---|---|---|
| 1 | The strict reading fails the token half of the rule (0% in 7 days). Build the thread anyway? | Yes, for the cleaner chat (muted rows nearly halve); count no token saving. |
| 2 | A worker stops on a question: does the lead still try to answer first? | Yes, as today. It gives up about 5 points of lead tokens (one turn in 7 days), but tasks move without you. |
| 3 | A project with `tasks.deploy.public: true`: an item cannot be asked before the deploy that publishes it. What does that deploy wait for? | Only items already live and unanswered. A change that must be checked first is held and tried in its preview. |
