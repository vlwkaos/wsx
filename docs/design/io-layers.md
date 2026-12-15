# I/O layers: where chat and task reads spend time, and how to split them

Owner goal (wsx 8333): reorganize chat and task reading as Model, Reads, Views and Controllers, so that
each bottleneck is fixed where it sits, not at the endpoint that showed it. The case that started it: the
web composer's `@` list (`GET api/tasks/<project>/mentions`) needs three strings per chat and runs the whole
Home row path for them. This file is the measured inventory first, then the layering and the steps.
Rules it keeps: reorganize, don't add; one owner per fact (`internal-state.md`); delete what the split makes
unneeded; no number fixed in code (a limit is a setting). `hot-paths/README.md` calls the terminal path the
CPU-bound one; these reads are I/O-bound and measured here.

## 1. Measured inventory

**Method.** `scripts/bench-chat-reads.sh [runs]` (15 runs, medians, paths interleaved in each run). It seeds
`scripts/bench-startup.sh`'s state (19 projects, 2 chats each, 3 tasks in `bench-05`), pads every chat's
`log.jsonl` to the sizes of the owner's real chat logs (sizes only, 8.1 MB over 38 chats; the largest real log
is 1.8 MB), and times:
- the web routes through the running site (loopback, paired device, no shaped link) and the CLI commands as
  subprocesses;
