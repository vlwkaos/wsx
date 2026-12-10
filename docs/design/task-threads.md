# Threads: a reply or an ask opens one; To check is asked after live

Design of task 589 (owner wsx 6419 and 6325; replaces the task thread of task 580). The owner approved it on 2026-12-06 (wsx 6553: "do everything here approved for the thread"); see [Decisions](#decisions). Built in task 589: wsx-core `task::thread` places the rows, the web and the TUI draw them ([Built](#built)).

| Part | Measured before any build | Result |
|---|---|---|
| What opens a thread | 14 days of the `wsx` chat replayed under 8 rules | **a + c + t**: owner answers with the question out of reach 22 → 1; rows drawn 516 → 428 |
| To check after live | 24 items of the last 30 landed tasks (task 580) | none was asked early enough to be answered before its land |

## Threads

**Rule.** A row opens a thread in two ways:
- **a**: the owner replies to it (Reply on a message, a question or a To check item opens its thread: the message is the root, or the thread it is already in);
- **c**: it asks the owner (a lead reply with `asks`, a pushed need `post`, a To check item that is asked).

A task's event lines fold into one row, the task row (**t**), and that row opens the task's sheet. A task's talk does not move into a thread.

**Messages stay in their thread** (owner, wsx 6685; the memory rule `thread-messages-stay`; the problems were a main chat that piles up too fast and replies that jumble the flow). The lead's answer to a thread message goes into that thread even when one turn answers messages in several places (the reply is split, below). A thread that asks again moves no row: the main chat shows each thread once, as its root's bar with the thread's state. A way back in lists the open and unread threads (Threads view). A reminder, a housekeeping line and a task's lines update one row in place instead of adding rows (Volume of the main chat).

**A thread is a view.** Its id is its root row's id. A row belongs to a thread through a link the log already stores: `quote`, `check`, or a reply's `to`. No command opens, names, moves, merges or closes a thread, and no record stores one.

| | Topic threads (#507, deleted in #550) | Task threads (#580, not built) | These threads |
|---|---|---|---|
| Made by | `task thread`, `--thread`, a placing turn | `wsx task new` | the owner's reply, or a row that asks |
| Stored | `thread` on rows, tasks and memory records; thread events | nothing new | one small log entry `thread_read{key}` when the owner opens a thread with an unread reply; nothing else |
| Placed by | a model turn | the task id | `quote`, `check`, `to` |
| Ends | closed or merged by hand | its task is done | its ask is answered |
| Replay (14 days): owner answers with the question out of reach | | 21 of 22 | 1 of 22 |

#507 was deleted for what it stored and for the placing turn (`git show 8c7bb357:docs/design/flat-chats.md`: about 3,000 lines). This design has neither, so deleting it deletes only the view. #580's task thread is dropped for its number: the owner answered a task's question in the lead chat 7 times, and 14 more answers had other rows between them and their question.

```mermaid
stateDiagram-v2
  state "asks you (the root's bar says so; in For you and the Threads list)" as Asks
  state "with the lead" as Lead
  state "closed (the bar under its root)" as Closed
  [*] --> Asks: a row asks the owner
  [*] --> Lead: the owner replies to a row
  Asks --> Lead: the owner answers in it
  Lead --> Asks: the lead's reply in it asks
  Lead --> Closed: the lead's reply in it asks nothing
  Asks --> Closed: item decided or withdrawn
  Closed --> Lead: the owner replies in it again
  Closed --> Asks: the lead asks in it again
```

This is the one lifecycle; wsx-core derives the state from the log, nothing stores it. **Asks**: a row of the thread is in `open_asks` (a lead ask, a pushed need with no owner message after it), or its root is an asked To check item not decided or withdrawn. Otherwise **with the lead** when the thread's newest row is the owner's, else **closed**.

| Row | Its place |
|---|---|
| The owner's message | the thread of the row it quotes or answers (`quote`, `check`); written in a thread, it is a quote of the root; otherwise the chat |
| The lead's reply | the thread of the owner messages in its `to`; with owner messages in several places it is split into one row per answered message, each in that message's place (below) |
| An event line of a task | the task row |
| Talk with other chats, notes | the chat, as today |

**The lead's context.** The lead keeps one session, as today. A message written in a thread reaches it with the root's words quoted, as a quote does now (`inline_quotes`). Its reply goes back to the thread through `to`. The lead reads older rows of a long thread from the log, which keeps every row in time order. A task keeps its worker session, and the lead reads it with `wsx task why` or `task show`.

### Mentions and the main chat

| In the main chat | Shows | Opens |
|---|---|---|
| A thread's root | its bar: reply count, newest words, age | the thread |
| A thread that asks you | no row of its own: its root's bar reads "Asks you", a dot when a reply is unread; the root stays where it is | the thread at the ask |
| `#n` in words | the task chip (`withChips`, as today) | the task's sheet |
| `message <id>` in words | a thread chip with the root's first words | the thread, or the row when it has none |
| A task | the task row: state, newest words, age | the task's sheet |

A lead reply in a thread raises the bar's count and sets its state. Slack's lesson ([research](chat-threads-research.md)) is that hidden replies get lost; Slack's answer is the Threads view, and so is this one: nothing leaves the thread, and the Threads list brings the owner back to it. The earlier rule (the asking row moves to the chat's end) is replaced: moving rows is what jumbled the flow, and the list and the pill carry the news.

### A reply to messages in several places is split

One lead turn often answers messages in the main chat and in a thread (reply 6681 to 6677 in the chat and 6678 in a thread). The lead's instructions require one `> message <id>` marker per answered message; the host turns each marker into `> <the message's first line>` when it stores the reply (`resolve_quote`, `inline_quotes`). `thread::split_reply` cuts the stored text at those quote lines, one part per answered message, and each part is a row in the place of the message it answers (key `reply-<id>`, then `reply-<id>-<n>`; its `quoted_id` names that message). Words before the first quote join the first part; the ask flag and approvals stay with the last part. **Nothing is stored for it**: the split is made when rows are read, so old logs split the same way. A reply whose text quotes fewer than two of the messages (written before the rule, or answering a message with no words of its own) stays one row where it was. The part that is the answer to a thread message never sits in the main chat. #604 changes how a turn's text blocks become the stored reply (`agent.rs` `turn_text`); the split reads the stored text, so it needs nothing of it.

### A task's To check items are one thread

Owner (wsx 6688, on c192): items like these belong to one task, so they and the talk about them show in one place, not one by one in the main chat. A task's To check items, the owner's answers to them (`check` on the message) and the lead's replies are one thread whose root is **the task's row**: `thread::group_checks` gives the task's event line the key `task-<n>` (so it stays one thread as the line changes) and its text " · 2 to check" or " · all checked", or adds the row when the window has no line of it. The row's state is `Asks` while an item is open. The web's item bubbles carry `thread: task-<n>`, so they are in the thread, not in the chat. The case that started it: c190, c191 and c192 of #602 were three rows in the main chat and each answer a row after them. Replay of the last 14 days (`replay.py --checks`): owner answers to items in the main chat 6 → 0, lead replies in check threads in the main chat 12 → 0, one row per task with items (7). Test: `a_tasks_check_items_and_the_talk_about_them_are_one_thread_under_its_row` (three items, three answers). Nothing is stored.

### Threads view and unread

A thread is listed when its root's state is **asks you** or **lead working**, or when it has a reply the owner has not read. Order: asks you, unread, working, then the newest. The state is derived (`thread::set_states`): asks when a row of the thread asks, working when an owner message of it waits or was read and has no answer (`thread::message_states`), else done. **Unread** is derived too (`thread::mark_unread`): the newest lead row is newer than the owner's last row in the thread and than the thread's last `thread_read{key}` entry. Opening a thread with an unread reply writes that one entry in the log of the chat shown (`wsx chat read-thread <key> [--chat <name>]`, web `POST api/tasks/<project>/threads/<key>/read`, the TUI's `chat::mark_read`); nothing else is stored, no per-reply mark. Web: the Threads pill in the composer row counts every open thread (asks you and lead working, `thread::open_count`; the accent only while one asks) and opens the list on all of them, a row opens its thread. TUI: `T` lists, Enter opens, Esc returns. A task's To check thread (`task-<n>`, `thread::group_checks`) is listed too while an item is open (its state is asks you, kept over `set_states`) and, once all are decided, only when it has an unread reply; an owner message written in it quotes its newest item (`check`), so it stays in the thread.

### Volume of the main chat

What adds rows today (the replay's 452 main rows before), and what is done about each:

| Adds a row | Before (14 days) | Cut |
|---|---|---|
| Owner and lead messages | 148 | no: they are the conversation; a split reply puts its parts where they belong |
| Housekeeping lines `pruned: ...` | 149 of 186 lines | a run of them is one row, "(+N earlier)" |
| A task's event lines | 37 (folded since #589) | one row per task (unchanged) |
| Reminder posts "#N waits on you for 4 h" | 44, 36 of them reminders | a post about a task replaces that task's row: the newest only, so the age updates in place |
| Talked-to cards | 42 | no: each is a lead-to-lead exchange the owner may want to read |
| Notes (new conversation, stopped) | 20 | no |
| Quiet lead replies | 12 | no |
| Thread replies and asks | in the chat before | now in their threads; the root shows a bar |

A task's talk and asks live in the task's thread and sheet, with its one row in the chat.

**For you** and the owner-wait push open a thread at the asking row (`#/c/<chat>/thread/<root id>`, beside `#/c/<chat>/task/<n>` in `store.js`; the row marked as found). A task that waits opens its sheet, as today.

### Records

| Owner | Change |
|---|---|
| chat `log.jsonl` | none: `quote`, `to`, `asks`, `post` and `check` are already written |
| `chat_rows` | a row gets its thread root, derived; a task's event lines become its task row |
| Web | thread bar, thread sheet, thread chip, the asking row; route `#/c/<chat>/thread/<id>` |
| TUI | `Enter` on a row with a bar opens the thread; the task row opens the task |
| #580's plan | dropped: the task sheet as a thread, its composer, and `message.by` in task logs |

### Task 580's open questions, answered

| | Question | Answer |
|---|---|---|
| 1 | Build the task thread although it saves no tokens? | No. A task thread leaves 21 of 22 owner answers out of reach. The task row (**t**) keeps most of its row cut: 428 rows against 384. |
| 2 | A worker stops on a question: does the lead still try to answer first? | Yes, as today. When the lead pushes the question to you (`post`), that row asks, so it opens a thread. Your answer there reaches the lead, which adds it to the task. |
| 3 | `tasks.deploy.public: true`: what does the deploy wait for? | Only items already live and unanswered. A change that must be checked first is held and tried in its preview. |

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

## Verification

```sh
python3 -I docs/design/task-threads/measure.py --days 14 --until 1796353047788   # threads
python3 -I docs/design/task-threads/measure.py --until 1796202156253             # To check (task 580)
```

It reads the chat log, task logs, `checks.jsonl` and `deploys.jsonl`, writes nothing and prints counts. `--days`, `--tasks`, `--rows` and `--items` vary it.

### Threads: the last 14 days of the `wsx` chat, replayed

81 owner messages, 181 lead replies, 173 task event lines, 19 To check items. Question and answer pairs come from the record: `to`, `quote` and `check`. An ask and the owner's next message are paired by order (19 pairs), which assumes the owner answers in the ask's thread.

| Pairs in today's flat chat | Pairs | With other rows between | Task event lines between |
|---|---|---|---|
| The owner writes, the lead answers | 81 | 34 | 20 |
| The lead asks, the owner's next message | 19 | 8 | 31 |
| A row, the owner's reply quoting it | 10 | 8 | 62 |
| A To check item, its reply | 6 | 6 | 30 |

| 14 days | flat | a | b | c | a+b | b+c | a+c | a+b+c | **a+c+t** |
|---|---|---|---|---|---|---|---|---|---|
| Rows drawn in the main chat | 516 | 504 | 384 | 479 | 379 | 348 | 477 | 347 | 428 |
| Threads with a row after their start | 0 | 15 | 0 | 27 | 7 | 13 | 30 | 15 | 29 |
| **Owner answers: question in another view** | 0 | 0 | 7 | 0 | 7 | 1 | 0 | 1 | 0 |
| **Owner answers: other rows between** | 22 | 9 | 14 | 3 | 9 | 9 | 1 | 8 | 1 |
| **Owner answers out of reach (decides)** | 22 | 9 | 21 | 3 | 16 | 10 | 1 | 9 | **1** |
| Lead answers: in another view | 0 | 5 | 1 | 7 | 5 | 6 | 8 | 7 | 8 |
| Lead answers: other rows between | 34 | 28 | 20 | 23 | 17 | 16 | 22 | 15 | 14 |
| Owner changes view between two messages | 0 | 28 | 16 | 48 | 29 | 49 | 54 | 53 | 54 |
| Lead replies answering two places (wrong place) | 0 | 4 | 1 | 6 | 4 | 5 | 7 | 6 | 7 |

a: a reply opens a thread. b: a task is a thread (#580). c: a row that asks the owner is a thread. t: a task's event lines are one row.

**Decides: owner answers out of reach** (owner 6419: "ping pong on chat transcript to answer"), fewest first, ties by fewer rows. a+c and a+c+t both reach 1; a+c+t draws 49 fewer rows. The 7-day window (`--days 7`) ranks the same: 14 → 1, rows 291 → 256.

- **The cost:** the owner changes view between two messages 54 times in 80, against 0 today. A thread that asks surfaces at the end, so the owner answers from there and the main chat stays where it was.
- **The built rule** is replayed by wsx-core itself: the example `cargo run -q -p wsx-core --example chat_threads -- <chat folder> <since ms> <until ms>` prints the window's rows with each row's `thread`, and `measure.py --built` counts a `built` column from them instead of the Python `place`. Same window: owner answers out of reach **2** (a+c+t modelled 1), rows drawn 441 (428), owner view changes 54 (54), lead answers in two views 14 (8). Of the 2, one is the owner answering a To check item right after an unrelated ask, which `pairs` counts as that ask's answer. The lead's 14: a reply to events stays in the chat, while the model put it in the task's row.
- The first build let an unquoted owner message answer any open ask; old warn posts (`#561 waits on you`) stayed open for hours and took unrelated messages (4 out of reach). It joins only the ask right before it now, as the model did.
- Dropped (task 602, the owner's bug report in the kaos chat: a message written in the main chat was taken into a thread): rule **a** places nothing now. A message is where the owner wrote it; with no quote that is the main chat. The numbers above were counted with it.
- Method: the replay's flat column draws 516 rows; wsx-core's `chat_rows` copy in the script draws 516 for the same window. Every thread with replies keeps its row in the main chat, also after its ask is answered, so a and c rows are an upper bound.
- The first run decided on all pairs together and gave 44–47 for every rule. The owner's side was split out because the request is about answering. The lead's side is in the table.
- Not modelled: the owner writing in the main chat after an ask instead of in its thread. Each such message is one more answer out of reach.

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

## Built

| | Where |
|---|---|
| Rule | `crates/wsx-core/src/task/thread.rs` (`place`, `split_reply`, `set_states`, `mark_unread`, `listed`, `in_main`, `rows_of`, `bars`, `fold_tasks`), run at the end of `chat::chat_rows` (`mark_unread` in `chat::page`); a row's `thread` is its root's key, a root has `thread_state` and `unread` |
| Proof | `crates/wsx-core/tests/chat_threads.rs` (the three cases on one log), `crates/wsx/src/task_chat.rs` test (the TUI opens a bar's thread, Esc returns), `measure.py --built` |
| Web | `threads.js`: the bar with the thread's state and an unread dot, the Threads pill and list (the server's `thread::listed`; opening an unread thread posts `api/tasks/<project>/threads/<key>/read`), the thread sheet with its own composer (beside the chat at ≥ 900 px, over it on a phone), route `#/c/<chat>/thread/<row key>`; For you, the chat's For you tray and the ask and warn pushes open it |
| TUI | a bar under a root (`↳ asks you · 2 replies · ...`, a dot when unread) is a link (`[`/`]`, Enter); `T` lists the threads (`thread::listed`), Enter opens one; the thread shows in place of the chat, `<chat> › Thread`; Esc goes back; Enter on an open question opens its thread |
| Not built | a `message <id>` mention as a thread chip in words; a To check item's thread in the TUI (its replies stay in the chat there, as the item is no chat row) |

Captures of the first build (before 6685: the open ask moved to the chat's end; the current ones are in [task-asks/README.md](task-asks/README.md) "Built, and what the replay says") on a staged log ([stage-built.py](task-threads/stage-built.py), [capture-built.mjs](task-threads/capture-built.mjs)):

| Screen | 390 px | 1280 px |
|---|---|---|
| The chat: a root's bar, the thread's open ask last | ![](task-threads/built/chat-390-dark.png) [light](task-threads/built/chat-390-light.png) | [dark](task-threads/built/chat-1280-dark.png), [light](task-threads/built/chat-1280-light.png) |
| A thread opened from its bar | ![](task-threads/built/thread-390-dark.png) [light](task-threads/built/thread-390-light.png) | [dark](task-threads/built/thread-1280-dark.png), [light](task-threads/built/thread-1280-light.png) |
| For you: Reply on a question opens its thread | ![](task-threads/built/foryou-390-dark.png) [light](task-threads/built/foryou-390-light.png) | [dark](task-threads/built/foryou-1280-dark.png), [light](task-threads/built/foryou-1280-light.png) |

## Mockups

`node docs/design/task-threads/render.mjs` draws them with the client's `app.css`, bubbles, composer, task chip and For you rows; [mock.js](task-threads/mock.js) composes the screens, [mock.css](task-threads/mock.css) holds the new styles.

| Screen | 390 px | 1280 px |
|---|---|---|
| The main chat after the owner replied to the lead's question: its bar, and the ask at the end | ![](task-threads/chat-390-dark.png) [light](task-threads/chat-390-light.png) | [dark](task-threads/chat-1280-dark.png), [light](task-threads/chat-1280-light.png) |
| The thread it opens, at the lead's new ask | ![](task-threads/thread-390-dark.png) [light](task-threads/thread-390-light.png) | [dark](task-threads/thread-1280-dark.png), [light](task-threads/thread-1280-light.png) |
| The main chat mentioning the thread and a task | ![](task-threads/mention-390-dark.png) [light](task-threads/mention-390-light.png) | [dark](task-threads/mention-1280-dark.png), [light](task-threads/mention-1280-light.png) |
| For you: the tapped ask opens its thread | ![](task-threads/foryou-390-dark.png) [light](task-threads/foryou-390-light.png) | [dark](task-threads/foryou-1280-dark.png), [light](task-threads/foryou-1280-light.png) |

## Decisions

The owner approved the three recommendations on 2026-12-06 (wsx 6553: "do everything here approved for the thread").

| | Question | Decision |
|---|---|---|
| 1 | Rule a+c+t (1 answer out of reach, 428 rows) or a+b+c (9 out of reach, 347 rows, task talk in threads)? | a+c+t: the request is the answering; the task row already gives most of the row cut. |
| 2 | A thread that asks: one row that moves to the chat's end, or one line added at each ask? | One row that moves: the chat grows by no row per ask. |
| 3 | Open a thread beside the chat at 1280 px, or over it? | Beside it at 1280 px; over it on a phone. |
