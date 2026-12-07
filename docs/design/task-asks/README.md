# Task asks: one row in the chat, everything else in the task's thread

Design of task 602 (owner, wsx chat, 2026-12-07). Builds on the threads of #589. Nothing is built; this is for the owner to agree to or change. Two asks: one row per task and the ask in its thread (below), and a summary report a landed task opens to, so "what landed" is answered at a glance (section "Summary report of a landed task").

| Part | Measured before any build (14 days of the `wsx` chat, `audit.py`) | Result |
|---|---|---|
| Task lines that need nothing | 181 task status lines over 35 tasks | **151 (83%)** ask nothing of the owner |
| The same ask in two places | tasks that reached the owner | **14 of 17** by two or more paths (4 by three) |
| Retold by the lead | 30 lines that ask, a lead reply names the task within 60 min | **27 of 30** (25 of 30 within 30 min) |
| To check next to a retelling | 8 tasks with To check items | **6 of 8** also had a lead reply that asks, pings or shows a picture |

## Decided (owner, wsx 6685): build it, with the threads' messages rule

The owner answered the open questions and asked to build now. **Decisions 1-9 below are agreed**: quiet rows stay, option buttons, Pass / Fail / Reply in the thread with For you listing the item and opening the thread; the summary report, the `changed` field, "Live" from the deploy ledger, the title as a heading under a short bar, and the check-run wait sentence. The owner adds the problems to solve and one rule: **the main chat piles up too fast, and async replies jumble the flow; messages stay in their thread** (memory rule `thread-messages-stay`; it replaces part of [task-threads.md](../task-threads.md), which is updated in place).

| Part | What is built | Design |
|---|---|---|
| a | A lead reply that answers messages in several places is split into one row per answered message, each in the place of the message it answers. Read-time split of the stored text at its `> <first line>` quotes: no stored per-part `to`; old logs follow | [task-threads.md "A reply to messages in several places is split"](../task-threads.md) |
| b | A thread that asks again moves no row. The main chat shows each thread once, as its root's bar with the state (asks you / lead working / done). **The root does not move when the thread has news**: moving is the jumble; the Threads list and its pill carry the news. Replay: 2 of the answers to an ask had the thread's root more than 15 rows above the chat's end, and each is one tap from the list | same |
| c | A Threads list (web pill and list, TUI `T`) of threads that ask, wait for the lead or have an unread reply; one `thread_read{key}` log entry when the owner opens an unread thread | same |
| d | Rows the main chat no longer adds: housekeeping runs, reminder posts per task (table in task-threads.md) | same |
| e | The summary report, the title heading and the running sheet (below) | this README |
| f | A task's To check items and the answers to them are one thread under the task's row (owner, 6688, on c192): replay (`replay.py --checks`) owner answers to items in the main chat 6 → 0, lead replies in check threads in the main chat 12 → 0, 7 task rows | [task-threads.md "A task's To check items are one thread"](../task-threads.md) |

### Built, and what the replay says

`python3 -I docs/design/task-asks/replay.py rows.json` over the rows `chat_rows` draws for the last 14 days of the `wsx` chat (`cargo run -q -p wsx-core --example chat_threads`, the main build and this one):

