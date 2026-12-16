# I/O layers: where wsx spends its time reading, and how to split it by I/O

Owner goal (wsx 8333, widened by 8337: "not just chat loading"): reorganize the internals as Model, Reads,
Views and Controllers, so each bottleneck is fixed where it sits, not at the endpoint that showed it. The case
that started it: the web composer's `@` list (`GET api/tasks/<project>/mentions`) needs three strings per chat
and runs the whole Home row path for them. This file is the measured inventory of every area, the layering,
and the steps, slowest first. Rules it keeps: reorganize, don't add; one owner per fact (`internal-state.md`);
delete what the split makes unneeded; no number fixed in code (a limit is a setting). The terminal stream path
(`hot-paths/README.md`, `scripts/bench-terminal.sh`) is out of scope: it is CPU-bound and has its own bench.

## 1. Measured inventory

**Method.** One script with a case per area, `scripts/bench-reads.sh [runs]` (9 runs, medians, paths
interleaved), writes `.work/bench/reads.json`. It runs on `scripts/bench-startup.sh`'s isolated state (19
projects, 2 chats each, 3 tasks in `bench-05`, 30 shell sessions made through `wsx session create`), with
every chat's `log.jsonl` padded to the sizes of the owner's real chat logs (sizes only: 8.3 MB over 38 chats).
- **web**: every `GET` route of the site through the loopback site with a paired device; the `/api/events`
  stream: idle CPU, CPU per file change, change-to-event latency.
- **cli**: each command as a subprocess (`status`, `worktree list`, `session list`, `daemon status`, `task
  list|show|why|review`, `memory status|search`, `routine list`, `project deployed`, `chat ledger|list|read`).
- **wsxd**: `session create` latency (a mutation: PTY spawn and the durable state write) and one `Snapshot`.
- **tui**: `bench-startup.py` starts `wsx chat` and `wsx` on a PTY and times first byte and the frame with
  rows.
- **core**: each reader in isolation, in process (`crates/wsx-core/examples/bench_reads.rs`), on the bench state
  and, read-only, on the owner's real state (18 open chats, 19 projects, 7.6 MB of logs). The example calls
  readers only. The real state has no paired web device, so its web routes are not timed.
- **static**: `scripts/io-census.py` counts, per area, functions that touch a file, a process or a socket, and
  the large ones that mix I/O with other logic (a heuristic: markers in the source).
- **git calls** are counted by a `git` shim in front of the real one (it logs each call; wsxd runs with it
  too). CPU of the site is read with `libproc` (`ps` and `top` are refused in the boundary).

**Not counted:** files opened per path (`fs_usage` needs root), the real wsxd's snapshot (the bench wsxd holds
30 sessions, not the owner's), web routes on the real state. The machine was shared with other builds: runs of
the same path differ by up to 2×, so tables give the median of this run and the range seen over four runs
(`runs 1–4` of this task).

### Paths, ranked by cost (median ms)

