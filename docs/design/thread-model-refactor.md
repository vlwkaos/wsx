# One thread model (#637)

Status: building, owner 7519. Rules: places and quotes are stored (chat-places.md); the chat is two places and one list; an ask, its buttons and its Your turn have one home (`ask-one-home-structure`). No screen changes. The stored log does not change; `chat_migrate` stays, it reads logs of released wsx.

## Target: one owner per concern

| Concern | Owner | Replaces |
|---|---|---|
| Place, quote | stored `Thread`, `Quote` (`compose_reply` writes) | done in #630 |
| Message state | `thread::message_states`, laid by the server | the web's `states[row.id]` re-lay |
| Thread state, life, unread, last line | one `ThreadView` from `thread::views` | `thread_state`, `life`, `last`, `unread`, `word` set in five places |
| Task root | `thread::follow_tasks` (one naming) | `name_root` in two places |
| Ask | `needs::home(&Ask) -> AskHome`, an exhaustive `match AskKind` | `mark_asks` special cases |
| Row kind | `RowKind` with `Need`, `Ask`, `Check`, set by the server | kinds the web derived (`bubbles.js`) |

## Duplicates and what replaces them

| Where | Replaced by | Step |
|---|---|---|
| `name_root` (`thread.rs`), called from `chat::title_tasks` and `task_roots` | `follow_tasks` names every row; a made root says `task.name()` | 1 |
| `follow_tasks` in `read_for` and in the web's `threads_and_feed`, `title_tasks` only in `read_for` | one `follow_tasks(rows, words, tasks)` | 1 |
| `mark_asks` makes root and `ask-<key>-<n>` rows by kind | `needs::home` says where each ask is drawn | 2 |
| `bubbles.js` finds the row a mark replaces (`findLastIndex`) and derives `need`/`ask` | the mark carries `kind` and `supersedes`; the web merges by key | 2, 3 |
| `thread_state` set in `set_states`, `mark_asks`, `task_roots`, `follow_tasks`, `set_states_but_asking`, and the web | `ThreadView.state` | 4 |
| `set_life` `Last` and `feed::of_chat` pick the newest said line twice | `ThreadView.last`; the feed reads views | 4 |
| `threads.js` `threadsOf`/`rowsOf` copy `in_main`/`rows_of`/`bars` | the server's `threads` | 4, 5 |

## Steps (each a commit with its checks green)

| # | Change | Proof |
|---|---|---|
| 1 | this doc; one `follow_tasks`, no `name_root` | crate tests; dump diff empty |
| 2 | `needs::home`; `RowKind` `Need`/`Ask`/`Check` and `supersedes` on the mark | crate tests per `AskKind`; dump diff: kinds and `supersedes` on marks only |
| 3 | web merges marks by key; no `findLastIndex`, no derived kind; nothing of step 2 is left unused | `.mjs` tests |
| 4 | `ThreadView` replaces the per-row thread fields; core, TUI and web move together (the wire changes) | crate, `.mjs`, TUI tests; dump diff: fields move into `threads` |
| 5 | web list code reads `threads` only | `.mjs` tests |
| 6 | docs; remove what only served the deleted fields | docs and tests |

Proof against real logs: a test-only dump prints the page rows, marks, threads and feed of copies of the `wsx`, `iam-studio` and `web-income` logs; each step's dump is diffed against the step before and only the moves the step names may differ.