| Measure (14 days, 7 Dec) | Before | After |
|---|---|---|
| Rows in the main chat | 452 | **349** (-23%) |
| of them task lines and housekeeping lines | 186 | 119 (`pruned:` runs fold) |
| of them reminder posts "#N waits on you ..." | 44 | **5** (one row per task) |
| Lead replies in the main chat that answer a thread message | 10 | **5**: replies written before the rule that do not quote the thread's message, so there is no line to cut at; a reply with one quote per answered message splits (3 did) |
| Answers to an ask whose thread root sat more than 15 rows above the chat's end | 2 | 2: no row moves now; each is one tap from the Threads list |
| Thread roots with a state (asks you needs the server's open asks; the replay has none) | none | 22 done, 5 lead working |

The "should be 0" of the lead replies is 5 on old logs and 0 for a reply that follows the lead's rule (one `> message <id>` per answered message; `instructions.rs` now says it in one sentence). The root is not moved when a thread has news: the replay shows only 2 cases where the move would have mattered, and moving rows is what jumbled the chat.

Captures of the build on a staged log ([stage-built.py](stage-built.py), [capture-built.mjs](capture-built.mjs), [capture-tui.py](capture-tui.py)): a reply split into two rows (one in the thread, one in the chat), a thread that asks (its root reads "Asks you · 2 replies" and stays where it is), a reminder that replaced its task's row, three `pruned:` lines in one row, and the Threads list.

| Screen | 390 px | 1280 px |
|---|---|---|
| The chat | ![](built/chat-390-dark.png) [light](built/chat-390-light.png) | [dark](built/chat-1280-dark.png), [light](built/chat-1280-light.png) |
| The Threads list over the chat | ![](built/threads-390-dark.png) [light](built/threads-390-light.png) | [dark](built/threads-1280-dark.png), [light](built/threads-1280-light.png) |
| A thread opened from the list | ![](built/thread-390-dark.png) [light](built/thread-390-light.png) | [dark](built/thread-1280-dark.png), [light](built/thread-1280-light.png) |

| TUI | 80 columns | 160 columns |
|---|---|---|
| Chat mode | ![](built/tui-chat-80.png) | ![](built/tui-chat-160.png) |
| `T`: the Threads list | ![](built/tui-threads-80.png) | ![](built/tui-threads-160.png) |
| Enter: the thread | ![](built/tui-thread-80.png) | ![](built/tui-thread-160.png) |

**Built: all of the above (a-f), and the model of "Proposal" below:** one `needs::TaskNeed` per waiting task (`#N: what to do`, the ask with its pictures and choices) is the chat's row, the thread's first message, the For you row and the push; the landed row says the first line of `changed`; the TUI shows the report beside the chat; the lead's instructions say not to retell. Where it differs from the proposal: an approval keeps *Deny* / *Approve* on its For you row (one with no task has no thread); the reminder post "waits on you for 4 h" stays and folds into the task's row; the For you pill still counts items, so a task with two To check items counts two under one row. Not built: the "Waiting on" sentence of a worker's own check-run (decision 9).

A task with a pending approval of its own is only that approval, in every list and count. A waiting task's chat row gets its thread's bar once the thread holds more than the ask and its To check items (web and TUI).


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

## Summary report of a landed task

Second ask (owner, wsx 6672, with a phone screenshot of #589's sheet: "Landed", then folded "More", "Report · 4 checks passed · To check: 0 items · 2 left open", "Messages · 3", "History"): "cant know what landed in glance because everything is folded". Mockups only; nothing is built.

![](report-390-dark.png) ![](report-390-light.png) ![](report600-390-dark.png) ![](report600-390-light.png)

### The problem, from the stored results

| Fact | Source | Number |
|---|---|---|
| A landed task's sheet opens on "Landed" and nothing else (`task.js` `TaskStory`: the summary of a landed task is in the folded More, `Report` is a fold) | `crates/wsx-web/web/task.js` 243-256, `story.js` | 3 folds to open |
| The result shown is the last turn's: `result.json` holds one result, and a task of steps (plan, build, review) ends with the review's | `audit-report.py`, `log.jsonl` of 26 tasks landed in 14 days | 24 of 26 landed with 3 or more results |
| That last summary reports a step, not the change ("All four review points are fixed", "I ran the simplify review", "Both reruns pass", "Assuming: ..."): the first 70 characters name a review, a rebase, a check, a pass, a commit, or open with I/We/Assuming | same script, a proxy, not hand-read | 21 of 26 |
| The two that say what changed are the two with one result (#581, #592) | same | 2 of 26 |

Real examples: #589's stored summary is "All four review points are fixed and committed in a7969e13." plus a table of review fixes; #600's is "I ran the simplify review ... found nothing to change". Neither says what the task did.

### Research: what good tools show first

| Tool (read for this) | First screen | Taken |
|---|---|---|
| GitHub merged PR (cli/cli #15239, read with `gh pr view`) | Title with a state, the author's description (what and why), one line of checks ("9 successful checks", opens to the list), "+21 −24 in 4 files"; commits and files are tabs | One line of checks; the diffstat as one line; the detail behind it |
| The same repo's PR template | "Describe the change, rationale, and evidence ... Do not narrate how the pull request was produced" | The rule a worker's result needs; it is the cause below |
| GitHub release notes (cli/cli v2.106.1, `gh release view`; docs "automatically generated release notes") | Groups, one line per change, each a link; no story of how | "What changed" is a list of one-line points, each in the reader's words |
| Actions run summary (docs on `GITHUB_STEP_SUMMARY`; `gh run view`) | Verdict and trigger first, jobs as ✓ lines with times, then a markdown summary the job wrote "so key results are visible without opening the logs" | Verdict first; proof as ✓ lines |
| Linear's issue page | Not read: the docs URL answered 404, so nothing is claimed from it | |

What the good ones share: the verdict and the change come before the process; proof is a count with a way in; the detail is one tap away, never the answer.

### The report: four blocks, open, in this order

The sheet's top (and, for a landed task, what its thread opens to):

| Block | Line | Comes from (all stored today unless marked) |
|---|---|---|
| State | `● Landed · 01:38` | `record.state` and the log's `landed{commit}` with its `unix_ms`; the word is `wsx_core::task::status` (one wording) |
| | `a7969e13 · 10 commits · 59 files · +1258 −470` | the `landed` commit; commit count and diffstat of `report.rs` `render_changes` (git, written by wsx); `revision.paths_total` |
| | `✓ Live since 08:18 · deploy 28738643, after 3 failed deploys` | ledger `deploy_status` (`deploys.jsonl`: kind, commit, exit, unix_ms). Derived, nothing stored: live = a successful deploy whose commit has the landed commit as an ancestor (`git merge-base --is-ancestor`, as `copy::unlanded_commits` already reads git there); failed deploys counted between. No deploy command set: no line. #589 shows a later deploy (of #600's commit) that holds it |
| What changed | 2-4 plain lines | **`WorkerResult.changed`, new** (below) |
| Proof | `✓ 4 checks passed · fmt, build, clippy, tests` | the log's last `checks{results}` through `report::checks_line`; a failure reads `✕ 1 of 4 checks failed: cargo nextest ...` in the danger tone |
| | up to 2 evidence lines, each a link to its proof; "2 more proofs" | `result.evidence[{check, proof}]`: the `check` is the line, the `proof` (command or capture path) is what the link opens |
| Left open | each item; "2 more" | `result.left_open[]`; with open To check items, one row each with Pass / Fail / Reply (`checks.jsonl`, the same row as in the thread). The block is absent when both are empty |
| Folded | `Messages · 3`, `History` | `detail.talk`, `detail.timeline`: unchanged. `Decisions · 2` joins History |

Not a block: the checks' full output (behind "4 checks passed"), the memo (the lead's), `notes`, the old `Report` fold, the summary in `More`.

An open task shows the same top with its own state: `Ready · not landed` and the Land / Answer buttons under it, proof so far, left open so far. A failed one shows the failed check first.

### Where it lives: the sheet's top, and the thread opens to it

The report is the **top of the task's sheet**, not an item in the thread. A thread is a conversation in time order: asks, answers, To check items; its first item scrolls away as it grows, and the report must not (it changes with each revision, r2 to r3). So one surface per task: the report on top, the thread's items under it (Messages, the ask, To check). From the chat, a landed task's row opens that surface (as an asking row opens its thread, same open/close as #589); its chat row carries the first line of "What changed" after the state word, so the chat answers "what landed" per task without opening anything:

![](landed-390-dark.png) ![](landed-390-light.png)

### The title: the heading under the bar, whole

Third ask (owner, wsx 6675): the sheet bar cuts a long title ("Design: threads from the owner's ping-p…", `task.js` `TaskTitle` in `SheetBar`), and a running task's content is hidden by default.

Chosen: **the bar keeps only `#589` and the state word; the whole title is the heading under it, wrapped (two lines at 390 px for #589, up to three for a 120-character one).** Why: the bar is a control strip (grip, back, close), and a title that wraps in it makes the bar's height change as the title changes; a heading under it can take any length, scrolls away to leave room, and is the thing the report is about, as a GitHub PR's title is under its header. `#589 · Landed` stays in the bar, so the sheet is still named when the heading has scrolled. Alternative: wrap in the bar to two lines and cut a third (rejected: it still hides text). The TUI does the same: the header line is `wsx › #589 · landed`, the title wraps under it in full.

### A running task: the first screen shows what it does, waits on and will deliver

Same rule as the landed report: no fold for the answer. Mockups are #600 at 07:16 while its worker ran its own `check-run` (the log's entries 131-132; its status then is `working`, "Working on build (2 of 3)").

| Block | Line | Comes from |
|---|---|---|
| State | `● Working on build (2 of 3) · 5 s ago` and the steps `✓ plan  build  review` | `task::status::working` (`record.steps`, `record.step`); the age of the worker's last step (`progress.last_unix_ms`) |
| Now | `running wsx task check-run 1 2 3 4 …` | `detail.progress.now`, through `doing()` (`story.js`) as today: a tool line as words, a worker's own sentence as it is |
| Waiting on | one sentence: why it is not moving | `status.waits_on` and its `status.sentence` when set ("Waiting for #597 to land, files", "Waiting for the check slot: #233 runs its checks now, 2 more tasks ahead"). **Gap:** a worker's own `check-run` is no status (`status.rs` ~873: "a `check-run` never holds the task"), so for #600 at 07:16 the sentence has no source today. Proposed: read it from the broker's queue (`queue_words` already words a queue reason) while `progress.running` is set; no new status kind |
| Will deliver | 1-3 lines | the plan step's `changed` (the same new field, written in the plan step as the intended change); a task without steps or before its plan: the first sentence of its prompt (`view::title` reads that for a title already) |
| Checks so far | `✓ 5 of 6 check runs passed · the 06:56 run failed; it passed at 07:06` | the log's `check_run{results}` entries (wsx-written) and `checks{results}` after a result; a failing run in the danger tone |
| Folded | `Messages · 2`, `History` | unchanged |

Left open and To check do not show while the task runs (nothing to say yet). An owner wait (`waits_on.kind = owner`) keeps its ask first, as in the asks design above; the blocks under it are the same.

Real data and mockup words: the label, the log line, the check runs and the times are stored (`600/log.jsonl`: check_run entries at 06:38, 06:41, 06:46, 06:56 exit 1, 07:06, 07:08). The three "Will deliver" lines are written here as the plan step would write them, from #600's stored plan result and prompt.

![](running-390-dark.png) ![](running-390-light.png)

### The cause, and the change at its owner

`summary` serves two readers with one text: the lead and the owner now ("what I did this turn, what I need"), and the owner later ("what this task changed"). A worker writes it for the turn, and the last turn is a review. Its instructions say "Write the summary and the report by this rule" with the presentation rule ("do not ... narrate what you did"), yet 21 of 26 still open with a step, because nothing names what the summary must hold for the later reader and each turn is asked only for its own step. Changing the display cannot fix that: a sheet can only show what was written.

| Change | Where | What |
|---|---|---|
| New field `changed` | `WorkerResult` (`task/mod.rs`) and its JSON schema (`required` list ~1400), `docs/tasks.md` "Result schema" | 1-4 lines, each at most 100 characters, the first at most 70 (it is the chat row's line). Missing reads as empty (as `memo` does); proposed: a `done` result with it empty is sent back once |
| The rule | worker instructions, `crates/wsx/src/task/claude.rs` (the "Write the summary and the report by this rule" paragraph and `steps_note`) | "`changed` is what the whole task now does for the owner, in the owner's words: the behaviour, not the files or your steps. No 'I ran', 'fixed review points' or 'passed'. Every step rewrites it for the whole task, so the last step's is the task's. `evidence` and `left_open` likewise cover the whole task, not the step" |
| Older tasks | `report.rs` | A result without `changed` shows the commit subjects of `## Changes` (wsx's git facts) as What changed, until every open task has run with the field; then that branch goes |

Other fields are fine as stored: `evidence` and `left_open` are good when the step rule above is followed (they are today per turn, which is the same cause: #589's `left_open` is the review turn's). `decisions` feed `changed` in the worker's own writing and stay in the folded `Decisions`. `memo` and `notes` do not belong on the report.

`changed` in the mockups is written here as a worker would under the new rule, from the stored build and review results; every other line is what the log, the ledger and `result.json` hold today.

### What is deleted, and what is added

Deleted: `TaskTitle` in the sheet bar (the bar says number and state; the title is a heading), the `Report` fold (`PARTS`, `partBody`, `checkNote`, `reportNote` in `task.js`), the summary and "Decided:" text in `More` (`story.js` `TaskStory`) for a landed task, the report's `Evidence`/`To check` headings as separate folds. Added: `changed` (one string list), one derived line (`live`), the report block (web and TUI). Stored anew: `changed` only.

Files after agreement: `crates/wsx-core/src/task/{mod,report,ledger,view}.rs` (field, schema, live fact, the detail JSON), `crates/wsx/src/task/claude.rs` (the rule), `crates/wsx-web/web/{task,story,tasks,bubbles}.js` and `app.css` (the top, the row's line), `crates/wsx/src/ui/task_chat.rs` (the TUI report and row line; Assuming: the TUI has no landed-task view today, since a search of `crates/wsx/src/ui` for the sheet's words found none), `docs/tasks.md`, `docs/web-client-tasks.md`.

| Web | 390 px dark | 390 px light | 1280 px dark | 1280 px light |
|---|---|---|---|---|
| Chat, two landed rows | ![](landed-390-dark.png) | ![](landed-390-light.png) | ![](landed-1280-dark.png) | ![](landed-1280-light.png) |
| #589 report | ![](report-390-dark.png) | ![](report-390-light.png) | ![](report-1280-dark.png) | ![](report-1280-light.png) |
| #600 report | ![](report600-390-dark.png) | ![](report600-390-light.png) | ![](report600-1280-dark.png) | ![](report600-1280-light.png) |
| #600 running | ![](running-390-dark.png) | ![](running-390-light.png) | ![](running-1280-dark.png) | ![](running-1280-light.png) |

| TUI | 80 columns | 160 columns |
|---|---|---|
| Chat, two landed rows | ![](tui-landed-80.png) | ![](tui-landed-160.png) |
| #589 report | ![](tui-report-80.png) | ![](tui-report-160.png) |
| #600 report | ![](tui-report600-80.png) | ![](tui-report600-160.png) |
| #600 running | ![](tui-running-80.png) | ![](tui-running-160.png) |

At 390 px #600's report shows all four blocks on the first screen; #589's shows state, What changed, Proof and the first Left open item (its two left-open items are long). Nothing is behind a tap except Messages, History and "more"; the running sheet fits whole on the first screen (its underlay chat in the mockup is the landed one, a mock shortcut).

### How it is checked

- **`audit-report.py` decides the rule's effect**, run on the tasks landed after the build, over the same kind of 14 days: first lines that report a step, not the change, 21 of 26 → at most 3 of the first 26 after (the `changed` text is what is counted, with the same proxy); landed tasks with `changed` set 0 → all; a `changed` first line over 70 characters 0.
- An integration test on a stored task fixture (a landed task with a deploy that holds its commit, one with a failed deploy only, a failed check, a left-open item, an open To check): the detail JSON has the four blocks' facts; no deploy command gives no live line.
- A web part test (`--part chat`) opens a landed row and finds the four headings without a tap; a TUI test in `task_chat.rs` does the same.
- Built captures replace these mockups at the same sizes.

## How it is checked (task asks)

- **Replay decides.** The built rule runs on the same 14 days (`wsx-core` example, as `chat_threads` does for #589) and prints: task status lines drawn as their own line, tasks that reach the owner in two or more places, lead replies that retell a need. Pass when: status lines for tasks that need nothing 151 → 0 (a quiet row updates in place); tasks in two or more places 14 of 17 → 0; lead replies that retell a task ask 27 → 0 in the chat (they sit in the thread).
- An integration test on one log fixture (a question with pictures, a To check, an approval, a quiet task): one chat row per task; the open one last; the thread holds the rest.
- The TUI test of `task_chat.rs` opens a needs-you row and answers an option.
- Built captures replace these mockups when built, at the same sizes.

## Decisions for the owner

1. **Quiet rows stay.** A task that needs nothing keeps one muted row in place (state shown, no line per change). Alternative: no row at all until it needs you. Recommended: keep the row, so a running task is still visible.
2. **Option buttons** are read from a list in the ask and send their words as a reply. Alternative: no buttons, only the box. Recommended: buttons; they cost nothing stored.
3. **Pass / Fail / Reply only in the thread**, not in For you. Recommended: fewer places to answer.
4. **The summary report** (above): the sheet's top, with the thread under it, not a first thread item. Recommended: one surface per task.
5. **A new `changed` field** (1-4 lines) in the worker's result, rather than only rewording the `summary` rule. Recommended: the field; the chat row and the report need the lines apart, and an empty one can be asked for. Alternative: no new field, first paragraph of `summary` by rule (nothing to enforce, it breaks on the next narrating worker).
6. **"Live" in the row and the report** needs the deploy ledger (a derived fact, nothing stored). Recommended: show it where a deploy command is set; where none is, the word stays "Landed".
7. **Older tasks** show the commit subjects as What changed until the field is everywhere. Alternative: show nothing for them.
8. **The title is a heading under the bar** (the bar keeps `#589` and the state word). Recommended, above. Alternative: wrap it in the bar.
9. **A worker's own check-run gets a "Waiting on" sentence** read from the broker's queue (the gap above), not a new status kind. Recommended: yes, it is the one wait the owner cannot see today.