| # | Path | Median ms (range) | Git | What it does |
|---|---|---|---|---|
| 1 | `wsx chat ledger` (CLI) | 2620 (790–2620) | 77 | `ledger::build_with_census`: git, wsxd and every process of every project, plus usage. In process: census 1.4–2.4 s |
| 2 | `wsx status` (CLI) | 560 (460–560) | 19 | one `git worktree list` per project, in series (`git::worktree::list_worktrees`) |
| 3 | `wsx worktree list` (CLI) | 500 (496–500) | 19 | the same walk |
| 4 | `wsx session list` (CLI) | 430 (430–480) | 19 | the same walk |
| 5 | `wsxd session create` | 765 (365–765) | – | mutation: PTY spawn, durable state write (CLI baseline 10 ms) |
| 6 | TUI: `wsx chat` to Home's rows | 219 (216–252; first byte 5) | – | the `needs::Home` sweep, one read per project whose stamp moved, off the UI thread |
| 7 | Web Home, cold | 215 (138–215) | 0 | `Home::read` per project, then an overview per chat |
| 8 | Web task sheet | 169 (79–169) | 5 | record, log, result, `report`, git (synthetic one-commit repo: a floor) |
| 9 | TUI: `wsx` (session mode) to rows | 128 (33–128; first byte 88) | – | workspace tree from wsxd; worktree preview git facts per selection |
| 10 | Web project overview, cold | 127 (52–127) | 0 | `Home::read`, then an overview per chat |
| 11 | Web mentions (`@` list) | 60 (25–60) | 0 | `open_rows` for each of 19 projects, 3 strings kept |
| 12 | `wsx project deployed` | 48 | 2 | |
| 13 | Web chat thread (`?around=`) | 44 (27–50) | 0 | `read_around`, older log than the tail |
| 14 | `wsx chat read` | 44 (17–48) | 0 | |
| 15 | Web chat page, named chat | 36 (16–36; reply 168 KB) | 0 | log tail |
| 16 | Web Home, warm | 34 (29–44) | 0 | the stamp sweep of 19 projects and `live` (a socket call per chat host) |
| 17 | Web chat page, main chat | 28 (13–30; reply 14 KB) | 0 | log tail |
| 18 | `wsx task review` | 21 (rc 1: the bench task has no review) | 1 | |
| 19 | Web skills (`/` list) | 20 (2–20) | 0 | includes the wsxd snapshot |
| 20 | `wsx daemon status`, `task show/list/why`, `memory`, `routine list`, `chat list` | 7–17 | 0 | process start and one read |
| 21 | Web `machine`, `media`, `tasks/usage` | 15, 9, 7.5 | 0 | |
| 22 | Web every other route (`session`, `agents`, `chat/host`, `chat/changes`, `routines`, `panels`, `suggest`, `commands`, `timeline`, `deploy`) | 1–4 | 0 | not a bottleneck |
| – | Events: one file change | 20 ms CPU; reaches the stream after **1.74 s** (max 1.79) | – | idle site CPU 0.105 s per 10 s (about 1%) |

Reading the table: the CLI commands that walk every project (`status`, `worktree list`, `session list`) pay 19
serial `git worktree list`; the ledger pays census and git; the web's cold paths pay one overview per chat; and
the events stream pays a 1 s polling sleep. These are four distinct causes, not one.

### Sources, in process: one sweep over every project (or every chat), median ms

| Reader | Bench state | Real state | What it is |
|---|---|---|---|
| `project_search::scan_git_repos` (walk of `$HOME`) | **22 160** | – | the TUI add-project sheet; a background thread, once per open of the sheet |
| `ledger::build_without_usage` x19 | 2190–2590 | 3760 | git and wsxd inside; the TUI chat view reads it per project (`chat_view.rs:161`) |
| `ledger::build_with_census`, busiest project | 1370–1660 | 2440 | what `wsx chat ledger` builds; census = `stale::census` over every project |
| `stale::census` x19 | 1200–3920 | 1220 | `stale::leftovers` per project (151 lines mixing git, fs, wsxd) |
| `Home::read` x19 | 100–170 | 200 | `Attention::read` + `open_rows` |
| `needs::Attention::read` x19 | 46–64 | 176 | task records and logs; `project_tasks` 0.3 bench, **35** real |
| `git_info`, one big checkout | 49–60 | 60 | the TUI worktree preview and `wsx status` facts |
| `git_work_summary`, one checkout | 46–64 | 51 | commits ahead; task sheet and preview |
| `store::stamp` x19 | 18–55 | 39 | one `stat` per watched file; per request that looks for a change |
| `chats::rows` / `chats::open_rows` x19 | 28–37 / 34–38 | 48 / 29 | |
| `chats::all(project)` x19 | 19–25 | 20 | `machine_chats` and each `chat.json`, again per project: P×C reads |
| `read_log_whole` per chat, x38 | 17 | 54 | what the chat host reads on each turn |
| `read_tail(64 KB)` per chat | 4 (1.35 MB) | 4.8 (0.82 MB) | |
| `last_message_ms` per chat | 3.3 | 3.0 | reads that same tail again |
| `ledger_with_usage` | 116–413 | 240 | `usage.rs`, already stamp-cached |
| wsxd `Snapshot` (30 sessions) | 0.2 | 0.2 | not a cost |
| `Registered::load`, `config_load`, `private_copy::pending`, `main_chat` | ≤ 0.35 | ≤ 0.35 | not a cost |