- the TUI start with `bench-startup.py` (`wsx chat` on a PTY, to the frame with Home's rows);
- each reader in isolation, in process (`crates/wsx-core/examples/bench_chat_reads.rs`), once on the bench
  state and once, read-only, on the owner's real state (18 open chats, 19 projects, 7.4 MB of logs). The
  example calls readers only. The real state has no paired web device, so its web routes are not timed.

**Counters.** No counter was added to the code. Git subprocesses are counted by a `git` shim in front of the
real one (it logs each call, `$B/git-calls.log`); wsxd requests are counted from the code; bytes by file sizes
(`tail_bytes_read_per_sweep`). Files opened are not counted (`fs_usage` needs root). The machine was shared with
other builds, so two runs of the same path differ by up to 30%: the table gives the median of the second run and
the first in brackets where they differ by more than 15%.

### Paths, ranked by cost

| Path | Median ms | Git calls | What it does |
|---|---|---|---|
| `wsx chat ledger` (CLI) | 790–1130 | 77 | `ledger::build_with_census`: every project's git, wsxd and every process (census), plus usage. In process: census 1.36 s, usage 0.2–0.36 s |
| Web Home, cold (stamps moved) | 138–144 | 0 | `Home::read` per project, then an overview per chat (`chat_contacts` → `overview_body`) |
| TUI: `wsx chat` to Home's rows | 216 (first frame 9) | – | the `needs::Home` sweep, one read per project when its stamp moved |
| Web task sheet (`t/1`) | 79–104 | 5 | record, log, result, `report` and git (synthetic: a one-commit repo, so a floor) |
| Web project overview, cold | 52–55 | 0 | one project, 2 chats: `Home::read`, then an overview per chat |
| Web Home, warm (overviews kept) | 29–44 | 0 | the stamp sweep of 19 projects, `live` (a socket call per chat host) |
| Web chat thread (`?around=`) | 27–30 | 0 | `read_around`: older log than the tail (the reply is the same size as the main chat's: the fixture's id falls inside the page) |
| Web mentions (the `@` list) | 25–32 | 0 | `open_rows` for each of 19 projects, 3 strings kept |
| Web chat page, named chat | 16–20 | 0 | log tail; the reply is 171 KB |
| Web chat page, main chat | 13–16 | 0 | log tail; 14 KB |
| `wsx chat read` | 17–21 | 0 | |
| `wsx chat list` | 5–6 | 0 | |
| Web skills (the `/` list) | 2.3–3 | 0 | includes the wsxd snapshot |

### Sources, in process: one sweep over every project (or every chat)

| Reader | Bench state ms | Real state ms | What it is |
|---|---|---|---|
| `ledger::build_without_usage`, 19 projects | 1200–1960 (63–103 per project) | 1930–2510 | the TUI's chat view reads it per project (`chat_view.rs:161`); git and wsxd inside, not split further |
| `Home::read` | 85–101 | 153–169 | `Attention::read` + `open_rows` |
| `Attention::read` | 56–66 | 118–137 | task records and logs of the project (`project_tasks`: 0.3 bench, 29–31 real) |
| `chats::open_rows` (the mentions path) | 27–37 | 24–30 | |
| `chats::rows` | 24–31 | 25–27 | the row facts alone |
| `store::stamp` | 18–23 | 26–30 | one `stat` per watched file, every request that looks for a change |
| `chats::all(project)` | 17–21 | 15–16 | `machine_chats` + each chat's `chat.json`, again for every project: P×C reads |
| `read_tail(64 KB)` per chat | 3.6–4.6 (1.35 MB) | 2.9–3.0 (0.82 MB) | |
| `last_message_ms` per chat | 3.0–4.8 | 2.6–3.0 | reads that same tail |
| `Registered::load` | 0.07 | 0.14 | one config parse |
| `private_copy::pending`, `main_chat` | ≤0.3 | ≤0.3 | |

### What the numbers say about the plan's guesses

| Guess | Result |
|---|---|
| The log tails are the cost of `@` | **Refuted.** Tails are 3–5 ms of its 27–37; the rest is `chats::all` run once per project (17–21 ms) and the row facts |
| `last_message_ms` reads the tail again | **Confirmed.** Each open row reads the 64 KB tail twice (`last_message_ms`, then `open_rows`); the second read costs 2.5–6 ms per sweep |
| `Registered::load` runs per project per call | **Confirmed in count** (19 per `mentions`, 19 per cold Home), **refuted as a cost**: 0.07–0.14 ms each, 1–3 ms per request |
| `chat::snapshot` runs more than once per Home request | **Refuted.** One per web handler (`tasks.rs:74`, `1496`, `2434`); the `skills` route, which does only that, takes 2.3–3 ms in all. The cost on a real daemon with many sessions is not measured |
| Home's rows hold every open listed chat of every granted project | **Confirmed.** `overviews` covers every granted scope; the main overview's `chats` is `open_rows` without a filter (`listed` is a field), and `tasks.js:179` already reads `store.tasks[project].chats` for the `@` rows. Unlisted chats are there with `listed: false` |
| Ranking | **Changed.** The CLI ledger is the slowest by far but runs once per agent start; the cold Home is the slowest per use |

Findings the plan did not have:
- **Warm Home is a stamp sweep.** `store::stamp` is 18–30 ms of the 29–44 ms of a warm Home: each request `stat`s
  every watched file of every project to learn nothing changed. The site already watches those files for its
  events (`tasks.rs` `watch`, `publish_changes`).
- **`chats::all(project)` is O(projects × chats).** Every caller that walks the projects (`open_rows`, `rows`,
  `Attention::read`, the ledger) lists every chat folder and parses its `chat.json` again for each project.
- **A cold overview builds the project once per chat.** 54 ms for one project of two chats: each `own_overview`
  runs `build_overview` again (task records, chains, approvals) to take two fields from it.
- **The ledger's census is the biggest item** (1.36 s, 77 git calls) and only `wsx chat ledger` wants it.
- **The named chat's reply is 171 KB.** That is the payload, not the read; noted for the owner, not planned.

## 2. The layering

| Layer | Holds | Modules |
|---|---|---|
| Model | types and pure functions over data already read; no `std::fs`, no process, no socket | `task::thread`, `chats_home::{is_message, newest_thread}`, `chats::{naming, last_reply}`, `needs` over given data, `feed`, `status` rules |
| Reads | one module per source; its name and docs say the I/O; the only place a cache or index of that source may live, keyed by a stamp | new `wsx-core/src/task/read/`: `chat_files.rs` (chat index, `chat.json`, goal, log tails, `dismissed`, `folder`), `task_files.rs` (records, logs, results, stamp), `git.rs` (report, ledger and census facts), `wsxd.rs` (snapshot) |
| Views | projections built from the Model and the data a Read returned | `ChatName {name, shown, goal, listed}`, `ChatRow`, `HomeRow`; web `build_overview`, `chat_contacts`; `ledger.rs`; TUI `home.rs` |
| Controllers | pick the Reads a view needs | `wsx-web` `routes.rs` and `tasks.rs` handlers, TUI input, `cli/*`, `task/cmd/chat.rs` |

Splits and deletions:
- `chats::open_rows` becomes the row facts (Model, over a chat index and the file facts) plus one tail read per
  chat that feeds `last_message_ms`, `last_reply` and `newest_thread`. `rows` and `open_rows` become one function
  taking the detail asked for.
- `REPLY_TAIL_BYTES` (`chats.rs`), `TAIL_BYTES` (`chats_home.rs`) and `MANAGER_TAIL_BYTES` (web) are one limit in
  three places: one setting, read by the Reads layer.
- The usage cache (`usage.rs`), `store::Stamp` and the web `Overviews` become one stamp keyed cache owner in Reads.
- `mentions`, `MentionChat` and the generated types go (step B).
- A guard test `crates/wsx-core/tests/layers.rs` (a source scan, like `no_screen_journeys`): Model and Views files
  name no `std::fs`, `Command` or `Client`.

## 3. Steps, re-ranked by the numbers

Each lands alone with checks green; each is measured by the same bench, before and after.

| # | Step | Removes | Proof |
|---|---|---|---|
| A | this bench and file | – | done |
| B | `@` list reads the rows the client holds; delete `mentions` | the request: 25–32 ms, 19 `chats::all` and tails | the route is gone; the web store test checks the `@` list from the rows |
| C | one chat index per request (`chat_files`): chats grouped by repo, `chat.json` read once | P×C `chats::all`: 15–21 ms of every walk over the projects (cold Home, `rows`, ledger) | `chats_all_per_project` sweep; Home cold |
| D | the stamp from the site's watcher, not a `stat` sweep | 18–30 ms of the warm Home | `stamp_per_project`; Home warm |
| E | row split, one tail read per chat; `HomeRow` only where a tail is shown | 2.5–6 ms per sweep, the tail for `chat list` and names-only callers | `open_rows` sweep; core integration test of the facts with no log |
| F | the overview of a project once, then a per-chat filter (no `build_overview` per chat) | most of the 52–55 ms per project, and Home cold | Home cold, project overview cold |
| G | stamp-keyed cache for task records and logs (`task_files`) | `Attention::read` 118–137 ms on real state | `Attention::read`, `Home::read` real-state sweep |
| H | the census and git facts as a Read, asked for by `wsx chat ledger` and the sheet only | the ledger's 1.36 s and 77 git calls; the sheet's 5 | `wsx chat ledger`, task sheet |
| I | guard test `layers.rs` | – | the test |

Dropped from the first plan: the config cache (0.07–0.14 ms) and the snapshot memo (≤3 ms for a whole route).
Order against #692 (thread panel: `task.js`, `story.js`, `threads.js`, TUI): B is in the composer (`tasks.js`), not
those files. C, D, G and H are core and site Rust. E and F touch `chats.rs`, `needs.rs`, `tasks.rs` and not the
thread panel, but they come after #692 when it changes `thread.rs`.

## 4. Open choices, with the pick

1. `@` list: delete the endpoint, the composer reads the client's rows. **Pick: delete.** Checked: the rows are
   there for every granted project.
2. Cache key: stamp (len + mtime) in the Reads layer. **Pick: stamp**, with the site's watcher supplying it (D).
3. The tail size: a setting. **Pick: a setting** (`tasks.tailKb`).
4. Reads in a new `task/read/` directory. **Pick: new directory.**
5. The census and git facts (H): **Pick: do it**, since the numbers rank it first by cost.
6. D and E–F after #692. **Pick: after.**
7. The 171 KB reply of a named chat page: a payload bound, not a read. **Pick: leave to a separate task.**

## 5. Not measured

- Web routes on the owner's real state (no paired device there); only the core readers were timed there.
- A snapshot from a real wsxd with many sessions; files opened per path; the TUI chat view's own refresh beyond
  `Home::read` and `ledger::build_without_usage` (they are its reads: `home.rs:1224`, `chat_view.rs:161`).
- The `ledger::build_without_usage` cost split between git and wsxd.
