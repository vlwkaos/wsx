# One thread model (#637)

Status: built as far as steps 1-3 and 6; 4 and 5 dropped, owner 7519. Rules: places and quotes are stored (chat-places.md); the chat is two places and one list; an ask, its buttons and its Your turn have one home (`ask-one-home-structure`). No screen changes. The stored log does not change; `chat_migrate` stays, it reads logs of released wsx.

## Target: one owner per concern

| Concern | Owner | Replaces |
|---|---|---|
| Place, quote | stored `Thread`, `Quote` (`compose_reply` writes) | done in #630 |
| Message state | `thread::message_states`, laid by the server | the web's `states[row.id]` re-lay |
| Thread state, life, unread, last line | stays as built: set in two phases, `page` (log) then `arrange` (asks, tasks); dropped as a step (see Dropped) | none |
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
| `thread_state` set in `set_states`, `mark_asks`, `task_roots`, `follow_tasks`, `set_states_but_asking`, and the web | kept: the web's non-newest windows need a state with no asks or tasks (see Dropped); `follow_tasks`' change is a tested contract | 4, dropped |
| `set_life` `Last` and `feed::of_chat` pick the newest said line twice | kept on purpose: the feed leaves out the owner's words, the list shows them | – |
| `threads.js` `threadsOf`/`rowsOf` copy `in_main`/`rows_of`/`bars` | the Threads list already reads the server's `threads` only (`Reservoir`); these two order rows only the browser holds, for the main chat and a thread's page: client work, not a second owner | 5, dropped |

## Steps (each a commit with its checks green)

| # | Change | Proof | State |
|---|---|---|---|
| 1 | this doc; one `follow_tasks`, no `name_root` | crate tests; dump diff empty | built |
| 2 | `AskKind::card` (exhaustive); `RowKind` `Need`/`Ask`/`Check` on the mark | crate tests; dump diff: only the kind of marks | built |
| 3 | web merges marks by key (a task's root over the task's line: held rows may be older than the server's window, so no key names it); no derived kind | `.mjs` tests; old and new `conversation` over the dump: 0 differences | built |
| 4 | one `ThreadView` for the thread-level fields of a root | dump diff | dropped (see below) |
| 5 | `threadsOf`/`rowsOf` removed | `.mjs` tests | dropped (see below) |
| 6 | docs | docs | built for 1-3 |

Dropped (the lead's decision, with the reason):
- Step 5: `threadsOf`/`rowsOf` order rows only the browser holds (up to 400 across reads, or an older window after a jump), which the server's window cannot name. The Threads list reads `threads` already. This is client work, not a second owner. The same reason removed `supersedes`: a task's root takes the place of the task's newest line, whatever read holds it.
- Step 4: since step 1 `read_for` has the log, the asks and the tasks, but its page rows are not all arranged: `arrange` runs only on the newest window. `task::chat::page` rows of a read after an id, a find or an `around` reach the web as they are (`crates/wsx-web/src/tasks.rs:810`) and carry their `thread_state` and `unread` from the log alone, with no asks or tasks. Deleting the page-phase setters (`set_message_states`, `mark_unread`) would leave those rows with none; running `arrange` on them would add task roots and listed-only rows to older windows, a screen change. A struct that only moves the five fields deletes no setter.
- `feed::of_chat` and `Last` differ on purpose (the feed leaves out the owner's words, the list shows them).

Proof against real logs: a test-only dump prints the page rows, marks, threads and feed of copies of the `wsx`, `iam-studio` and `web-income` logs, with the log's open questions as asks and its task numbers as tasks; each step's dump is diffed against the step before and only the moves the step names may differ.

Result on `wsx`, `iam-studio` and `web-income` (read-only copies, tail and after-id windows): main and the final head differ only in the `kind` of marks (`line` to `need`, `message` to `ask`); rows, threads and feed are identical. The old and new `conversation()` over those dumps draw the same rows (12 reads, 0 differences).