### Static census (`scripts/io-census.py`): functions, with I/O, mixed (I/O and at least 25 more lines), share of code lines in I/O functions

| Area | Fns | I/O | Mixed | % lines |
|---|---|---|---|---|
| core: task (store, view, status, needs, ledger, report, chats, chat host) | 930 | 198 | 56 | 29 |
| core: git, ops, stale, project_search, cache, panel, process | 219 | 68 | 27 | 42 |
| core: memory, routine, integration, config, secret, media | 490 | 89 | 31 | 25 |
| core: runtime client and protocol | 172 | 47 | 19 | 52 |
| web server | 486 | 70 | 36 | 29 |
| TUI render (`ui/`, chat views) | 552 | 5 | 1 | **0** |
| TUI app, input, refresh | 359 | 15 | 9 | 10 |
| task host and worker commands (`wsx/src/task`) | 610 | 117 | 70 | 34 |
| CLI | 138 | 45 | 21 | 39 |
| wsxd, non-terminal | 376 | 83 | 43 | 38 |

Largest mixed functions: `wsxd dispatch::handle_inner` (542 lines), `runtime client::ensure_available_with_binary`
(219), `stale::leftovers` (151), `needs::Attention::read` (149), `ledger::build_with` (134), `web events::observe`
(214), `web tasks::build_overview` (138), `ledger::stray_worktrees` (72). The `sock` column over-counts wsxd
(`Request::` match arms count as sockets).

### Per area: what runs on which thread

| Area | Reads on | Good | Bad |
|---|---|---|---|
| TUI render (`ui/`) | none: 5 small helpers, no I/O in drawing | the render path is already Model/View only | – |
| TUI Home / chat mode | background thread per project, only when its stamp moved (`home.rs:1224`) | stamp-keyed, off the UI thread | the stamp sweep runs per poll; each project read is `Home::read` (100–200 ms across projects) |
| TUI session mode | wsxd snapshot per refresh; git facts for the selected worktree | snapshot is 0.2 ms | worktree preview runs `git_info` (50–60 ms) and `work_summary` per selection |
| TUI add-project sheet | background thread | off the UI thread | `scan_git_repos` walks `$HOME`: 22 s |
| Web handler | the request's thread | – | every route builds what it needs from the files again; cold Home builds the project once per chat |
| Web events | one watcher loop | – | `stamp` sweep + 1 s sleep (`events.rs:212`): 1% CPU idle, 1.74 s latency |
| CLI | one process per command | – | per-project serial git for `status`, `worktree list`, `session list` |
| wsxd | per request, under the state lock for mutations | snapshot is trivial | `dispatch::handle_inner` is one 542-line function mixing state, I/O and replies |

### What the numbers say about the first plan's guesses

| Guess | Result |
|---|---|
| The log tails are the cost of `@` | **Refuted.** Tails are 3–5 ms of its 27–60; the rest is `chats::all` once per project (19–25 ms) and the row facts |
| `last_message_ms` reads the tail again | **Confirmed**: the same 64 KB tail is read twice per open row (2.5–6 ms per sweep) |
| `Registered::load` per project per call | **Confirmed in count, refuted as a cost** (0.07–0.16 ms) |
| `chat::snapshot` more than once per Home request | **Refuted**: one per handler; 0.2 ms with 30 sessions |
| Home's rows hold every open chat | **Confirmed**: `tasks.js:179` already reads `store.tasks[project].chats` |
| Ranking | **Changed.** Per use the slowest are the CLI per-project git walks (`status`, `worktree list`, `session list`: 430–560 ms for 19 projects) and cold Home; the ledger is the slowest overall but runs once per agent start |

Findings the first plan did not have:
- **The CLI project walk is serial git.** `status`, `worktree list` and `session list` each run 19 `git worktree
  list`, one after another; the cost is 19 × ~25 ms. One read per project in parallel, or a stamp-keyed cache in
  the git Read, removes most of it.
- **The site's "watcher" is a poll.** `events.rs` `watch` sleeps 1 s between full `store::stamp` sweeps: 1.74 s
  median from a file change to the stream, 1% CPU idle. A file notify feeding a generation counter replaces the
  sweep.
