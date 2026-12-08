# A chat's timeline reads like a chat

Status: proposed (#620). Nothing is built. The owner: "최대한 채팅처럼 보이게 해줘봐".

The timeline keeps the messages, and a task row only when the task needs the owner. Web and TUI
show the same rows. Everything removed stays in `log.jsonl`, for the lead, `wsx chat read` and
search.

## Pictures

`today` is the built web and TUI. `after` is a mockup: the same chats with the removed lines left
out and the paused header drawn in. Both use a fixture wsx; its words stand in for the real chats',
which a task worker cannot read.

| | today | after |
|---|---|---|
| kaos, 390 px | ![kaos today, phone](kaos-today-390.png) | ![kaos after, phone](kaos-after-390.png) |
| wsx, 390 px | ![wsx today, phone](wsx-today-390.png) | ![wsx after, phone](wsx-after-390.png) |
| kaos, 1280 px | ![kaos today, desktop](kaos-today-1280.png) | ![kaos after, desktop](kaos-after-1280.png) |
| wsx, 1280 px | ![wsx today, desktop](wsx-today-1280.png) | ![wsx after, desktop](wsx-after-1280.png) |
| kaos, TUI 80 | ![kaos today, TUI 80](kaos-today-tui-80.png) | ![kaos after, TUI 80](kaos-after-tui-80.png) |
| wsx, TUI 80 | ![wsx today, TUI 80](wsx-today-tui-80.png) | ![wsx after, TUI 80](wsx-after-tui-80.png) |
| kaos, TUI 160 | ![kaos today, TUI 160](kaos-today-tui-160.png) | ![kaos after, TUI 160](kaos-after-tui-160.png) |
| wsx, TUI 160 | ![wsx today, TUI 160](wsx-today-tui-160.png) | ![wsx after, TUI 160](wsx-after-tui-160.png) |

## Every row kind

### Messages

| Row | Today | After | Why |
|---|---|---|---|
| Your message | bubble | same | the chat |
| The lead's reply | bubble | same | the chat |
| Another chat's message | bubble | same | the chat |
| A post wsx writes in the lead's name: a reminder, `wsx task post`, a digest, "turn failed" | bubble | same | written for you |
| The lead's report after a check-in or routine about one task | inside the task's thread, under a bare `#9` row | **bubble in the chat**; the bare row goes | it is the lead telling you |
| The lead's quiet note (a reply to events or to another chat): "nothing for you yet" | muted line | **removed** (choice 1) | the lead's own work |
| `Talked to <chat>` card | one folded card | same (choice 2) | leads talking, already one line |

### Tasks

| Row | Today | After | Why |
|---|---|---|---|
| A task that waits for you (answer, land, failed) | outlined row | same: the one task row | needs you |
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
| `Falcon stopped: <reason>`, `stopped 3 times` | red note | header `stopped` (as today); the red note **only while it is stopped**, and not for your own Stop | the reason may need you |
| Fork lines: `Forked to`, `Forked from`, `Fork … undone`, `Not forked … say it again` | note | same | your own action; the last one needs you |
| An older thread's first words | line | same | the way into your thread |

On a phone the header's second line reads `paused until 13:30` alone, in place of the lead's name
and model: beside them it is cut. The TUI's one-line header keeps the name and replaces the model.

```mermaid
stateDiagram-v2
    running --> paused: usage limit (header "paused until 13:30")
    paused --> running: limit lifts (header back to lead and model)
    running --> stopped: turn fails (header "stopped", one red note)
    stopped --> running: next turn starts (both go)
```

## Choices

1. The lead's quiet notes: remove (proposed), or keep them as muted lines.
2. `Talked to <chat>` cards: keep (proposed), or remove.

## The build, once agreed

- The core row builder alone decides (`chat_rows`, `crates/wsx-core/src/task/chat.rs`); web and
  TUI draw what it gives. It also gives the header its pause or stop.
- Plain `wsx chat read` prints these rows too, so it asks the builder for all of them.
- The web's "got an answer" lines (`resolutions`), the `N updates` fold, the hold folding and the
  pruned folding are deleted with their CSS.
- A routine's "show the last run" goes to the lead's message about it, not to the removed line.
- Proof: a unit test at `chat_rows` (check-in, got an answer, new conversation, paused, resumed give
  no row, and the pause while it lasts); a web and a TUI test that the header says
  `paused until <time>`; these pictures again from the build.

Pictures: `node docs/design/chat-timeline/render.mjs` (see its first lines).
