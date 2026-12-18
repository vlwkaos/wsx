# The leanest wsx that keeps its structure (#726)

Status: step 1 (this file, the scripts and the lines ceilings) is built. Steps 2 to 14 are child tasks; each
is written below so that its prompt can be taken from it as it stands.
Owner: "이제 전체 코드베이스 보고 최대한 코드 줄 수 없애기. 그러니까 구조 추상화 제대로 위계 가지면서 그 논리적 구조에 맞는거중
가장 lean한 버전으로 만들어" (look at the whole codebase and remove as many lines as possible: proper
structure with a hierarchy, the leanest version that fits it). Standing rule: change by replacing, never a
second copy beside the old one; delete the code, data, docs and tests a change makes unneeded.

**Result.** With the behaviour unchanged, one owner per concept removes about **3,100 of 152,241 product lines
(2.0%)** and about **3,900 of 56,966 test lines (6.9%)**. Another 1,500 product and 1,700 test lines wait on
gates (saved data from older releases, the older daemon protocol). About 1,450 of the product lines are rows
of `docs/design/loc-cut.md` (#712), placed here in the step that owns their area; about 1,650 are new, from
structure. wsx is mostly distinct logic: the larger cuts are the owner's picks of section 5, which no step does.

**Assuming:** a "lines" number that is not a script's count is an estimate, and its row says how it was made.
Nothing was built. Spans (`file:first-last`) and counts are of main at `bba451dc`; on a later tree the scripts
print today's. The host's check runs (H4), the two hosts' rotation and the CLI's printers were sized by their
function names and spans, not read line by line: their steps measure first.

## How it was measured

| Script | What it prints |
|---|---|
| `loc-cut/lines.py` | lines per area, product and test apart (#712) |
| `loc-cut/clones.py`, `loc-cut/reach.py` | copies, twins, unreached names, and `reach.py fns '<name regex>' --list`: the span of each function a row names (#712) |
| `lean-structure/kinds.py` | the same lines by kind: statement, comment, blank, brackets only, attribute, import |
| `lean-structure/kinds.py lean-structure/features.txt` | product and test lines of each feature (a name and a regex of paths per line) |
| `lean-structure/budget.py [--set]` | the check of section 6 |

`python3 -B docs/design/lean-structure/kinds.py`:

| Area | Product | Test | statement | comment | blank | brackets | attribute | import |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| tasks and chats | 49392 | 3097 | 31127 | 6556 | 2418 | 7858 | 741 | 692 |
| core (rest) | 27417 | 5586 | 17523 | 2347 | 1615 | 4746 | 877 | 309 |
| TUI | 21467 | 11230 | 15064 | 1034 | 993 | 4147 | 63 | 166 |
| tests (integration) | 0 | 26237 | 0 | 0 | 0 | 0 | 0 | 0 |
| daemon | 13633 | 5358 | 9740 | 727 | 591 | 2325 | 144 | 106 |
| web server | 13616 | 1007 | 9049 | 1201 | 743 | 2154 | 344 | 125 |
| browser | 11540 | 0 | 7998 | 1915 | 495 | 934 | 0 | 198 |
| wsx (rest) | 5056 | 2090 | 3447 | 400 | 303 | 777 | 56 | 73 |
| CLI | 5505 | 870 | 3744 | 341 | 204 | 895 | 287 | 34 |
| terminal | 4309 | 1461 | 3013 | 147 | 297 | 796 | 33 | 23 |
| other | 306 | 30 | 201 | 18 | 23 | 52 | 6 | 6 |
| **all** | 152241 | 56966 | 100906 | 14686 | 7682 | 24684 | 2551 | 1732 |

Since #712 (`716845f1`) the tree grew from 197,836 to 209,207 lines: product by 6,043, tests by 5,328.

What `clones.py --fold --window 50 --product` counts as repeated (9,405 `extra` lines) is mostly not a copy:
the files at its top (`runtime/domain.rs` 370, `task/mod.rs` 485, `task/chat_host.rs` 248) repeat lists of
`derive` and `serde` attributes and `as_str` tables (read: `domain.rs:45-181`, `task/mod.rs:50-230`,
`chat_host.rs:720-778`). Only the tables are a row here (K1).

## 1. The layer map

Today:

```mermaid
flowchart TB
  subgraph C[clients]
    TS[TUI session mode: app.rs, app/, ui/]
    TC[TUI chat mode: home.rs, task_chat.rs, chat_view.rs, ui/task_chat.rs]
    CLI[CLI: cli/, task/cmd/]
    WS[web server: http.rs, tasks.rs, chat.rs]
    JS[browser: web/*.js]
  end
  subgraph V[view model: four builders]
    L[core task/ledger.rs: untyped JSON]
    O[web tasks.rs: Overview, ChatPage, ChatContact]
    T[TUI task_chat::read, home::build]
    R[core task: chat, thread, needs, status, view, chats]
  end
  subgraph H[hosts and daemon]
    TH[task/host.rs: Host]
    CH[task/chat_runner.rs: ChatRunner]
    RH[task/repo.rs]
    AG[task/agent.rs, claude.rs, pi.rs, broker.rs, boundary.rs]
    D[wsxd: wsx-daemon, wsx-terminal]
  end
  subgraph S[data and stores]
    ST[task/store.rs, chat_host.rs, saved.rs, jsonl_log.rs]
    CF[config, cache, model, runtime protocol and domain]
    M[memory, skill, routine, secret, media_store]
  end
  TC --> T --> R
  TC --> L
  WS --> O --> R
  CLI --> L --> R
  JS --> WS
  TH --> AG
  CH --> AG
  R --> ST
  H --> ST
```

Target:

```mermaid
flowchart TB
  subgraph C[clients: draw, never build]
    TS[TUI session mode]
    TC[TUI chat mode]
    CLI[CLI]
    WS[web server: one extractor, the route table]
    JS[browser]
  end
  subgraph V[one view model: wsx_core::task::view and chat]
    PV[ProjectView: tasks, asks, approvals, deploys, chats]
    CV[ChatView: rows, threads, marks, names, agent, limit]
  end
  subgraph RU[rules]
    RL[task status, needs, thread, phase, chains]
  end
  subgraph H[hosts and daemon]
    FR[hosting::run: socket, tick, re-exec]
    SE[agent::Seat: launch, lines, limit, rotation]
    TH[task host: turns, one Wait, one check run, landing]
    CH[chat host]
    RH[repo host]
    D[wsxd, wsx-terminal]
  end
  subgraph S[data and stores]
    SD[saved, jsonl_log, config, runtime, memory, skill, routine, secret]
  end
  TC --> V
  WS --> V
  CLI --> V
  JS --> WS
  V --> RU --> S
  TH --> SE
  CH --> SE
  TH --> FR
  CH --> FR
  RH --> FR
  H --> S
```

Where a lower layer is done again in a higher one, or one concept has more than one owner (the ids are the
rows of section 2):

| Id | Concept | The owners today |
|---|---|---|
| V1 | a project's tasks, asks, approvals and deploys as rows | `ledger::build_with` writes JSON; the web's `build_overview` builds the same rows typed, from the same `project_tasks`, `Chains::of`, `pending_approvals`, `needs::rows`; the TUI reads the ledger back as `serde_json::Value` (`rg -c 'Value\|\.get\("'`: `home.rs` 56, `ui/chat_view.rs` 30, `chat_view.rs` 24, `ui/home.rs` 15) |
| V2 | Home's chat rows | `chats::open_rows`, the web's `chat_contacts`, the TUI's `home::build` |
| V3 | one chat as a page | the web's `tasks::chat` and the TUI's `task_chat::read` each call `chat::read_for` twice (the window, then `Window::Threads`), then `thread::arrange`, `chats::shown_name`, `chats::lead_name`, `view::chat_agent`, `chat::limit_line`, `chat::paused_until` |
| V4 | the word and the tone of a state | Rust `needs::Word::words`, `thread::ThreadState::words`, `status::tone`; JS `STAGES`, `WORDS`, `KIND_TONE`, `STATUS_TONE`, `STATE_WORDS`; a session's state in `session_state::derive` (Rust, TUI and CLI) and in `stateOf` (JS) |
| H1 | an agent in its seat | `Host` and `ChatRunner` both hold `agent`, `generation`, `binary`, `reexec`, `policy`, a `stall::Turn` and `started`, each with its own `on_agent`, limit wait, hung turn and rotation |
| H2 | a host process | three `run` pairs (task, chat, repo) each bind the socket, start the threads, restore and loop |
| H3 | a host that waits | disk, load, limit, check slot and background each have their own fields of `Host` and their own `wait_for_*` and `resume_after_*` |
| H4 | a check run | four ways in (`start_checks`, `start_check_run`, `start_touched_scenarios`, `run_landed_scenarios`) and three ways out (`on_checks`, `check_run_done`, `landed_run_done`) |
| W1 | an HTTP handler's frame | 81 handlers repeat the extractors, `tasks_allowed`, `act_budget`, `blocking` and `with_scope(..).map(Json)` |
| U1 | a setting in the TUI's form | four `match`es over `SettingField` (its value, its editor, its commit, its row) |
| U2 | a screen's background read | `poll`, `check`, `apply`, `is_idle` written per screen (#712 A3) |
| K1 | an enum's word | serde's `rename_all = "snake_case"` and a hand-written `as_str`, 28 times |
| K2 | a record log | the memory store and the skill store (#712 A4) |
| K3 | one request to wsxd | `routine`, `secret`, `panel` (#712 A8) |
| K5 | a config value | a `*File` struct, the config struct and `validate_*` (14 `*File` structs in `config/project.rs`) |

Named, not moved, because moving cuts no line: the hosts (layer "hosts") live in the client crate
(`crates/wsx/src/task`, 21,881 lines), and three web actions start a `wsx` process
(`wsx-web/src/tasks.rs:1625,1634,1649` through `owner::run_as_owner`).

Checked and already one owner: saved files (`wsx_core::saved` has 30 users; `rg -c 'fs::rename\(|\.persist\('`
finds 14 files with 1 to 5 uses, most 1), the owner's actions (`task::owner`, called by the web, the TUI and
the CLI), the wsxd client (`runtime/client.rs` is the daemon's lifecycle, 21 `pub fn`, not a copy per request).

## 2. Concepts, their one owner, and what goes

"How" names the method: **span** = the lines of the functions named, from `reach.py fns '<names>' --list`;
**#712** = the row of `docs/design/loc-cut.md`, its places found again on today's tree.

| Id | Concept | Target owner | Copies today | Lines | How |
|---|---|---|---|---:|---|
| V1 | project view (with #712 C4, C5, B2) | `wsx_core::task::view::ProjectView`, built once; `ledger::for_agent` serializes it; the web's reply is it | `task/ledger.rs:120-450` (`build_with` 157, `open_row` 68, `closed_row` 41, `head_row` 26); `wsx-web/src/tasks.rs:141-306` (`overview*`, `Overview`, `ForYou`, `ApprovalItem`, `TaskRow`), `307-464` (`build_overview`, 158), `713-796` (`turn_row`, `approval_item`); `wsx/src/home.rs:1243-1398` (`read_homes`, `build`, `routines_of`, `line`), `chat_view.rs:184-218,489-510` | −400 | span: 292 + about 480 + 156 become one builder of about 450 and typed field reads; less the web-only scope code |
| V2 | Home's chat rows (#712 A1) | `chats::open_rows` (`chats.rs:979`) and its `ChatRow` (`chats.rs:1038`) | `wsx-web/src/tasks.rs:1189-1232` (`chat_contacts`, `ChatContact`), `wsx/src/home.rs:1283-1339` | −250 | #712 |
| V3 | chat page | `wsx_core::task::chat::open(dir, project, settings, window) -> ChatView` | `wsx-web/src/tasks.rs:870-1001` (`chat`, 132), `1063-1163` (`ChatPage`, `Manager`, `RowView`, `threads_and_feed`); `wsx/src/task_chat.rs:1709-1837` (`read`, 129) | −130 | span: the two builders share all but the web's attachments and the TUI's picture paths |
| V4 | words, tones, a session's state | the reply's own fields (`TaskRow.word`, `TaskRow.tone` exist; a thread's and a session's are added) | `web/task-words.js:29-32,165-171`, `web/threads.js:57`, `web/store.js:160-180` | −70 | the JS tables and their lookups |
| H1 | agent seat (#712 A9, A10) | `Seat` in `wsx/src/task/agent.rs` | `host.rs:1919-1966` and `chat_runner.rs:2088-2139` (`on_agent`, 0.67 alike); `host.rs:3020-3109` (`wait_for_limit`, `turn_hung`, `resume_after_limit`) and `chat_runner.rs:1268-1384` (`hold_on_account`, `ask_sign_in`, `end_hung_turn`); `host.rs:2458-2604,5534-5574` and `chat_runner.rs:2397-2577` (rotation); `claude.rs:498-553,630-654,971-987` and `pi.rs:205-210,319-329,540-548` | −250 | span × `reach.py twins` likeness of each pair, the smaller copy |
| H2 | host frame | `hosting::run` in `wsx/src/task/hosting.rs` | `host.rs:407-747`, `chat_runner.rs:262-482`, `repo.rs:164-302` (the `run` pairs: 340, 170 and 138 lines) | −120 | a third of the set-up halves (403 lines) |
| H3 | waits | one `Wait` in `Host`, its rule in `wsx_core::task::phase` | `host.rs:2872-3159`; 11 fields of `Host` (`disk_wait`, `disk_queue`, `disk_slot`, `turn_slot`, `load_since`, `load_poll`, `limit_wait`, `limit_attempt`, `limit_queue`, `limit_slot`, `background_wait`) | −100 | a third of 290, from reading `2872-2940` |
| H4 | check runs | one check-run owner in `wsx/src/task` beside `slot.rs` | `host.rs:748-859,1130-1162,2165-2312,3160-3969,5238-5530` (about 1,300 lines) | −250 | 20%, by function names and spans only |
| W1 | HTTP handler frame (#712 S1) | one extractor (app, device, path, query) and a route's needs (`tasks`, `act`, `scope`) declared in `routes::Table` | `wsx-web/src/http.rs`: 81 `async fn`; 225 extractor lines; `with_scope` 17, `with_scope_long` 4, `tasks_allowed` 27, `act_budget` 17, `blocking` 51 | −340 | 225 extractor lines become 81; 21 scoped handlers × 4; the preamble × 60; less a 60-line helper |
| U1 | settings form (#712 A6, A7) | one table of fields (label, value, editor, commit) in `wsx/src/ui/global_settings.rs`; text editing in `ui/input.rs`; agents from `integration::IntegrationTarget` | `global_settings.rs:366-518,519-604,792-869,949-1141` (510 lines), `99-143,167-186`; `ui/routine_editor.rs:10-66,181-203` | −370 | half of the four functions, and #712's A6 and A7 |
| U2 | background read (#712 A3) | one generic reader (thread, channel, last value) | `home.rs:278-291,385-435,463-485,1005-1017`, `task_chat.rs:854-931`, `panel_view.rs:117-173`, `chat_view.rs:133-167,219-236` | −120 | #712 |
| U3 | session mode's keys (#712 S3) | the table of `wsx/src/keys.rs` | `wsx/src/event.rs:520-613` (`translate_key`) | −40 | #712 |
| K1 | enum words (#712 S2) | one `macro_rules!` in `wsx-core` that declares the enum with its words, `ALL` and `parse` | 28 functions, 280 lines (`reach.py fns . '<the pattern of loc-cut.md S2>' --list`); `task/mod.rs:105-115,171-183,224-230`, `task/needs.rs:35-53,131-140`, `task/thread.rs:31-38`, `memory/record.rs:38-64`, `skill/record.rs:28-35` | −110 | 4 lines a function |
| K2 | record log (#712 A4) | one generic log on `jsonl_log.rs` | `memory/record.rs`, `memory/store.rs:261-271`; `skill/record.rs:83-101`, `skill/store.rs:176-186` | −120 | #712 |
| K3 | a request to wsxd (#712 A8) | `Client::ask` | `routine/mod.rs:401-430`, `secret/mod.rs:445-465`, `panel.rs:717-737` | −45 | #712 |
| K4 | a temporary file (#712 A11) | `fs_util::create_temporary` (`fs_util.rs:132-157`) | `wsx-daemon/src/state_store.rs:364-387` | −24 | #712 |
| K5 | config read (#712 S4) | a helper in `wsx-core/src/config/` | `config/project.rs:671-925` (`validate_tasks`, 255 lines), 14 `*File` structs; `config/global.rs` | −120 | low confidence: #712's 30 and a third of the repeated bound checks |
| N1 | near-copies in one file (#712 A2) | a local function each; one `#[command(flatten)]` struct | `ghostty/mod.rs:1149-1180` and `1224-1255`, `1735-1765` and `1842-1872`, `1579-1598` and `1610-1629`; `presentation.rs:181-207` and `317-343`; `wsx-daemon/src/stream.rs:170-196` and `291-315`; `ui/task_chat.rs:369-397` and `466-494`; `cli/args.rs:632-663` and `664-690` | −130 | #712 |
| J1 | browser forms and composer (#712 A5) | `useSubmit` and `copyText` in `web/lib.js`; one composer | `home.js:226-245`, `projects.js:62-76,120-131,222-233`, `tasks.js:416-430`, `pair.js:21-34`; `chat.js:80-88`, `settings.js:217-224` | −106 | #712 |
| D1 | nothing reaches (#712 B1, B3) | — | `task/chat.rs:312` (`open_asks`), `task/mod.rs:704` (`TurnTrigger::Verify`) | −12 | #712 |

Tests:

| Id | What | Where | Lines | How |
|---|---|---|---:|---|
| T1 | tests that draw a screen and compare its text or colour (#712 T1) | 47 tests, 2,239 lines: `app/tests.rs` 19 (1,114), `ui/preview.rs` 10 (389), `ui/workspace_tree.rs` 4 (298), 9 more files | −1,500 | `reach.py tests '<the pattern of loc-cut.md T1>' --list`; one that must stay is written again at the view state at about a third |
| T2 | set-up copied from test to test (#712 T2) | 2,571 `extra` test lines (`clones.py`): `wsx-daemon/src/tests.rs` 489, `app/tests.rs` 413, `runtime/client_tests.rs` 249, `wsx-terminal/src/tests.rs` 143, `live_handoff.rs` 122, the integration tests 951 | −1,800 | 70% of the `extra` lines; the 70% is a guess at what a helper takes |
| T5 | what a view holds, asserted at each client | `task_chat.rs` tests (1,072), `wsx-web/src/tasks.rs` tests (622) | −600 | a third of the two, not read test by test: after V1 to V3 such an assert is the owner's, once, in `wsx-core/tests` |
| T4 | the same assert at two owners (#712 T4) | `wsx/tests/web_chat_scope.rs` reads `for_you` of `GET api/tasks` | −15 | goes with V1 |

Gated (step 14):

| Id | What | Where | Product | Test | Gate |
|---|---|---|---:|---:|---|
| G1 | read-time matching of chat logs from before stored places (#712 C1) | `task/chat_migrate.rs` (752), called at `wsx-web/src/lib.rs:151`, `wsx/src/task/chat_runner.rs:272` | −739 | −300 | `chat_migrate::sweep` reports nothing left on the owner's logs |
| G2 | the move of every task into a topic thread (#718) | `task/chat_topics.rs` (287) | −300 | −477 | one release after #718, and G1's gate |
| G3 | the import of the asched routine store (#712 C2) | `wsx-daemon/src/routine.rs:103,1061-1208` | −150 | −150 | the owner's store is imported |
| G4 | readers of stores written before 0.44 (#712 C6) | `config/global.rs:873-960`, `integration/config_edit.rs:34`, `cache.rs`, `config/project.rs`, 8 serde `alias` lines | −165 | −450 | every machine that matters ran 0.44 once |
| G5 | talking to a wsxd older than the protocol (#712 C7) | `runtime/client.rs`, `cli/daemon.rs` | −110 | −280 | the owner says the transition is over |
| G6 | a look that waits as an ask (#712 C3) | `AskKind::Look`, `Card::Look`, `thread::waiting_looks` | −60 | | the owner's answer |

G1 and G2 together are 1,039 product and 777 test lines (`kinds.py features.txt`, "One-time chat migrations").
The rule for saved data stands over every row: a file the previous release wrote must still open
(`crates/wsx-core/tests/saved/`, `saved_golden`), so a row goes only when the release that wrote its format is
older than the previous one.

## 3. Lines per area, today and target

| Area | Product today | Rows | Cut | Target | Gated on top |
|---|---:|---|---:|---:|---:|
| tasks and chats | 49,392 | H1 to H4, V3 (the half in `task_chat.rs`), K1 (half), D1 | −850 | 48,540 | −1,100 |
| core (rest) | 27,417 | K1 (half), K2, K3, K5 | −340 | 27,080 | −275 |
| TUI | 21,467 | V1 (120) and V2 (130), U1, U2, N1 (one pair) | −760 | 20,710 | |
| daemon | 13,633 | K4, N1 (one pair) | −45 | 13,590 | −150 |
| web server | 13,616 | V1 (280), V2 (120), V3 (70), W1 | −810 | 12,810 | |
| browser | 11,540 | J1, V4 | −175 | 11,365 | |
| wsx (rest) | 5,056 | U3 | −40 | 5,015 | |
| CLI | 5,505 | N1 (one pair) | −20 | 5,485 | |
| terminal | 4,309 | N1 (four pairs) | −70 | 4,240 | |
| other | 306 | | 0 | 306 | |
| **product** | **152,241** | | **about −3,100** | **149,140** | **−1,500** |
| **tests** | **56,966** | T1, T2, T4, T5 | **about −3,900** | **53,050** | **−1,700** |

An area's target is its lines today less the rows of section 2 that fall in it; a row that spans two areas is
split by where its smaller copy lives.

## 4. Build steps

Each step is one task that lands on main by itself with the behaviour unchanged. For every step:

- **Replace, never add beside.** The copy goes in the same change as its one owner arrives; so do the tests
  that only the copy had.
- **Measure first.** Run the row's `reach.py`, `clones.py` or `rg` command on your tree; when what is really
  shared is under a third of the row's lines, say so in the result and do what is real.
- **Before the plan, list every reader.** For each type, function, field or format the step changes: `rg`
  every place that reads it, writes it, stores it in a file or shows it; the review checks that list, not
  only the diff.
- **Proof in the result's `evidence`:** `python3 -B docs/design/loc-cut/lines.py` before and after (the
  area's numbers fall by about the row's; say so when off by more than a third);
  `python3 -B docs/design/loc-cut/clones.py` (`extra` is not higher); the tests named below;
  `wsx task check-run` (the checks, with `budget.py`). When an area drops a whole 250 lines, run
  `python3 -B docs/design/lean-structure/budget.py --set` and commit `budget.json`.
- **Tests:** an integration test at the owner (`crates/*/tests`); no end-to-end journey, no check of screen
  text. A step that changes what a reply or a file holds compares the old and the new code's output over the
  same data the old code wrote (a fixture project, or `crates/wsx-core/tests/saved/current`; the boundary
  refuses the owner's own state, so the lead gives a scratch copy when real data is wanted).
- No step changes `PROTOCOL_VERSION`, `DAEMON_REVISION` or the shape of a saved file, except step 14.

### Step 1. The ceilings (done in #726)

This file, `lean-structure/kinds.py`, `features.txt`, `budget.py`, `budget.json`, and the check in
`wsx.config.yml` and `.github/workflows/ci.yml`.

### Step 2. Test set-up helpers (T2, −1,800 test lines)

- **Goal:** the blocks that tests copy from one another become helpers of their own test file or of
  `tests/common`, so the later steps touch fewer test lines. No product line changes.
- **Files:** `crates/wsx-daemon/src/tests.rs` (489 `extra`; `590-1013` holds one block of about 21 lines six
  times), `crates/wsx/src/app/tests.rs` (413), `crates/wsx-core/src/runtime/client_tests.rs` (249),
  `crates/wsx-terminal/src/tests.rs` (143), `crates/wsx-daemon/tests/live_handoff.rs` (122), then the files
  `python3 -B docs/design/loc-cut/clones.py --files 60` lists with test `extra`.
- **Rule:** a helper takes what is the same and leaves in the test what the test is about; no test is
  removed or loosened.
- **Proof:** `git diff --stat` names test files only; `lines.py` product is 152,241 as before, test falls;
  `clones.py` test `extra` falls from 2,571; `cargo nextest run --workspace --locked` runs the same number of
  tests as before (name both counts).

### Step 3. The web handler frame (W1, −340)

- **Goal:** a handler of `crates/wsx-web/src/http.rs` holds only what it does. One extractor carries the app,
  the paired device, the path and the query; whether a route needs tasks allowed, an action's budget, a
  project's scope or the long timeout is declared where the route is added (`routes::Table`), not written in
  its body.
- **Files:** `crates/wsx-web/src/http.rs`, `crates/wsx-web/src/routes.rs`.
- **Readers to list:** all 81 handlers; `tasks_allowed`, `act_budget`, `blocking`, `with_scope`,
  `with_scope_long`; the web-types writer that reads `Table`'s entries.
- **Unchanged:** every route's path, method, status codes, fault codes and reply type.
- **Tests:** `crates/wsx/tests/web_chat_scope.rs`, `chat_route.rs`, `crates/wsx-web/tests/interact.rs`,
  `types.rs`, `typecheck.rs`. Add one integration test at `wsx-web` that a route declared to need tasks
  answers the same fault when tasks are off, and that an action over its budget is refused: the two checks
  that move.
- **Proof:** `python3 -B docs/design/loc-cut/reach.py routes` names the same routes before and after; the
  generated `web-types/` do not change (`git diff --stat`).

### Step 4. `ProjectView` (V1 with #712 C4, C5, B2; −400)

- **Goal:** a project's tasks, asks, approvals, deploys and chats are built once, typed, in
  `wsx_core::task::view` (`ProjectView`). `ledger::build*` returns it; `ledger::for_agent` serializes it;
  the web's overview reply is it; the TUI reads its fields.
- **Files:** `crates/wsx-core/src/task/ledger.rs`, `view.rs`; `crates/wsx-web/src/tasks.rs` (`Overview`,
  `ForYou`, `ApprovalItem`, `TaskRow`, `build_overview`, `turn_row`, `approval_item`, `overview*`);
  `crates/wsx/src/home.rs`, `chat_view.rs`, `ui/home.rs`, `ui/chat_view.rs` (the `Value` reads);
  `crates/wsx-web/web/tasks.js:794`, `task.js`, `task-api.js`; `crates/wsx-web/web-types/` (written from the
  Rust).
- **Readers to list:** of the ledger's JSON: `wsx chat ledger` (`wsx/src/task/ledger.rs:10`, read by every
  lead), `chat_runner::ledger_summary` (`chat_runner.rs:1680`), `chat_view.rs:161`, `home.rs:1243-1398`,
  `wsx-core/examples/bench_reads.rs`, `wsx/tests/task_ledger.rs`; whether any file stores the ledger (`rg`
  it; none was found by name). Of the web's reply: every browser file that reads `overview`.
- **Unchanged:** the keys and values of `wsx chat ledger` (the lead's instructions name them), what
  `for_agent` blanks of a private chat.
- **Goes with it:** the second list `for_you` beside the Threads list where no reader is left (C4), the
  fields no browser file names (`Overview.last_reply` `tasks.rs:233`, `TaskDetail.landed_commit` `tasks.rs:603`,
  `WorktreeRemoved.branch_deleted` and `ProjectRemoved.halted` `projects.rs:42,60`; B2), and `GET api/tasks`
  with `tasks_all` (`http.rs:1339`) once Home reads the rows (C5; the app badge keeps its source).
- **Tests:** `crates/wsx/tests/task_ledger.rs`, `crates/wsx-core/tests/task_for_you.rs`, `task_for_you_topic.rs`,
  `task_needs.rs`, `home_read.rs`, `crates/wsx/tests/web_chat_scope.rs`, `crates/wsx-web/tests/typecheck.rs`,
  `types.rs`.
- **Proof:** over one fixture project with open, ready, landed and broken tasks, an approval and a deploy:
  `wsx chat ledger` of the old and of the new binary, each through `python3 -m json.tool --sort-keys`, `diff`
  empty; the web's project reply equal but for the removed fields.

### Step 5. Home's chat rows (V2, #712 A1; −250)

- **Goal:** a Home row is `chats::open_rows`' `ChatRow`. The web's `chat_contacts` and `ChatContact` go; the
  TUI's `home::build` draws the row and builds none.
- **Files:** `crates/wsx-core/src/task/chats.rs`; `crates/wsx-web/src/tasks.rs:1189-1232`;
  `crates/wsx/src/home.rs:1243-1398`, `ui/home.rs`; `crates/wsx-web/web/home.js`, `home-line.js`.
- **Readers to list:** every field of `ChatContact` and of the TUI's row against `ChatRow`: a field one
  side needs and the row lacks is added to the row, once.
- **Tests:** `crates/wsx-core/tests/chat_rows_ask.rs`, `chat_rows_talk.rs`, `chats_home_folder.rs`,
  `home_read.rs`, `crates/wsx/tests/web_chat_scope.rs`, `crates/wsx-web/tests/home-line.test.mjs`, the view-state
  tests of `home.rs`.
- **Proof:** the Home reply of the old and the new binary over one fixture with a private chat, a dismissed
  chat and a chat in a folder: equal field by field (name the renamed ones).

### Step 6. `ChatView`, and words from the server (V3, V4; −200)

- **Goal:** one function in `wsx_core::task::chat` opens a chat as a page (`ChatView`: the window's rows,
  the threads and marks made from the whole log, each unanswered message's state, the names, the agent, the
  limit line, the pause). The web adds attachments to its rows, the TUI picture paths; neither arranges.
  A task's, a thread's and a session's word and tone come in the reply; the browser's tables go.
- **Files:** `crates/wsx-core/src/task/chat.rs`, `thread.rs`; `crates/wsx-web/src/tasks.rs:870-1163`;
  `crates/wsx/src/task_chat.rs:1709-1837`; `crates/wsx-web/web/task-words.js`, `threads.js`, `store.js`,
  `bubbles.js`, `tasks.js`; `crates/wsx/src/session_state.rs` (its word for a session, sent by the server).
- **Readers to list:** `ChatPage`, `Manager`, `RowView` in the browser; `View` of `task_chat.rs` in
  `ui/task_chat.rs`; every importer of `WORDS`, `STATE_WORDS`, `wordTone`, `needTone`, `statusTone`,
  `KIND_TONE`, `stateOf`.
- **Tests:** `crates/wsx-core/tests/chat_threads.rs`, `chat_placement.rs`, `chat_talk_window.rs`,
  `chat_old_threads.rs`, `chat_row_message.rs`, `crates/wsx/src/task_chat/view_tests.rs`,
  `crates/wsx-web/tests/thread-aim.test.mjs`, `thread-mark.test.mjs`, `thread-rows.test.mjs`, `talk.test.mjs`,
  `typecheck.rs`. The asserts of T5 that say what a page holds move to `wsx-core/tests`, once.
- **Proof:** over `crates/wsx-core/tests/saved/current/chat` and one fixture chat with threads, an ask and a
  held message: the chat reply of the old and the new binary equal; the words and tones the page shows equal
  (compare the reply's new fields with the old tables' output for every state).

### Step 7. `agent::Seat` and `hosting::run` (H1, H2 with #712 A9, A10; −370)

- **Goal:** what both hosts do with their agent has one owner, `Seat` in `crates/wsx/src/task/agent.rs`: the
  agent with its generation, binary and re-exec, the policy, the turn's record, launch and relaunch, a line
  of its stream (usage, limit, sign-in, a hung turn), and when to rotate. What every host process does first
  has one owner, `hosting::run`: bind the socket, start the reader threads, restore, loop over events with a
  tick. The Claude and Pi adapters share their stream loop as default methods of the adapter.
- **Files:** `crates/wsx/src/task/agent.rs`, `hosting.rs`, `host.rs`, `chat_runner.rs`, `repo.rs`,
  `claude.rs`, `pi.rs`, `limit.rs`.
- **Measure first:** `python3 -B docs/design/loc-cut/reach.py twins` (the `on_agent`, `spawn`, `send`,
  `set_model`, `read_stream`, `progress_text` pairs) and
  `reach.py fns '^(on_agent|wait_for_limit|resume_after_limit|turn_hung|hold_on_account|ask_sign_in|end_hung_turn|rotate|rotation_due|handoff_request|handover)$' --list`.
- **Unchanged:** every line the hosts write to `log.jsonl`, `HostRequest`, `ChatRequest`, the limit and
  sign-in waits' timing, the rotation thresholds.
- **Tests:** `crates/wsx/tests/agent_stream_fakes.rs`, `task_turns.rs`, `task_rotation.rs`, `task_sign_in.rs`,
  `chat_held_turn.rs`, `host_start.rs`, `host_session_end.rs`, `crates/wsx/src/task/stream_tests.rs`,
  `crates/wsx-core/tests/chat_limit.rs`.
- **Proof:** those tests; the scenario `boundary` (`wsx task check-run boundary`).

### Step 8. One wait, one check run (H3, H4; −350)

- **Goal:** `Host` waits through one `Wait` (what it waits on, its ticket or slot, what it resumes), with
  the rule of each cause in `wsx_core::task::phase`; a check run has one way in and one way out whoever asked
  (the result's checks, the worker's `check-run`, the touched scenarios, the landed ones).
- **Files:** `crates/wsx/src/task/host.rs` (`2872-3159`; `748-859`, `1130-1162`, `2165-2312`, `3160-3969`,
  `5238-5530`), `slot.rs`, `crates/wsx-core/src/task/phase.rs`, `schedule.rs`.
- **Measure first:** H4 was sized by names only. Read the four ways in and the three ways out, write in the
  plan what they share, and build that; when it is under a third of 250 lines, say so.
- **Unchanged:** `WaitOn`'s stored words, the `LogEvent`s written, the slot files, a stored check result by
  tree, the order in which a waiting host is admitted.
- **Tests:** `crates/wsx/tests/task_disk.rs`, `task_check_run.rs`, `task_checks.rs`, `task_workflow.rs`,
  `task_lifecycle.rs`, `task_look_round.rs`, `crates/wsx-core/tests/schedule_turns.rs`, `task_turn_queue.rs`.
- **Proof:** those tests; the scenario `boundary`.

### Step 9. The TUI: one reader, one settings table, one key table (U1, U2, U3 with #712 A3, A6, A7, S3; −530)

- **Goal:** a screen that reads in the background uses one generic reader (a thread, a channel, the last
  value) in place of its own `poll`, `check`, `apply` and `is_idle`. The settings form is one table of fields
  (label, shown value, editor, commit) in place of four `match`es; its text editing is `ui/input.rs`'s; the
  routine editor's agent list is `integration::IntegrationTarget` and `Custom`. Session mode's keys are a
  table of `keys.rs`, as chat mode's are.
- **Files:** `crates/wsx/src/home.rs`, `task_chat.rs`, `chat_view.rs`, `panel_view.rs`; `ui/global_settings.rs`,
  `ui/routine_editor.rs`, `ui/input.rs`; `event.rs:520-613`, `keys.rs`.
- **Unchanged:** every key, every setting's bounds and stored value, when a screen reads again
  (`refresh.rs`).
- **Tests:** the key and settings tests of `crates/wsx/src/app/tests.rs` and `ui/global_settings.rs` (at the
  view state), `ui/input.rs`' tests, `crates/wsx-core/tests/auto_collapse_config_contract.rs`.
- **Proof:** those tests; `reach.py twins` no longer lists `poll`, `check`, `apply`, `is_idle`, `backspace`,
  `left`, `label` between these files.

### Step 10. Core: enum words, record log, `Client::ask`, config, unreached (K1, K2, K3, K5, D1; −410)

- **Goal:** an enum's words are declared once with the enum (one `macro_rules!` in `wsx-core` gives `as_str`,
  `ALL` and `parse`); the memory store and the skill store are one generic record log on `jsonl_log.rs`; one
  `Client::ask` maps the three failure kinds for `routine`, `secret` and `panel`; config values are read
  through one helper that carries the bound check; `open_asks` and `TurnTrigger::Verify` go.
- **Files:** `crates/wsx-core/src/task/mod.rs`, `needs.rs`, `thread.rs`, `skills.rs`, `policy.rs`,
  `memory/`, `skill/`, `jsonl_log.rs`, `routine/mod.rs`, `secret/mod.rs`, `panel.rs`, `runtime/client.rs`,
  `config/project.rs`, `config/global.rs`.
- **Readers to list:** for each enum, every file and wire message that stores its word: the macro's word
  must equal today's `as_str` for every variant (print both tables, `diff` empty). For the record log: every
  file the two stores write.
- **Unchanged:** every stored and sent word; the JSONL line of a memory and a skill record; the words of
  each failure kind.
- **Tests:** `crates/wsx-core/tests/saved_golden.rs`, `saved_tolerant.rs`, `saved_coverage.rs`,
  `skill_store.rs`, `memory.rs`, `task_turns_config.rs`, `agent_memory_contract.rs`,
  `agent_restore_config_contract.rs`, `auto_collapse_config_contract.rs`, `crates/wsx-daemon/tests/secret_store.rs`,
  `crates/wsx/tests/routine_wsxd_lifecycle.rs`.
- **Proof:** those tests; the scenario `memory`; `reach.py fns . '<the pattern of loc-cut.md S2>'` falls
  from 28 functions.

### Step 11. Near-copies in one file, and the temporary file (N1, K4; −150)

- **Goal:** each pair of section 2's N1 becomes one local function (for `cli/args.rs` one flattened argument
  struct); `wsx-daemon/src/state_store.rs:364-387` uses `fs_util::create_temporary`.
- **Files:** `crates/wsx-terminal/src/ghostty/mod.rs`, `presentation.rs`, `crates/wsx-daemon/src/stream.rs`,
  `state_store.rs`, `crates/wsx/src/ui/task_chat.rs`, `crates/wsx/src/cli/args.rs`.
- **Unchanged:** the terminal path's speed, the state file's mode, every CLI flag and its help.
- **Tests:** `crates/wsx-terminal/src/tests.rs`, `crates/wsx-daemon/src/tests.rs`, `crates/wsx/src/cli/tests.rs`.
- **Proof:** those tests; `scripts/bench-terminal.sh` before and after, not slower (name both numbers);
  `clones.py --fold --window 100 --product --top 30` no longer lists the pairs.

### Step 12. Browser forms and composer (J1, #712 A5; −106)

- **Goal:** one `useSubmit` (busy, error, done) and one `copyText` in `crates/wsx-web/web/lib.js`; the
  session chat's and the lead chat's composer share their `send` and `keydown`.
- **Files:** `crates/wsx-web/web/home.js`, `projects.js`, `tasks.js`, `pair.js`, `chat.js`, `settings.js`,
  `markdown.js`, `lib.js`.
- **Unchanged:** what each form shows while busy and on an error; no new control (the composer pill stays as
  it is).
- **Tests:** the `*.test.mjs` of `crates/wsx-web/tests` (run by `interact.rs`), `typecheck.rs`; the design
  lint (`scripts/design-lint.js`) over the rendered page.
- **Proof:** those; `reach.py twins` no longer lists `submit` and `copy` between these files.

### Step 13. Screen tests at the view state (T1, T5, T4; −2,100 test lines)

- **Goal:** no test draws a screen and compares its text or colour (AGENTS.md "Test placement"). A test of
  the 47 whose behaviour nothing else covers is written again at the view state or the render function's
  input; the rest go. After steps 4 to 6, what a view holds is asserted once in `wsx-core/tests`, not again
  at each client.
- **Files:** `crates/wsx/src/app/tests.rs` (19 tests, 1,114 lines), `ui/preview.rs` (10, 389),
  `ui/workspace_tree.rs` (4, 298), `ui/routine_editor.rs`, `task_chat.rs`, `ui/input.rs`, `ui/confirm.rs`,
  `ui/terminal_title.rs`, `ui/config_modal.rs`, `ui/search_feedback.rs`, `review.rs`, `ui/workspace_nav.rs`;
  `crates/wsx-web/src/tasks.rs` tests.
- **List first:** `python3 -B docs/design/loc-cut/reach.py tests '<the pattern of loc-cut.md T1>' --list`;
  for each test say in the plan: goes (what else covers it), or stays as a view-state test.
- **Proof:** the same command finds no test; the result names every removed test and what covers its
  behaviour; no product line changes.

### Step 14. Gated removals (G1 to G6), one task per gate

- **Goal:** remove a reader of data or of a daemon that no supported release writes any more, with its
  tests (#712 T3; `reach.py tests '(?i)legacy|migrat|asched|unadvertised|incompatible_daemon' --list`: 72
  tests, 2,439 lines today, of which the ones that test a removed function go).
- **Before the plan:** show the gate holds (for G1, `chat_migrate::sweep` reports nothing left; for G2 to G5
  the owner's word), and list every file that stores the old shape.
- **Proof:** `crates/wsx-core/tests/saved_golden.rs` over the folders the owner still supports;
  `scripts/saved-shape.sh`; the `saved/` folders older than the supported release are removed in the same
  change.

## 5. The owner's picks (no step does these)

Lines of `kinds.py features.txt` and of #712's section 7. No row is a recommendation.

| Pick | Product | Test | Note |
|---|---:|---:|---|
| rustfmt `max_width = 120` | | | 195,199 Rust lines become 182,106 (−13,093), tests included. No behaviour; one commit that every open task copy rebases over. Measured on a scratch copy with `rustfmt --edition 2021 --config max_width=120` |
| the same with `use_small_heuristics = "Max"` | | | 163,934 (−31,265) |
| Comments | 14,686 | | 9.6% of product, 6,556 of them in tasks and chats. A rule (the contract in `docs/`, a comment only for the why) takes perhaps a third |
| TUI chat mode: the chats' second client | 11,112 | 3,061 | Home, a chat, the Threads list in the terminal, beside the web's |
| Web session chat: a session's agent in the browser, beside the lead chat | 4,789 | 64 | |
| Secrets | 2,704 | 1,010 | |
| Web media, compact copies, viewer, files | 2,320 | 120 | |
| Private chats and the local floor | 1,747 | 116 | and `wsx/tests/private_chat.rs`, `floor_gate.rs` |
| Pi adapter | 548 | | |
| #712 section 7 | | | memory 3,749; routines 2,515; plugins and panels 1,627; live handoff 1,598 (and 1,668 test); skills 1,500+; stale worktrees 1,341; 13 unused agent integrations 500 to 900; web themes 497 |
| Saved data and daemons older than the previous release | 1,500 | 1,700 | the gates of step 14 |

## 6. Keeping it from growing back

`docs/design/lean-structure/budget.json` holds each area's product and test lines, rounded up to the next 250.
`python3 -B docs/design/lean-structure/budget.py` passes when the file says what the tree says. It is the
fifth of `wsx.config.yml`'s `checks` and a step of `ci.yml` (about 3 s).

```mermaid
stateDiagram-v2
    [*] --> Within: the area's lines are in the 250 under its ceiling
    Within --> Over: a change adds past the ceiling
    Within --> Under: a change cuts a whole 250
    Over --> Within: the change cuts, or runs budget.py --set and says why the area grows
    Under --> Within: the change runs budget.py --set (the ceiling falls)
```

- **Over** fails the check: the worker cuts what the change made unneeded, or raises the ceiling with
  `--set`. The raised number is a line of the change's diff, so the lead and the owner see each area that
  grows and by how much.
- **Under** fails too: a cut lowers its ceiling in the same change, so the room it made is not filled again
  unseen.
- The 250 lines are room for a fix or a test without touching the file. Two tasks that change one number
  conflict on its line at the rebase (take either side, run `--set`); with no room every task would change one.
  `STEP` in `budget.py` is the one place to change it.
- Verified: on main `budget.py` passes; on a scratch clone with a 300-line file added to one area it fails
  and names that area (the task's result holds both runs).

## What was not read

- `host.rs`' check runs (H4), both hosts' rotation bodies, the CLI's printers (`task/cmd/`, 4,942 lines with
  the argument types): sized by names and spans.
- wsxd, `wsx-terminal` and TUI session mode beyond #712's rows.
- No clean-build baseline (CPU seconds, `target` size): step 2 records it with the commands of
  `docs/design/loc-cut.md` "How each cut is verified".
- Every step's first `wsx task check-run` in a seeded copy can fail `saved_coverage` and `saved_chat_folder` at
  0.01 s (`env!("CARGO_MANIFEST_DIR")` baked at the seed's path): rebuild the crate, and the result stays until a
  commit changes the tree (AGENTS.md "Seeded task copy").