- **Warm Home is a stamp sweep** (18–55 ms of its 29–44); `chats::all(project)` is P×C; a cold overview builds
  the project once per chat; `Attention::read` costs 176 ms on real state because of task records.
- **`wsx chat ledger`'s census is the biggest single item** and only that command and the TUI chat view want
  it.
- **The add-project scan walks `$HOME` for 22 s** (background thread, so not felt on the UI thread, but it holds
  disk and CPU the whole time).
- **The chat host re-reads whole logs each turn** (17 ms bench, 54 ms real across 38/18 chats), a cost the agent
  turn hides.
- **Not a cost:** config loads, registered load, wsxd snapshot, private copy, the other web routes.
- The named chat's 168 KB reply is payload, not read; noted, not planned.

## 2. The layering

| Layer | Holds | Modules |
|---|---|---|
| Model | types and pure functions over data already read; no `std::fs`, process or socket | `task::thread`, `chats_home::{is_message, newest_thread}`, `chats::{naming, last_reply}`, `needs` rules over given data, `feed`, `status`, `phase`, `policy`, `chains`, `text`; `model`; wsx `session_state::derive` |
| Reads | one module per source; name and docs say the I/O; the only place a cache or index of that source lives, keyed by a stamp | new `wsx-core/src/task/read/`: `chat_files.rs` (chat index, `chat.json`, goal, log tails, `dismissed`), `task_files.rs` (records, logs, results, the stamp), `git.rs` (worktree lists, status, commits, report and census facts), `wsxd.rs` (snapshot, `live`); `project_search`, `stale` census and `git/*` are Reads already and stay, with their I/O split out of their logic |
| Views | projections built from the Model and what a Read returned | `ChatName {name, shown, goal, listed}`, `ChatRow`, `HomeRow`; web `build_overview`, `chat_contacts`; `ledger.rs`; TUI `home.rs`, `chat_view.rs` |
| Controllers | pick the Reads a view needs | `wsx-web` `routes.rs`, `tasks.rs` handlers and `events.rs`; TUI input; `cli/*`; `task/cmd/*`; wsxd `dispatch.rs` |

Splits and deletions (each only when its step lands):
- `chats::open_rows` becomes row facts (Model over a chat index and file facts) plus one tail read per chat that
  feeds `last_message_ms`, `last_reply` and `newest_thread`. `rows` and `open_rows` become one function taking
  the detail asked for.
- `REPLY_TAIL_BYTES` (`chats.rs`), `TAIL_BYTES` (`chats_home.rs`), `MANAGER_TAIL_BYTES` (web): one setting.
- The usage cache (`usage.rs`), `store::Stamp` and the web `Overviews` cache become one stamp-keyed cache owner
  in Reads. The file stamp is fed by the site's watcher and wsx's own pollers, not by a `stat` per request.
- `ledger::build_with` splits into reads (git, census, wsxd, usage) and a pure fold; `stale::leftovers`,
  `needs::Attention::read` and `stray_worktrees` the same.
- `wsxd dispatch::handle_inner` splits into one function per request (decode, state change, I/O effect, reply),
  and each replies from state taken under the lock, the I/O after.
- `mentions`, `MentionChat` and the generated types go (step B).
- Web and TUI share the Model and Reads, never a View: the TUI `home.rs` and the web `build_overview` both build
  from `Home::read`; the layering removes the second per-chat rebuild from the web side.

**One guard test**, `crates/wsx-core/tests/layers.rs` (a source scan, like `no_screen_journeys`): files listed as
Model or View name no `std::fs`, `Command`, `UnixStream` or `Client`; the TUI `ui/` render files do the same (they
pass today: 0%). It lists the modules once, so a new Model file is added to the list, not to a rule.

## 3. Steps, slowest first

Each lands alone with checks green and is measured by `scripts/bench-reads.sh`, before and after (same case,
same state). `@` stays the first worked example (B). The bench itself is A.

