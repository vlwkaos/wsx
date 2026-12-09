# A chat reads like a chat

Status: proposed (#620). Nothing is built. The owner: "최대한 채팅처럼 보이게 해줘봐", then "for you랑
쓰레드랑 조금 겹치는거같은데", "너무 색이 많고", "딱 필요한 상태만 정확히", and wsx 7183, 7184.

1. The timeline keeps the messages, and a task row only when the task needs you.
2. For you is a filter of Threads, not a second list.
3. Every count is your turns, and drops with your answer.
4. A task's row and thread show its step, as a small grey chip.
5. One grey, and nothing said twice.
6. A task shows one of four words, and one colour marks your turn only.

Web and TUI show the same. Everything removed stays in `log.jsonl`, for the lead, `wsx chat read`
and search. The four words and one list of asks are built ([owner-state](../owner-state/README.md)
steps 1-4); this page is the screens (its step 5) and the three asks of wsx 7183, 7184.

## Pictures

`today` is main's web and TUI (96e41917). `after` is a mockup: those screens edited by the scripts,
no product code. Both use a fixture wsx; its words stand in for the real chats', which a task worker
cannot read.

### The chats (also the grey text, before and after)

| | today | after |
|---|---|---|
| kaos, 390 px | ![kaos today, 390 px](kaos-today-390.png) | ![kaos after, 390 px](kaos-after-390.png) |
| wsx, 390 px | ![wsx today, 390 px](wsx-today-390.png) | ![wsx after, 390 px](wsx-after-390.png) |
| kaos, 1280 px | ![kaos today, 1280 px](kaos-today-1280.png) | ![kaos after, 1280 px](kaos-after-1280.png) |
| wsx, 1280 px | ![wsx today, 1280 px](wsx-today-1280.png) | ![wsx after, 1280 px](wsx-after-1280.png) |
| kaos, TUI 80 | ![kaos today, TUI 80](kaos-today-tui-80.png) | ![kaos after, TUI 80](kaos-after-tui-80.png) |
| wsx, TUI 80 | ![wsx today, TUI 80](wsx-today-tui-80.png) | ![wsx after, TUI 80](wsx-after-tui-80.png) |
| kaos, TUI 160 | ![kaos today, TUI 160](kaos-today-tui-160.png) | ![kaos after, TUI 160](kaos-after-tui-160.png) |
| wsx, TUI 160 | ![wsx today, TUI 160](wsx-today-tui-160.png) | ![wsx after, TUI 160](wsx-after-tui-160.png) |

### The count, when you answer

| | today | after |
|---|---|---|
| before your answer | ![6 before the answer](asked-today-390.png) | ![6 before the answer, mockup](asked-after-390.png) |
| after it | ![still 6 after the answer](answered-today-390.png) | ![5 after the answer](answered-after-390.png) |
| after it, TUI 80 | ![TUI still 6](answered-today-tui-80.png) | ![TUI 5 for you](answered-after-tui-80.png) |

### For you, Threads and a task's thread

| | today | after |
|---|---|---|
| For you, 390 px | ![For you today, 390 px](foryou-today-390.png) | ![For you after, 390 px](foryou-after-390.png) |
| a chat's Threads, 390 px | ![a chat's Threads today, 390 px](threads-today-390.png) | ![a chat's Threads after, 390 px](threads-after-390.png) |
| #617's thread, 390 px | ![a thread today, 390 px](thread-today-390.png) | ![a thread after, 390 px](thread-after-390.png) |
| #617's thread, TUI 80 | ![a thread today, TUI 80](thread-today-tui-80.png) | ![a thread after, TUI 80](thread-after-tui-80.png) |
| For you, 1280 px | ![For you today, 1280 px](foryou-today-1280.png) | ![For you after, 1280 px](foryou-after-1280.png) |
| For you, TUI 80 | ![For you today, TUI 80](foryou-today-tui-80.png) | ![For you after, TUI 80](foryou-after-tui-80.png) |
| For you, TUI 160 | ![For you today, TUI 160](foryou-today-tui-160.png) | ![For you after, TUI 160](foryou-after-tui-160.png) |

### Tasks

| | today | after |
|---|---|---|
| Tasks, 390 px | ![Tasks today, 390 px](tasks-today-390.png) | ![Tasks after, 390 px](tasks-after-390.png) |
| Tasks, 1280 px | ![Tasks today, 1280 px](tasks-today-1280.png) | ![Tasks after, 1280 px](tasks-after-1280.png) |
| Tasks, TUI 80 | ![Tasks today, TUI 80](tasks-today-tui-80.png) | ![Tasks after, TUI 80](tasks-after-tui-80.png) |
| Tasks, TUI 160 | ![Tasks today, TUI 160](tasks-today-tui-160.png) | ![Tasks after, TUI 160](tasks-after-tui-160.png) |

## 1. The timeline: every row kind

### Messages

| Row | Today | After | Why |
|---|---|---|---|
| Your message | bubble | same | the chat |
| The lead's reply | bubble | same | the chat |
| Another chat's message | bubble | same | the chat |
| A post wsx writes in the lead's name: a reminder, `wsx task post`, a digest, "turn failed" | bubble | same | written for you |
| The lead's report after a check-in or routine about one task | inside the task's thread, under a bare `#9` row | **bubble in the chat**; the bare row goes | it is the lead telling you |
| The lead's quiet note (a reply to events or to another chat): "nothing for you yet" | muted line | **removed** (choice 2) | the lead's own work |
| `Talked to <chat>` card | one folded card | same (choice 3) | leads talking, already one line |

### Tasks

| Row | Today | After | Why |
|---|---|---|---|
| A task that waits for you (answer, land, failed) | outlined row, `Asks you` | same row, `Your turn` or `Stopped` | needs you |
| `#5 · 2 to check` | row with its thread | while items are open; later only if you wrote in its thread | needs you |
| `#620 working`, `#617 waiting`, `#9 stalled` | one line per task | **removed** | status for its own sake |
| `#610 landed` and what changed | line | **removed** | the lead says what matters |
| `#9 got an answer` (web) | line | **removed** | repeats the lead |
| `#9 was closed`, `… and discarded` (web) | line | **removed** | status |
| `#9 failed a check; #12 fixes it` (web) | line | **removed** | the check item says it |
| `Approved land #611`, `Denied …`, `Dropped …` | line | **removed** | your own tap, or the lead's to handle |
| `Run a3 exit 0: …` | line | **lead only** | the lead reports the result |

### wsx's upkeep

| Row | Today | After | Why |
|---|---|---|---|
| `release of … succeeded`, `deploy of … failed (exit 1)` | line | **lead only** | the lead fixes a red deploy and says so |
| A check that fails on main, after a land or in several tasks; a stricter contract | line | **lead only** | the lead's to fix |
| `check-in: …` | line | **lead only** | the lead's reminder to itself |
| `routine <name> …` result | line | **lead only**; its post stays | the lead reads it |
| `pruned: …` | line, folded | **removed** | housekeeping |
| An idle chat to close; a closed chat's tasks handed over; events a chat did not take | line | **lead only** | addressed to the lead |
| `N updates` fold (web) | fold | **removed** | nothing left to fold |

### The lead's state

| Row | Today | After | Why |
|---|---|---|---|
| `New conversation: …` | note | **removed** | upkeep |
| `Falcon paused: usage limit, resumes at 13:30 (no stand-in …)` | line | **header: `paused until 13:30`** while it lasts | matters only now |
| `Falcon resumed`, `paused 3 times` | line | **removed** | the header clears |
| `Falcon stopped: <reason>`, `stopped 3 times` | red note | header `stopped`; the note **only while it is stopped**, and not for your own Stop; both in the one colour, not red | the reason may need you |
| Fork lines: `Forked to`, `Forked from`, `Fork … undone`, `Not forked … say it again` | note | same | your own action; the last one needs you |
| An older thread's first words | line | same | the way into your thread |

On a phone the header's second line reads `paused until 13:30` alone, in place of the lead's name
and model: beside them it is cut. The TUI's one-line header keeps the name and replaces the model.

```mermaid
stateDiagram-v2
    running --> paused: usage limit (header "paused until 13:30")
    paused --> running: limit lifts (header back to lead and model)
    running --> stopped: turn fails (header "stopped", one note)
    stopped --> running: next turn starts (both go)
```

## 2. For you is a filter of Threads

For you is the threads whose word is `Your turn` (a stopped task's too, shown as `Stopped`).

| Today | After |
|---|---|
| For you page: its own rows, by chat | the Threads list with the `For you` filter on, by chat |
| Approve / Deny and Reply / Dismiss on the For you row | inside the thread only (wsx 7125, 6638: never two places) |
| A chat has a For you pill and a Threads pill | one Threads pill; its count is your turns |
| `6 wait for you · Open For you` on top of Tasks; those tasks are not in Tasks | Tasks lists every open task |
| TUI: items pinned over the composer, acted on there | gone: the header says `5 for you`, `T` opens them, the keys work in the thread |
| Home's For you row, TUI's For you tab | open the filtered list (`f` switches to All in the TUI) |

## 3. The count is your turns

Today the Threads number is the length of `thread::listed`, which also holds threads the lead is
working on and unread ones. So your answer leaves it as it was (picture: still 6).

```mermaid
stateDiagram-v2
    yours: Your turn (counted)
    working: Lead working (not counted)
    done: Done (not counted)
    yours --> working: Reply, Fail, Try again, Land
    yours --> done: Pass, Approve, Deny, Dismiss
    working --> yours: the lead asks again
    working --> done: the lead answers or the task lands
```

- One number everywhere: Threads pill and header, For you, Home, TUI `5 for you`. It is wsx-core's
  count of asks (`ChatCounts.turns`), not the list's length. `All` still lists the rest.
- It drops in the same draw as your tap or send: the page and the TUI take the ask out themselves,
  and the next `tasks` read confirms it.
- A reply to a task's ask must close it in core. Today a stopped, held or asking task stays your
  turn until the task itself moves: `needs.rs` reads no message of yours for it (read, not tested).

## 4. The step chip

On a task's waiting row, For you and Threads rows, the Tasks list and its thread. Small, grey, no
colour of its own.

| The task | Chip | From |
|---|---|---|
| runs or waits in a workflow step, or stopped in one | the step's name: `plan`, `build`, `review` | `record.steps[record.step].name` |
| runs checks or waits for the check slot | `checks` | state `checking` |
| is ready and will land by itself (queue, behind another task) | `landing` | state `ready`, not your turn |
| is yours to Land, landed or closed; a project with no steps | none | |

## 5. One grey, nothing said twice

Web: one size (`--font-size-sm`) and one colour (`--color-muted`), no box around a line. TUI:
`TEXT_MUTED` only; `TEXT_SUBTLE` stays for rules and borders.

| Today | After |
|---|---|
| a name above a run and a time under it | one line above: `Rowan · 11:24`; yours: the time |
| `(lead)` after the name on every run | in the chat's header only |
| waiting row: word, files, title, age, and a hold note under what to do | word, title, step; the rest in the thread |
| `stopped: it failed` over the word | `it failed` over `Stopped` |
| thread bar: state, reply count, writer, words, age, in a box | state and newest words |
| an approval's tag, then a thread bar saying the same | one line |
| `Your turn` on every row of For you | only `Stopped` is said |
| Tasks row: `Working on build (2 of 3) · build 2/3 · frees #616 · into main · opus` | `In progress` and the chip |
| TUI thread: the ask's words twice | once |

## 6. Four words, one colour

The words are built (`needs::Word`): `Your turn`, `In progress`, `Stopped`, `Live`. Left to do:
lists say the word, and why a task waits shows only in its thread and on its page. The TUI says them
with the same capitals.

Colour: yellow in the web (`--color-attention`), sand in the TUI (`theme::IDLE`), for your turn only.

### Web (`app.css`)

| Today | After |
|---|---|
| the card that asks you: yellow border and word | **stays** |
| `Your turn: …` tag under a reply | **stays** |
| a lead's question: accent border | plain message |
| a message wsx posted (digest, `wsx task post`): blue border | plain message |
| `Warn` post: yellow border and word; `Bad`: red | plain message, no word: the text says it |
| green / yellow / grey dot on every `#n` | no dot |
| state chips on muted rows | gone with the rows |
| thread bar: yellow asks, green working, accent done | yellow only for your turn |
| chat's name on Home in accent when it asks | in the one colour |
| unread dot: accent | the text's colour |
| Tasks icon, lead typing dot, running pulse: green | grey; the motion says it |
| names of other chats' leads: four colours | the text's colour |
| task page and sheet: status in green, yellow, red | plain words; your turn and stopped in the one colour |
| Routines pill: red after a failed run, yellow with a finding | grey; the list says it |

Stays, not a task or chat state: the accent on links, Send, focus and selection; red on errors and
on Deny / Fail buttons; code colours; usage meters; the Sessions list's agent dots.

### TUI (`ui/theme.rs`)

| Today | After |
|---|---|
| waiting task's row (sand) | **stays**, `Your turn` or `Stopped` |
| `Your turn: a1` (red) | part of the thread's line (sand) |
| bar beside a question (blue), a wsx post (purple), warn (orange), bad (red) | no bar, no `warn` word |
| names: you blue, lead teal, other chats sand | bold text colour |
| thread state: asks sand, working green, done blue | sand only for your turn |
| pinned items: sand, red approval, blue `asks` | gone (section 2) |
| For you marks `!` `?` orange, `✓` blue | the word |
| chat list marks `…2 !5 ✓1` | `…2` and one count of your turns, in sand |
| task view: red waiting/failed, teal ready, green working | plain; your turn and stopped in sand |
| routines: green, red dots | plain; the words say it |
| `typing…` (green) | grey |

Stays: blue on links and selection; red and orange on errors and `(y/n)` questions.

## Choices

Proposed first.

1. The lead's quiet notes: remove, or keep as muted lines.
2. `Talked to <chat>` cards: keep, or remove.

## The build, once agreed

- Core decides, web and TUI draw: `chat_rows` the rows and the header's pause or stop; `needs.rs`
  the For you set and the count; `status.rs` the word and the chip.
- Plain `wsx chat read` prints these rows too, so it asks the builder for all of them.
- Deleted with their CSS: the "got an answer" lines (`resolutions`), the `N updates` fold, the hold
  and pruned folding, the For you page's own rows, the For you pill, the TUI's pinned items.
- A routine's "show the last run" goes to the lead's message about it.
- Proof: wsx-core tests at `chat_rows` (upkeep gives no row; the pause while it lasts), at the count
  (answering a `Your turn` thread takes it out: Pass, Fail, Reply, Land) and at `status` (each
  state gives its chip); a web and a TUI test that the header says `paused until <time>`; these
  pictures again from the build.

Pictures: `node docs/design/chat-timeline/render.mjs` (see its first lines).
