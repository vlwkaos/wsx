# One chat, each thing said once

Status: built (#620; the owner agreed in wsx 7216 with the first pick of each choice: the lead's work notes go to the task's thread, `Talked to` cards stay, a failed deploy shows no line). Also built (wsx 7125/7130): For you is the Threads list on the owner's turn (no pill or page; Home's row opens it), and the TUI's items are cards in the chat (no pinned strip, no fold). This replaces #620's
earlier mockups ([chat-timeline](../chat-timeline/README.md): the stage chip, one grey and the
count of your turns stay as decided there) and #617's question where a running deploy shows
([deploy-running](../deploy-running/README.md): option B, one state line in the header, is used in
scenario 7).

The owner: "It feels like things repeat ... very sloppy. Imagine what I will see, think it through
as scenarios, and make it a simpler UX that is easy to get around." The capture it answers is
[owner-capture.jpg](owner-capture.jpg).

**The model.** The chat holds messages, and a card for a task that needs you. Everything else has
one other place: a task's own words are in its thread, what is up now is in the header's second
line, and the lead's upkeep is the lead's. You get around with two words by the composer,
`Threads` (what is your turn) and `Tasks`.

Built: [built/](built/) holds captures of the real build of all nine scenes (paused, quiet, away, asked, check, answered, talk, live, deploying) from the same fixture logs as the `today` pictures, at 390 and 1280 px and in the TUI at 80 and 160 columns; `chat-390-rows.log` lists the rows each 390 px picture draws (the Threads list for `answered`).

## What the capture shows, and where each fault starts

| # | You see | First state that goes wrong | Code | After |
|---|---|---|---|---|
| 1 | `#620 got an answer`, `#619 was closed`, `deploy of da7cac1 succeeded ... #619 live`, "2 updates" | **Closed**: a landed task's working copy is cleaned and a `closed` entry is written, kept as `landed` (`task/cmd/work.rs:594`, `task/host.rs:1186`); the web words every `closed` entry "was closed" whatever the task is (`wsx-web/src/tasks.rs:437`). "got an answer" is one line per owner `add` after a block, **web only** (`resolutions`, `tasks.rs:403`); the TUI has none. The deploy line is an events message (`chat.rs` `event_rows`). "N updates" folds three or more such rows (`web/bubbles.js:111`). | web `resolutions` and `folded`, core `event_rows` | no line; one wrong word less |
| 2 | Card `#619: check 3 things` | none: this is the right row | `NeedLine` | kept |
| 3 | `New` divider | none; it is teal, which is a colour for your turn | `web/chat.js:733` | kept, grey |
| 4 | Bubble `Warn: wsx #620 waits on you for 4 h 0 min` | **One entry, two readers.** `remind_owner` (`wsx/src/task/repo.rs:1614`) posts the phone reminder as a lead reply with level `warn`, so that the push watch (`wsx-web/src/tasks.rs:1700`, `waiting_task`) sends the push. The same entry is a chat row. | `chat_rows` shows every post | the push reads it as now; `chat_rows` gives no row for a reminder |
| 5 | Card `#620: That message is your phone's reminder saved ...` | **`lead_ask`** (`wsx-core/src/task/status.rs:214`) takes the newest open question of the lead that *names* the task. The lead answered you in #620's thread and asked a question naming #620: that answer became #620's ask, and the card's headline (`needs.rs:162`, `:341`) is the lead's chat answer. | `status::lead_ask`, `chat::named_task` | a question is a task's ask only when it answers an event of that task (as `chat::lead_replied` already reads); the headline is what the task asks |
| 6 | Separate box `Your turn · 2 replies Rowan That message ...` under the card | the web draws the thread's bar under every card whose newest row is not an ask (`web/tasks.js:1087`), and `.need-line + .thread-bar` (`app.css:970`) makes it a box of its own | `ThreadLink` | no bar under a card: the card opens the thread |
| 7 | `⚠3 ▷2 ↩4 ⏱0` | **icons only**: `.pill-label` is hidden below 900 px (`app.css:1177`); Routines shows while any routine exists, even at 0 (`trays.js:8`); For you counts `turns` and Threads counts `thread::listed` (`tasks.js:1017`), two numbers for one thing, and Threads does not drop when you answer (7183) | `trays.js` | words, `Threads 3` `Tasks 2`, one number, no zero |

## Scenarios

Each shows today's build and the proposal, drawn from real data of a fixture project (the words
stand in for the real chats', which a task worker cannot read). "After" is a mockup of the built
screens: no product code is changed. Web at 390 px and 1280 px, TUI at 80 and 160 columns.

### 1. Opening the chat after hours away

You come back to the phone. Today: a line of what happened while away (web), the lead's messages
cut by event lines and folds, a card, a Warn bubble that is the phone reminder, a second card
whose words are the lead's chat answer, a box under it, and four unlabeled counters. After: the
`New` line (grey) over what the lead wrote while you were away, then one card per task that needs
you, each saying what the task asks, `Your turn`, its title and its step. The composer says
`Tasks 1  Threads 2`. A tap on a card is the way in.

| | today | after |
|---|---|---|
| web, 390 px | ![](away-chat-390-today.png) | ![](away-chat-390-after.png) |
| web, 1280 px | ![](away-chat-1280-today.png) | ![](away-chat-1280-after.png) |
| TUI, 80 columns | ![](away-chat-tui-80-today.png) | ![](away-chat-tui-80-after.png) |
| TUI, 160 columns | ![](away-chat-tui-160-today.png) | ![](away-chat-tui-160-after.png) |


### 2. A task asks a question

A worker stops on a choice. You see its card in the chat and in `Threads`. A tap opens the thread:
the ask once, with its choices or a message line; your answer sends from there. The card and the
count leave in the same render (scenario 4). Today the TUI shows the ask twice (the card's headline
and the bubble) and the web labels it twice (`#617`, `Your turn`); the header says only `Thread`.

| | today | after |
|---|---|---|
| web, 390 px | ![](asked-chat-390-today.png) | ![](asked-chat-390-after.png) |
| web, 1280 px | ![](asked-chat-1280-today.png) | ![](asked-chat-1280-after.png) |
| TUI, 80 columns | ![](asked-chat-tui-80-today.png) | ![](asked-chat-tui-80-after.png) |
| TUI, 160 columns | ![](asked-chat-tui-160-today.png) | ![](asked-chat-tui-160-after.png) |


| | today | after |
|---|---|---|
| web, 390 px | ![](asked-thread-390-today.png) | ![](asked-thread-390-after.png) |
| web, 1280 px | ![](asked-thread-1280-today.png) | ![](asked-thread-1280-after.png) |
| TUI, 80 columns | ![](asked-thread-tui-80-today.png) | ![](asked-thread-tui-80-after.png) |
| TUI, 160 columns | ![](asked-thread-tui-160-today.png) | ![](asked-thread-tui-160-after.png) |


### 3. Landed work has To check items

A task lands and the lead lists what you must look at. One card, `check 2 things`; the items,
with Pass, Fail and Reply, are in the task's thread (they are today too). Passing the last one
takes the card away. Today's pictures of the card are the same as scenario 1's `#619`.

| | today | after |
|---|---|---|
| web, 390 px | ![](check-chat-390-today.png) | ![](check-chat-390-after.png) |
| web, 1280 px | ![](check-chat-1280-today.png) | ![](check-chat-1280-after.png) |
| TUI, 80 columns | ![](check-chat-tui-80-today.png) | ![](check-chat-tui-80-after.png) |
| TUI, 160 columns | ![](check-chat-tui-160-today.png) | ![](check-chat-tui-160-after.png) |


### 4. Answering in a thread and coming back

You answer in a thread. Back in the chat the card is gone and `Threads` has one less, in the same
render (today the number is the length of `thread::listed`: threads the lead is working on and
unread ones too, so it stays, 7183). `Threads` lists your turns first (`For you`), and every other
thread under `All`, each with one word: `Your turn`, `Stopped`, `In progress` or `Done`. For you
is this list filtered; it has no list of its own.

| | today | after |
|---|---|---|
| web, 390 px | ![](answered-threads-390-today.png) | ![](answered-threads-390-after.png) |
| web, 1280 px | ![](answered-threads-1280-today.png) | ![](answered-threads-1280-after.png) |
| TUI, 80 columns | ![](answered-threads-tui-80-today.png) | ![](answered-threads-tui-80-after.png) |
| TUI, 160 columns | ![](answered-threads-tui-160-today.png) | ![](answered-threads-tui-160-after.png) |


### 5. Just talking with the lead

Messages, nothing else. Today the lead's work notes, a check-in reminder, a new-conversation note
and the state lines sit between them. After: your messages and the lead's, and the
`Talked to <chat>` card (owner's choice 2).

| | today | after |
|---|---|---|
| web, 390 px | ![](talk-chat-390-today.png) | ![](talk-chat-390-after.png) |
| web, 1280 px | ![](talk-chat-1280-today.png) | ![](talk-chat-1280-after.png) |
| TUI, 80 columns | ![](talk-chat-tui-80-today.png) | ![](talk-chat-tui-80-after.png) |
| TUI, 160 columns | ![](talk-chat-tui-160-today.png) | ![](talk-chat-tui-160-after.png) |


### 6. A task finishes and goes live

Today: ready, `Approved land`, landed, `deploy ... succeeded: #616 live` and `pruned` lines before
the lead says it. After: the lead says it; the Tasks list says `Live` and then the task leaves the
lists when it is closed.

| | today | after |
|---|---|---|
| web, 390 px | ![](live-chat-390-today.png) | ![](live-chat-390-after.png) |
| web, 1280 px | ![](live-chat-1280-today.png) | ![](live-chat-1280-after.png) |
| TUI, 80 columns | ![](live-chat-tui-80-today.png) | ![](live-chat-tui-80-after.png) |
| TUI, 160 columns | ![](live-chat-tui-160-today.png) | ![](live-chat-tui-160-after.png) |


### 7. A deploy runs

Today nothing says a deploy runs. After (#617's option B): the second header line says
`deploying · tests` while it runs, and nothing when it ends: it succeeded (the Tasks list says
`Live`) or failed (the lead is woken and asks you in a thread if you must act; owner's choice 3).

| | today | after |
|---|---|---|
| web, 390 px | ![](deploying-chat-390-today.png) | ![](deploying-chat-390-after.png) |
| web, 1280 px | ![](deploying-chat-1280-today.png) | ![](deploying-chat-1280-after.png) |
| TUI, 80 columns | ![](deploying-chat-tui-80-today.png) | ![](deploying-chat-tui-80-after.png) |
| TUI, 160 columns | ![](deploying-chat-tui-160-today.png) | ![](deploying-chat-tui-160-after.png) |


### 8. Nothing needs you

Today: icons for counts that are not yours (`Tasks`, `Routines 0`), state lines. After: only the
messages; `Tasks 3` is the one pill; no card, no `Threads`.

| | today | after |
|---|---|---|
| web, 390 px | ![](quiet-chat-390-today.png) | ![](quiet-chat-390-after.png) |
| web, 1280 px | ![](quiet-chat-1280-today.png) | ![](quiet-chat-1280-after.png) |
| TUI, 80 columns | ![](quiet-chat-tui-80-today.png) | ![](quiet-chat-tui-80-after.png) |
| TUI, 160 columns | ![](quiet-chat-tui-160-today.png) | ![](quiet-chat-tui-160-after.png) |


### 9. The lead is paused (a usage limit)

Found in the kaos chat log. Today: `Falcon paused: usage limit, resumes at 13:30`, `Falcon resumed`,
check-ins and new-conversation notes. After: `paused until 13:30` in the header's second line while
it lasts, and nothing after.

| | today | after |
|---|---|---|
| web, 390 px | ![](paused-chat-390-today.png) | ![](paused-chat-390-after.png) |
| web, 1280 px | ![](paused-chat-1280-today.png) | ![](paused-chat-1280-after.png) |
| TUI, 80 columns | ![](paused-chat-tui-80-today.png) | ![](paused-chat-tui-80-after.png) |
| TUI, 160 columns | ![](paused-chat-tui-160-today.png) | ![](paused-chat-tui-160-after.png) |


### 10. The phone reminder

A task has waited for you for hours (`remind_owner`). You get the push; it opens the task's thread.
No bubble is added to the chat (scenario 1 shows it gone). The reminder entry stays in the log for
the push watch and `wsx chat read`.

## Inventory of what shows

"Said elsewhere by" names what already says it. Verdicts: **remove**, **merge into X**, **keep**
(with the reason). Code is a start for the build, not all of it.

### The main chat (web and TUI)

| Element | Says | Made by | Scenes | Said elsewhere by | Verdict |
|---|---|---|---|---|---|
| Header: name, `Rowan (lead) · opus high` | whose chat, which model | `tasks.js` header; TUI `heading` | all | | keep; the second line gives way to one state while there is one: typing, `paused until`, `deploying` |
| TUI line `Rowan (lead) is not running; a message starts it` | the lead is idle | `ui/task_chat.rs` `status` | all | the composer | remove |
| TUI header counts `1 question 1 to check 1 approval` | three counts of the same thing | `heading` | 1, 3 | Threads, the cards | merge into one `N for you` |
| `since you left` line (web only) | what changed while away | `tasks.js` `SinceLine`, `/since` | 1 | the New line, the cards, the lead's messages | remove |
| Your message | | `Bubble` | all | | keep; the time moves to one line over a run |
| The lead's message | | `Bubble` | all | | keep; `Rowan · 11:24` over a run, `(lead)` only in the header |
| Typing bubble, queue, `Sending…` | the lead writes, a message waits | `Typing`, `queued` | | | keep: state of your own message |
| `New` line | where unread starts | `withNewLine` | 1 | | keep, grey |
| State line `#619 landed`, `#620 working` | a status change | `event_rows`, `StatusLine` | 5, 6 | the card's word, the lead's message | remove (owner 6638) |
| Event line: deploy, release, `pruned`, `Approved land`, idle chat | wsx's upkeep | `event_rows` | 1, 5, 6 | the lead's message; `Live`; header | remove |
| `got an answer`, `was closed`, `failed a check; #n fixes it` (web only) | a settled ask | `resolutions` | 1 | the thread; the TUI has none | remove (and the code) |
| `N updates` fold | a run of the lines above | `folded`, `Fold` | 1, 5 | | remove (nothing is left to fold) |
| Lead's quiet reply `Told #9 to take the small seed set` | the lead's work | `QuietReply` | 5 | the task's thread | merge into the task's thread (owner's choice 1) |
| `check-in: ...` | the lead's own reminder | event, `place` | 5, 9 | | remove: lead only |
| `New conversation: ...` | a rotation | `note_row` | 5, 9 | | remove: lead only |
| `Falcon paused: ...` / `Falcon resumed` | a usage limit | `note_row` `Limit` | 9 | | merge into the header; `resumed` removed |
| `Talked to <chat>` card | what the lead and another chat said | `TalkLine` | 5 | | keep (owner's choice 2) |
| Post bubble with `Warn`/`Bad` tag and accent border | a routine's result | `Bubble` | 5 | the push | keep the words, drop the tag and border (colour is your turn only) |
| Reminder bubble `wsx #620 waits on you ...` | the phone reminder | `remind_owner`, `chat_rows` | 1, 10 | the card, the push | remove from the chat; the push stays |
| Question bubble with accent border and `Your turn` tag | the lead asks you | `Bubble` `asks` | 4 | its thread bar says `Your turn` | keep, no border or tag |
| Approval tag `Your turn: Approve push (3 commits)` under a bubble | a pending approval | `NeedTags` | | the thread bar under it | merge into the bar: one line |
| Task card: what it asks, `Your turn`, title, step | a task needs you | `NeedLine` | 1-4 | `Threads` (the same rows), TUI pinned items | keep: the one place the chat names it |
| Bar under a card: state, replies, newest | the card's thread | `ThreadLink` | 1 | the card | remove: the card opens the thread |
| Bar under a message | its thread | `ThreadLink` | 4 | | keep: state and the newest words, one line |
| TUI pinned items over the composer | the cards again | `item_lines` | 1-4 | the cards, `T` | remove |
| TUI folded items line | the counts again | `folded_line` | | the header count | remove with the pinned items |
| Composer pills `⚠ ▷ ↩ ⏱` | For you, tasks, threads, routines | `trays.js` | all | the cards, the header | merge: `Tasks 3`, `Threads 2`; For you is Threads filtered; Routines only when a run needs a look; no zero |
| Find, `Older`, `Jump to latest`, tools | navigation | | | | keep: not content |
| Home's rows and the wide screen's sidebar: icons `⚠ ▷` with counts, `For you 1 item in 1 chat: 1 question` | the same asks and tasks | `home.js`, `TrayIcons` | 1-4 | `Threads`, `Tasks` | merge: the same words and the same number as the pills (not redrawn: the 1280 px pictures show the sidebar as built) |

### A task's thread

| Element | Says | Made by | Scenes | Said elsewhere by | Verdict |
|---|---|---|---|---|---|
| Header `Thread` | where you are | `ThreadPage`; TUI `› Thread` | 2 | | keep, and say which: `#617 Show a running deploy per project` and its step chip |
| `#617` label over the ask | which task | `AskBubble` | 2 | the header | merge into the header |
| Ask bubble, `Your turn` tag, choices, files | what the task asks | `AskBubble` | 2, 3 | | keep, once |
| TUI headline row over the ask bubble | the ask again | `need_rows` | 2 | the bubble | remove |
| Replies, To check items, thread composer | the conversation | | 2-4 | | keep |

### For you and the lists

| Element | Says | Made by | Scenes | Said elsewhere by | Verdict |
|---|---|---|---|---|---|
| For you page (web) and tab (TUI), own rows | the same asks | `foryou.js`, `you_lines` | 4 | `Threads` | merge into Threads, filter `For you` |
| `Threads` list | your turn first, then the rest | `thread::listed` | 4 | | keep; one word per row, the step chip, the count is the your-turn rows |
| `Tasks` list | open tasks | `Reservoir` | 6, 8 | | keep: `In progress` and the chip, not the long line |
| Routines list | | | | | keep: not the chat |

## Removed, merged, kept

| | What |
|---|---|
| Removed | the `since you left` line, state lines, deploy/release/prune/approve lines, `got an answer` / `was closed` lines, `N updates`, `check-in`, `New conversation`, `resumed`, the reminder bubble, the bar under a card, the TUI pinned items and folded line, the idle-lead line |
| Merged | the `paused` line into the header, the approval tag into its bar, the `#617` label and the TUI headline into the thread header, three TUI counts into one, For you into Threads, the pills' icons into words |
| Kept | messages, cards, the `New` line, typing and queue, `Talked to`, post bubbles (no tag), the thread bar of a message, thread contents, Tasks, Routines |

## Your choices

1. **The lead's work notes** (`Told #9 to take the small seed set`). Pick: they go to the task's
   thread, so the chat is only you and the lead talking. Or: a one-line grey note stays.
2. **`Talked to <chat>` cards.** Pick: keep them, they are the lead's talk the chat is about.
   Or: remove, the talk reads with `wsx chat read`.
3. **A failed deploy.** Pick: no line; the lead is woken and asks you in a thread if you must act.
   Or: the header says `deploy failed` until the next one succeeds.

## A card's life

```mermaid
stateDiagram-v2
    [*] --> card: a task has an ask (question, land, approval, check, fix)
    card --> card: replies in its thread (the card stays, the thread has them)
    card --> [*]: you answer, Pass, Land, Close or the task moves on: card and count go in the same render
```

How it is proved when built: wsx-core tests at `chat_rows` (a reminder, a check-in, a state line,
a rotation, a pause and a resume give no owner row; the pause gives the header's state), at
`status::lead_ask` (a lead answer naming a task is not its ask unless it answers an event of that
task), at the count (answering takes the thread out at once), and that the push watch still reads
the reminder. Web and TUI tests that the header says `paused until <time>`. Built captures of
every scenario above.

## The build, once agreed

- wsx-core: `chat_rows` drops the rows above (events, rotation, pause, reminder, check-in);
  `thread::place` sends a lead reply to an event into its task's thread; `status::lead_ask`; the
  count is the your-turn asks; the stage chip; the header state (`paused until`, `deploying`).
- Web: delete `resolutions`, `folded`/`Fold`, `SinceLine`, the bar under a card, the For you page and
  pill, the icons; the pills say words; the header says the state.
- TUI: delete the pinned items and folded line, the idle-lead line; one count; the thread header.
- Docs: `docs/tasks.md` "Status", `docs/web-client-tasks.md`, the README status line.