| # | Step | Removes | Proof (bench case) |
|---|---|---|---|
| A | the bench and this file | – | done |
| B | `@` list reads the rows the client holds; delete `mentions` | the request: 25–60 ms, 19 `chats::all` | route gone; web store test of the `@` list from the rows |
| C | `git` Read: worktree lists and facts per project, in parallel and stamp-keyed; `status`, `worktree list`, `session list` use it | 19 serial `git worktree list`: 430–560 ms to the slowest git + overhead | `cli wsx status`, `worktree list`, `session list` |
| D | census and ledger facts as a Read asked for by `wsx chat ledger` and the sheet only; `ledger::build_with` split; the TUI chat view's per-project ledger reads one Read | the ledger's 1.4–2.4 s and 77 git calls | `cli wsx chat ledger`; `ledger_per_project` sweep |
| E | one chat index per request (`chat_files`), `chat.json` read once, tail read once per chat | P×C `chats::all` (19–25 ms of every walk), the double tail | `chats_all_per_project`, `rows_per_project`; Home cold |
| F | the overview of a project once, then a per-chat filter | most of the 127 ms per project cold; Home cold 215 | Home cold, project overview cold |
| G | stamp-keyed cache for task records and logs (`task_files`) | `Attention::read` 176 ms on real state | `attention_read_per_project`, `home_read_per_project` real |
| H | the stamp from a file notify, not a 1 s poll | 1.74 s event latency, ~1% idle CPU, 18–55 ms of warm Home | events probe; Home warm |
| I | `project_search::scan_git_repos` bounded by the project list and a setting (depth/roots), or incremental | 22 s of disk and CPU per sheet open | `project_search_scan_git_repos` |
| J | wsxd `dispatch::handle_inner` split per request; I/O effects outside the lock | 542-line mixed function; `session create` 365–765 ms is PTY and state write: measure the write separately first | `session create` |
| K | chat host reads one tail and the ledger's whole-log read becomes stamp-keyed | 17–54 ms per sweep of chats per turn | `read_log_whole_per_chat` |
| L | guard test `layers.rs` | – | the test |

Dropped from the first plan: the config cache (0.1–0.2 ms) and the snapshot memo (0.2 ms).
Order against #692 (landed at 7c7a6c94; thread panel: `task.js`, `story.js`, `threads.js`, TUI thread panel): B is in the composer
(`tasks.js`), not those files. C, D, H, I, J are core, CLI and wsxd Rust. E, F, G, K touch `chats.rs`,
`needs.rs`, `tasks.rs`, not the thread panel, but come after #692 when it changes `thread.rs`. Step by step,
nothing here reorders #692's files.

## 4. Open choices, with the pick

1. `@` list: delete the endpoint, the composer reads the client's rows. **Pick: delete.**
2. Cache key: stamp (len + mtime) in Reads. **Pick: stamp**, fed by the watcher (H).
3. The tail size: a setting. **Pick: a setting** (`tasks.tailKb`).
4. Reads in a new `task/read/` directory. **Pick: new directory**; git and wsxd facts stay with their owners
   (`git/`, `runtime/`), re-exported there.
5. The census and git facts: **Pick: do it**; the numbers rank C and D first.
6. E–G after #692. #692 has landed, so nothing waits. **Pick: go on.**
7. The 168 KB reply of a named chat page: a payload bound. **Pick: a separate task.**
8. One bench script with a case per area (as built) or one per area. **Pick: one script, cases per area**: one
   state, one JSON, and each step names the case it moves.
9. File notify (H): `notify` crate or poll with a longer sleep. **Pick: notify**, falling back to the poll when
   it cannot start; the 1 s sleep is then a setting.
10. `$HOME` walk (I): **Pick: limit to configured roots**, a setting; the unbounded walk is deleted.

## 5. Not measured

- Web routes on the owner's real state; files opened per path; the real wsxd's snapshot and `session create`
  with the owner's sessions.
- The TUI worktree preview's cost per selection, apart from `git_info` and `work_summary` in isolation.
- How much of `wsx status`'s 560 ms is the CLI's own git and how much the wsxd's (the shim counts both).
- Routine scheduler, memory index and plugin sidecars: each runs off the UI thread and is under 12 ms where a
  command reaches it (`routine list`, `memory status`).
