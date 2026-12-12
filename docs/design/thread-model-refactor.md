# One thread model (#637)

Status: building, owner 7519. Rules: places and quotes are stored (chat-places.md); the chat is two places and one list; an ask, its buttons and its Your turn have one home (`ask-one-home-structure`). No screen changes. The stored log does not change; `chat_migrate` stays, it reads logs of released wsx.

## Target: one owner per concern

| Concern | Owner | Replaces |
|---|---|---|
| Place, quote | stored `Thread`, `Quote` (`compose_reply` writes) | done in #630 |
| Message state | `thread::message_states`, laid by the server | the web's `states[row.id]` re-lay |
| Thread state, life, unread, last line | stays as built: set in two phases, `page` (log) then `arrange` (asks, tasks); a `ThreadView` was not built (see Open) | none |
| Task root | `thread::follow_tasks` (one naming) | `name_root` in two places |
| Ask | `AskKind::card`, an exhaustive `match AskKind` | `mark_asks` special cases |
| Row kind | `RowKind` with `Need`, `Ask`, `Check`, set by the server | kinds the web derived (`bubbles.js`) |

## Duplicates and what replaces them

| Where | Replaced by | Step |
|---|---|---|
| `name_root` (`thread.rs`), called from `chat::title_tasks` and `task_roots` | `follow_tasks` names every row; a made root says `task.name()` | 1 |
| `follow_tasks` in `read_for` and in the web's `threads_and_feed`, `title_tasks` only in `read_for` | one `follow_tasks(rows, words, tasks)` | 1 |
| `mark_asks` makes root and `ask-<key>-<n>` rows by kind | `AskKind::card` says where each ask is drawn | 2 |
| `bubbles.js` finds the row a mark replaces (`findLastIndex`) and derives `need`/`ask` | the mark carries `kind`; the web merges by key, a task's root over the task's line | 2, 3 |
| `thread_state` set in `set_states`, `mark_asks`, `task_roots`, `follow_tasks`, `set_states_but_asking`, and the web | kept: two phases need different inputs (see Open); `follow_tasks`' change is a tested contract | 4, not built |
| `set_life` `Last` and `feed::of_chat` pick the newest said line twice | kept on purpose: the feed leaves out the owner's words, the list shows them | – |
| `threads.js` `threadsOf`/`rowsOf` copy `in_main`/`rows_of`/`bars` | the Threads list already reads the server's `threads` only (`Reservoir`); these two sort the rows the browser holds for the main chat and a thread's page, so they stay unless the lead says otherwise | 5, not built |

## Steps (each a commit with its checks green)

| # | Change | Proof | State |
|---|---|---|---|
| 1 | this doc; one `follow_tasks`, no `name_root` | crate tests; dump diff empty | built |
| 2 | `AskKind::card` (exhaustive); `RowKind` `Need`/`Ask`/`Check` on the mark | crate tests; dump diff: only the kind of marks | built |
| 3 | web merges marks by key (a task's root over the task's line: held rows may be older than the server's window, so no key names it); no derived kind | `.mjs` tests; old and new `conversation` over the dump: 0 differences | built |
| 4 | one `ThreadView` for the thread-level fields of a root | dump diff | not built: waits for the lead (see below) |
| 5 | `threadsOf`/`rowsOf` removed | `.mjs` tests | not built: waits for the lead (see below) |
| 6 | docs | docs | built for 1-3 |

Open: the thread-level fields (`thread_state`, `unread`, `life`, `last`, `word`) are set in two phases that cannot merge: `page` has the log (state from replies, unread) but no asks or tasks; `arrange` has asks, tasks and words but no log. Grouping them in one struct moves fields and deletes no setter. The web's `threadsOf`/`rowsOf` sort rows the browser holds across reads (up to 400, or an older window after a jump), which the server's newest window cannot name; the Threads list itself already reads `threads`. The same holds for a task's root over its line (step 3). `feed::of_chat` and `Last` differ on purpose (the feed leaves out the owner's words, the list shows them).

Proof against real logs: a test-only dump prints the page rows, marks, threads and feed of copies of the `wsx`, `iam-studio` and `web-income` logs, with the log's open questions as asks and its task numbers as tasks; each step's dump is diffed against the step before and only the moves the step names may differ.
