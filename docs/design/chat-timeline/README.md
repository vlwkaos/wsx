# A chat reads like a chat

Status: proposed (#620). Nothing is built. The owner: "최대한 채팅처럼 보이게 해줘봐", then "for you랑
쓰레드랑 조금 겹치는거같은데", "너무 색이 많고", "딱 필요한 상태만 정확히".

1. The timeline keeps the messages, and a task row only when the task needs you.
2. For you is a filter of Threads, not a second list.
3. A task shows one of four states, by whose move it is.
4. One colour, for your turn only.

Web and TUI show the same. Everything removed stays in `log.jsonl`, for the lead, `wsx chat read`
and search.

## Pictures

`today` is the built web and TUI. `after` is a mockup: those screens with the removed lines and
colours left out and the new lists drawn over them. Both use a fixture wsx; its words stand in for
the real chats', which a task worker cannot read.

### The chats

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

### For you and Threads

| | today | after |
|---|---|---|
| For you, 390 px | ![For you today, 390 px](foryou-today-390.png) | ![For you after, 390 px](foryou-after-390.png) |
| a chat's Threads, 390 px | ![a chat's Threads today, 390 px](threads-today-390.png) | ![a chat's Threads after, 390 px](threads-after-390.png) |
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

Each thread has one state: `Your turn`, `Lead working` or `Done`. A task's thread says the task's
word instead (section 3), so no row carries two. For you is the threads where it is your move:
`Your turn` and `Stopped`.

| Today | After |
|---|---|
| For you page: its own rows (task needs, approvals, open questions, To check), by chat | the Threads list with the `For you` filter on, by chat; each item is its thread |
| Approve / Deny and Reply / Dismiss on the For you row | inside the thread: one tap more |
| A chat has a For you pill and a Threads pill (6 and 4 of nearly the same things) | one Threads pill; its count is your turns, in the one colour |
| `All`: what Threads lists | the same threads: your turn, unread, lead working |
| `6 wait for you · Open For you` on top of Tasks; those tasks are not in Tasks | Tasks lists every open task |
| TUI: items pinned over the composer, acted on there | gone: the header says `6 for you`, `T` opens them, the keys work in the thread |
| Home's For you row, TUI's For you tab | open the filtered list (`f` switches to All in the TUI) |

An approval or a question with no thread yet gets one, rooted at the lead's message that asked.

## 3. Four task states

One wording in web, TUI and CLI, from `task::status` (`crates/wsx-core/src/task/status.rs`).

| Shown | Means | Covers today |
|---|---|---|
| `Your turn` | needs your answer, check or approval | waiting on you, ready held for you, approvals |
| `In progress` | wsx is on it | working, checking, ready under review or with the lead, waiting on another task, the queue, load, the usage limit, disk |
| `Stopped` | the lead could not fix it | failed or stuck, only once the lead has tried |
| `Live` | on main and deployed | landed (and deployed) |

```mermaid
stateDiagram-v2
    progress: In progress
    yours: Your turn
    progress --> yours: it waits on you (Holder::Owner)
    yours --> progress: you answer, check or approve
    progress --> Stopped: failed or stuck, and the lead's turn about it ended
    Stopped --> progress: it gets new work
    progress --> Live: landed and in the last deploy
```

- `Stopped`: until the lead's turn that got the news has ended, a failed task reads `In progress`.
  With no chat to try, it is `Stopped` at once.
- `Live`: landed but not yet deployed is `In progress`; a project that deploys nothing, or a task
  that only delivered files, is `Live` once done.
- Closed tasks leave the lists.
- Why a task waits (`Waiting for #620 to land · same files`) shows only in its thread and on its
  page; `wsx task status` and the lead's events keep the sentence.

## 4. One colour, for your turn only

Yellow in the web (`--color-attention`), sand in the TUI (`theme::IDLE`).

### Web (`app.css`)

| Today | After |
|---|---|
| the card that asks you: yellow border and `Asks you` | **stays**, `Your turn` or `Stopped` |
| `Needs you: …` tag under a reply: yellow | **stays**, `Your turn: …` |
| a lead's question: accent border | plain message |
| a message wsx posted (digest, `wsx task post`): blue border | plain message |
| `Warn` post: yellow border and word | plain message, no word |
| `Bad` post: red border and word | plain message, no word: the text says what failed |
| green / yellow / grey dot on every `#n` | no dot |
| state chips on muted rows (green `landed`, red `1 of 3 checks`) | gone with the rows; the task page says it in plain text |
| thread bar: yellow asks, green working, accent done | yellow only for your turn |
| chat's name on Home in accent when it asks | in the one colour |
| unread dot (chat on Home, thread bar): accent | the text's colour |
| Tasks icon (pill, Home row): green | grey |
| lead typing dot, running pulse: green | grey; the motion says it |
| names of other chats' leads: four colours | the text's colour; the name says who |
| task page and sheet: status in green, yellow, red | plain words; your turn and stopped in the one colour |
| Routines pill: red after a failed run, yellow with a finding | grey; the list says it |

Stays, not a task or chat state: the accent on links, Send, focus and selection; red on errors and
on Deny / Fail buttons; code colours; usage meters; the Sessions list's agent dots.

### TUI (`ui/theme.rs`)

| Today | After |
|---|---|
| waiting task's row `asks you` (sand) | **stays**, `Your turn` or `Stopped` |
| `Needs you: a1` (red) | `Your turn: a1` (sand) |
| bar beside a question (blue), a wsx post (purple), warn (orange), bad (red) | no bar, no `warn` word |
| names: you blue, lead teal, other chats sand | bold text colour |
| thread state: asks sand, working green, done blue | sand only for your turn |
| `#620 working` (green) and other state words | rows gone |
| pinned items: sand, red approval, blue `asks` | gone (section 2) |
| For you marks `!` `?` orange, `✓` blue | the state word |
| chat list marks `…2 !5 ✓1` | `…2` and one count of your turns, in sand |
| task view: red waiting/failed, teal ready, green working | plain; your turn and stopped in sand |
| routines: green, red dots | plain; the words say it |
| `typing…` (green) | grey |

Stays: blue on links and selection; red and orange on errors and `(y/n)` questions.

## Choices

Proposed first.

1. Approve / Deny: only in the thread (as asked), or also on the For you row.
2. The lead's quiet notes: remove, or keep as muted lines.
3. `Talked to <chat>` cards: keep, or remove.

## The build, once agreed

- Core decides, web and TUI draw: `chat_rows` the rows and the header's pause or stop; `needs.rs` and
  `thread.rs` each thread's state and the For you set; `status.rs` the four words.
- Plain `wsx chat read` prints these rows too, so it asks the builder for all of them.
- Deleted with their CSS: the "got an answer" lines (`resolutions`), the `N updates` fold, the hold
  and pruned folding, the For you page's own rows, the For you pill, the TUI's pinned items.
- A routine's "show the last run" goes to the lead's message about it.
- Proof: unit tests at `chat_rows` (upkeep gives no row; the pause while it lasts), at the For you
  set (a need, an approval, a question, a To check item each as one thread) and at `status` (each
  holder gives one of the four words); a web and a TUI test that the header says
  `paused until <time>`; these pictures again from the build.

Pictures: `node docs/design/chat-timeline/render.mjs` (see its first lines).
