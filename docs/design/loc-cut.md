# Cutting wsx's lines: what can go (#712)

Status: a finding, nothing is cut. The owner and the lead pick rows; other workers build them.
Owner (wsx 8797, 8804): "cut out most lines where possible dedupe and optimize loc", "yes for refactor".

**Result.** wsx has little fat of the mechanical kind. With the same behaviour, about 7,700 of 197,836 lines
(3.9%) can go: about 2,700 of 146,198 product lines (1.8%) and up to 5,000 of 51,638 test lines (9.7%).
Exact copies are 539 product lines (0.4%). No dependency is unused, every HTTP route has a reader, one `pub`
function has none. A larger cut is a feature the owner drops (section 7), not a clean-up.

**Assuming:** every "lines" number that is not a script's count is an estimate, and its row says how it was
made. Nothing was built or run; the finding is from reading, `rg` and the scripts below. Every number and
`file:line` is of main at `716845f1`; on a later tree the scripts print today's places.

## How it was measured

Scripts in `docs/design/loc-cut/` (Python 3.9, standard library, read only, about 3 s each). Vendored and
generated files are left out (`common.py` `SKIP`: `vendor/`, Ghostty `bindings.rs`, `lovely-mermaid/`, `web-types/`).

| Script | What it counts |
|---|---|
| `lines.py` | lines per area, product and test apart (a test file, or a file's `#[cfg(test)] mod` blocks). It also counts the web client's CSS and HTML (1,696 lines of the browser row, `wc -l`), which the other scripts do not read |
| `clones.py [--fold] [--window N] [--product] [--files N]` | copies by a token-window hash over Rust and JS. `dup` = lines inside any copy, `extra` = lines of every copy after the first; a list that equals itself one row on is not a copy. `--fold` turns names, strings and numbers into one mark, so copies with other names are found |
| `reach.py items\|variants\|fields\|routes\|twins` | names nothing reads (by name count, no compiler), routes no browser file names, one function name defined in two files with how alike the bodies are |
| `reach.py tests '<regex>'`, `reach.py fns '<name>' '<body>'` | how many tests or functions match, and their lines: sizes one idiom |
| `deps.py [--without a,b]` | per Cargo dependency: uses of its name in the crate's sources, features on, and the `Cargo.lock` packages and registry Rust lines only it brings |

Today (`lines.py`):

| Area | Product | Test |
|---|---:|---:|
| tasks and chats (`wsx-core/src/task`, `wsx/src/task`, `task_chat.rs`) | 45,798 | 2,361 |
| core, the rest | 26,513 | 5,444 |
| TUI (`ui/`, `app/`, `app.rs`, `home.rs`) | 20,713 | 10,992 |
| integration tests (`crates/*/tests`) | 0 | 22,284 |
| daemon | 13,316 | 5,333 |
| web server | 13,491 | 842 |
| browser | 11,396 | 0 |
| wsx, the rest | 4,851 | 2,023 |
| CLI | 5,505 | 868 |
| terminal (without the bindings) | 4,309 | 1,461 |
| other (`wsx-mermaid/src`, `tools/xtask`) | 306 | 30 |
| **total** | **146,198** | **51,638** |

Copies (`clones.py`):

| Pass | Product `dup` / `extra` | Test `dup` / `extra` | Reading |
|---|---:|---:|---|
| exact, 60 tokens | 1,153 / 539 | 3,815 / 2,329 | real copies; two thirds are test set-up |
| folded, 100 tokens | 1,943 / 1,130 | 4,331 / 2,584 | copies with other names; the rows of section 1 |
| folded, 50 tokens, product only | 13,981 / 8,884 | — | an upper bound only: a list of struct fields or clap arguments matches any other list. Used to find where to read (`--files`), not as a number to cut |

The older audit `docs/design/unify/README.md` (#679 to #681 era) already found the leftovers of dropped
features. Its rows that are still in the code are repeated here with "unify row n" and checked against today's tree.

## 1. Duplicates and near-copies

| # | What | Where | Lines | How estimated | Shared owner | Risk and cover |
|---|---|---|---:|---|---|---|
| A1 | Home's chat rows built three times | `chats::open_rows`, web `chat_contacts` (`wsx-web/src/tasks.rs`), TUI `home.rs:1255-1273` re-reading the ledger's JSON | −250 | unify row 3's estimate | `chats::open_rows`; web and TUI draw `ChatRow` | a row field one side needs is lost: `wsx-core/tests/chat_rows_ask.rs`, `chat_rows_talk.rs`, `wsx/tests/web_chat_scope.rs`, `wsx-web/tests/typecheck.rs` |
| A2 | Near-copies inside one file (alike with names folded; lines the same in both: 31 of 32, 22 of 31, 12 of 20, 25 of 27, 20 of 27, 23 of 30, 24 of 32) | `ghostty/mod.rs:1149-1180` and `1224-1255`, `1735-1765` and `1842-1872`, `1579-1598` and `1610-1629`; `presentation.rs:181-207` and `317-343`; `wsx-daemon/src/stream.rs:170-196` and `291-315`; `ui/task_chat.rs:262-291` and `357-386`; `cli/args.rs:632-663` and `664-690` | −130 | the 157 lines that are the same in both ranges of the 7 pairs (`clones.py --fold --product` finds them, `diff` of the two ranges counts them), less 4 a pair for the call | a local function each; for `cli/args.rs` one `#[command(flatten)]` argument struct | terminal paths are hot: `wsx-terminal/src/tests.rs`, `scripts/bench-terminal.sh`; `cli/tests.rs` |
| A3 | The TUI's background read written per screen: `poll` ×3, `check` ×3, `apply` ×2, `is_idle` ×2 | `home.rs:385-435`, `task_chat.rs:812-857`, `panel_view.rs:117-173`; `chat_view.rs:133-236`, `home.rs:278-291,463-485,988-1000`, `task_chat.rs:781-808` | −120 | the smaller copies, `reach.py twins` (0.50 to 0.65 alike) | one generic reader (thread, channel, last value) the three screens use | a screen stops refreshing: `app/tests.rs`, `task_chat.rs` tests |
| A4 | Memory store and skill store are two record logs of one shape | `memory/record.rs` (162) + `memory/store.rs` (765); `skill/record.rs` (101) + `skill/store.rs` (652). Shared function names: `append as_str fold from_str get load lock usage`; `load` 0.94 alike, `fold` 0.83 | −120 | 8 shared functions × about 15 lines | one generic record log on `jsonl_log.rs` (104 lines, exists) | a record written by today's code is not read: scenario `memory`, `wsx-core/tests/skill_store.rs` |
| A5 | Browser forms: `submit` ×6, `copy` ×3, the composer's `send` and `keydown` ×2 | `home.js:226-245`, `projects.js:62-76,120-131,222-233`, `tasks.js:402-416`, `pair.js:21-34`; `chat.js:80-88`, `markdown.js:132-140`, `settings.js:217-224`; `chat.js:597-636`, `tasks.js:293-318` | −106 | the smaller copies (`twins`, 0.52 to 0.73 alike) | one `useSubmit` and one `copyText` in `lib.js`; one composer (the session chat's and the task chat's) | a form loses its busy or error state: `wsx-web/tests/*.test.mjs`, `typecheck.rs` |
| A6 | Two agent lists with their label tables | `integration/model.rs:6-92` (`IntegrationTarget`, 17) and `ui/routine_editor.rs:8-66` (`RoutinePreset`, 15) | −60 | the preset's enum, `ALL` and `label` | `IntegrationTarget`; the editor adds only `Custom` | a preset's command changes: `ui/routine_editor.rs` tests |
| A7 | A text field edited three times: `backspace`, `left`, `label` | `ui/input.rs:71-86`, `ui/routine_editor.rs:181-203`, `ui/global_settings.rs:167-186` | −60 | the smaller copies (0.57 to 0.81 alike) | the field in `ui/input.rs` | cursor on wide characters: `ui/input.rs` tests |
| A8 | One request to wsxd written three times | `routine/mod.rs:400-429`, `secret/mod.rs:445-465`, `panel.rs:717-737` (0.72 to 0.80 alike) | −45 | two of three copies less the helper | one `Client::ask` that maps the three failure kinds | an error kind changes its words: `wsx/tests/routine_wsxd_lifecycle.rs`, `wsx-daemon/tests/secret_store.rs` |
| A9 | The chat host and the task host each handle an agent event | `task/chat_runner.rs:2095-2146`, `task/host.rs:1818-1865` (0.67 alike) | −40 | the smaller copy less the differences | one function in `task/agent.rs` | usage or limit handling differs between the two: `wsx/tests/agent_stream_fakes.rs`, `task_workflow.rs` |
| A10 | Claude and Pi adapters: `read_stream`, `progress_text`, `set_model`, `send`, `spawn` | `task/claude.rs:495-651,968-984`, `task/pi.rs:205-329,540-548`, `task/agent.rs:276-318` | −40 | the smaller copies (0.50 to 0.68 alike) | default methods on the adapter trait in `task/agent.rs` | `task/stream_tests.rs`, `agent_stream_fakes.rs` |
| A11 | A temporary file made the same way twice | `fs_util.rs:132-157`, `wsx-daemon/src/state_store.rs:364-387` (0.79 alike) | −24 | the daemon's copy | `fs_util::create_temporary` | file mode of the state file: `wsx-daemon/src/tests.rs` |
| A12 | The rest of the folded copies, not read one by one | `clones.py --fold --product --top 80` | not sized | the folded pass has 1,130 `extra` product lines in all; some are the rows above, some are lists of one shape (`wsx-web/src/assets.rs:22-59`) | — | not counted in the totals |

Rust against JS (the TUI's and the web's view logic): `twins` finds four small pairs only (`gauge`, `pick`,
`name_problem`, `lead_color`, 6 to 9 lines). The view rules already live in core (`thread`, `needs`, `status`);
the copy that is left is A1.

## 2. Code nothing reaches

| # | What | Where | Lines | How checked | Risk and cover |
|---|---|---|---:|---|---|
| B1 | `open_asks` | `wsx-core/src/task/chat.rs:306-315` | −10 and its 5 test uses | `reach.py items`: 0 product uses, 5 in tests | none: tests only |
| B2 | Reply fields no browser file names: `Overview.last_reply`, `TaskDetail.landed_commit`, `WorktreeRemoved.branch_deleted`, `ProjectRemoved.halted` | `wsx-web/src/tasks.rs:233,599`, `projects.rs:42,60` | −15 | `reach.py fields`, then `rg` of the snake and camel name in `crates/wsx-web/web`: 0 | `wsx-web/tests/types.rs`, `typecheck.rs` |
| B3 | `TurnTrigger::Verify` | `wsx-core/src/task/mod.rs:683-684` | −2 | `reach.py variants`: 0 uses; its comment says only a log from before looks holds it | an old log line fails to parse: goes with C6 |
| B4 | `scripts/chat-context-measure.py` | 895 lines, named only by `docs/design/chat-context/` | −895 (scripts, outside the totals) | `rg -l -F chat-context-measure.py`: two files of that finished design | the measurement cannot be rerun |

Checked and reached: all 78 routes (`reach.py routes`: 76 named in the browser files, `/manifest.webmanifest` and
`/assets/{build}/{name}` by the page itself). Every CLI subcommand that is named once in code (`daemon recover`,
`plugin reload`, `group ls`, `session peek`, `chat goal`, `web vapid`, `session send-text`) is named in docs, the lead's
instructions or a skill (`rg -l -F`, 1 to 6 files each). The `Review*` variants with no use are filled by serde from
`scripts/wsx-git-review.py`. Private dead code is zero by the clippy gate. `items` also lists `WsxAgentStatusPlugin`
(`wsx-core/integrations/common/wsx-opencode-agent-status.js:50`): opencode loads that plugin by name, so it stays. `fields` lists 50 fields never read as
`.name`; apart from B2 they are written to JSON for the CLI's `--json`, the agents' ledger or disk.

## 3. Dropped or replaced features still served

Read: the lead's `notes/decisions.md` whole (207 lines; it is in wsx's task chat notes, outside this repository, and
the numbers such as 7309 are the owner's message numbers there), `wsx memory search`, `docs/design/unify/README.md`.

| # | What | Decision | Where | Lines | Gate | Risk and cover |
|---|---|---|---|---:|---|---|
| C1 | Read-time matching of chat logs from before stored places | places are stored (7309); the module says to delete it once no log holds `"to":[` (unify row 2) | `task/chat_migrate.rs` (734), calls `wsx-web/src/lib.rs:151`, `wsx/src/task/chat_runner.rs:271`; its test file is counted in T3, not here | −736 | `chat_migrate::sweep` reports nothing left on the owner's logs | an unswept log shows messages in the wrong place: `wsx-core/tests/chat_threads.rs` proves the stored model |
| C2 | The one-time import of the old asched routine store | one scheduler (10-31) | `wsx-daemon/src/routine.rs:103-160,1028-1175` (`import_asched` at 1063, 113 lines; `AschedProject`, `AschedRuntime`; `asched_root` at 103) | −150 | the owner's store is imported (`ASCHED_ROOT` unset, routines listed by `wsx routine list`) | a second machine with an asched store: none known. It is also wsxd's only use of `toml` (`routine.rs:1038-1115`), so wsxd drops that dependency |
| C3 | A look that waits as an ask | a look is a plain message, nothing waits (7679; unify row 1, question 1 still open) | `AskKind::Look`, `Card::Look`, `thread::waiting_looks`: 14 lines outside tests name them (`rg -c 'AskKind::Look\|Card::Look\|waiting_looks'`), `waiting_looks` is 30 lines | −60, low confidence | the owner's answer | changes when the owner is called: `task_look.rs`, `task_needs.rs` |
| C4 | For you as a second list | For you is a mark of the Threads list (7125, 7535; unify row 4) | `ForYou` in `wsx-web/src/tasks.rs:225-251,379,709`, `home.rs:1255`, `web/tasks.js:772`, `web/task.js:167` | −60 | none | `typecheck.rs`, `task_for_you.rs` |
| C5 | The Overview payload and `GET api/tasks` | the Overview is abandoned (7240; unify row 7) | `http.rs:90` `tasks_all`, `tasks::overviews`, `loadTasks`/`readingAll` (20 lines in 5 browser files) | −40 | after A1 (its readers move to Home's rows) | the app badge and `chatPlace` lose their source: `web_chat_scope.rs` |
| C6 | Readers of stores written by wsx before 0.44 | owner's pick: "nobody will use this anyway" (8214) was said of tags, not of data | `config/global.rs:862-955` (`migrate_reserved_names` 49, `stored_data_needs_migration` 35), `integration/config_edit.rs:6-76` (`migrate_commands` 43), `cache.rs:253-290` (17+3), `config/project.rs:1208` (10), 8 serde `alias` lines ("released 0.43.0", `TaskCommandFile.public`) | −165 (the sum of the named functions and lines) | every machine that matters has run 0.44 once | a machine upgraded from older loses tabs, groups or dismissals: the tests are the ones removed (T3) |
| C7 | Talking to a wsxd older than the running protocol | AGENTS.md keeps protocol-11 daemons usable "until their one-time transition" | `runtime/client.rs:1632-1637,2333-2348,2428-2490` (85 lines in 4 functions), `cli/daemon.rs:271-291` (21) | −110 (their callers not counted) | the owner says the transition is over | an old running wsxd must be stopped by hand: `client_tests.rs`, `protocol.rs` tests (T3) |

Gone already, checked: To check, the Usage sheet, `Home::you`, `api/tasks/for-you`, trial and batch, derived chats, role rooms
(`rg`: only migration code, tests and doc text name them).

## 4. Tests

| # | What | Where | Lines | How counted | Risk |
|---|---|---|---:|---|---|
| T1 | Tests that draw a screen and compare its text or colour (rule: no check of exact visible screen content) | 47 tests: `app/tests.rs` 19, `ui/preview.rs` 10, `ui/workspace_tree.rs` 4, `ui/routine_editor.rs` 3, 8 more files | −2,239 | `reach.py tests '(?s)(TestBackend\|buffer_text\|buffer_lines\|\.buffer\(\)).*(symbol\(\)\|\.fg\b\|\.bg\b\|Color::\|contains\("\|assert_eq!\([^;]*"[^"]+")' --list` | they are the only cover of some render functions (title bar geometry, preview order). A test that must stay is rewritten at the view state, about a third of its size; the design lint covers the look |
| T2 | Set-up copied from test to test | `wsx-daemon/src/tests.rs` 489 `extra` lines (`590-1013` holds one block of about 21 lines six times), `app/tests.rs` 397, `runtime/client_tests.rs` 249, `wsx-terminal/src/tests.rs` 143, `wsx-daemon/tests/live_handoff.rs` 108, 37 more test files | −1,600 | 70% of the 2,329 `extra` test lines (`clones.py --files 400`); the 70% is a guess at what a helper can take | none for the product; a helper that hides what a test sets up |
| T3 | Tests of what section 3 removes, by row | C1: `wsx-core/tests/chat_migrate.rs`, the file (286). C2: `routine_wsxd_lifecycle.rs:442,479` (150). C6: `cache.rs` 11 tests (257), `config/global.rs` 6 (82), `config/project.rs` 4 (80), `integration/mod.rs:373` (29). C7: `client_tests.rs:588,795,837,905` (243), `cli/tests.rs:450` (38) | −1,165 | `reach.py tests '(?i)legacy\|migrat\|asched\|unadvertised\|incompatible_daemon' --list` names 64 tests (2,097 lines); the 30 that test a function a row of section 3 names are kept here, read by name | each goes only with its row. Left out as tests of contracts that stay: `protocol.rs` and `domain.rs` decoding of older wire JSON (AGENTS.md "Protocol evolution"), `auto_collapse_config_contract.rs`, `live_handoff.rs:609`, `wsx-daemon/src/tests.rs:4068` |
| T4 | The same assert at two owners | `wsx/tests/web_chat_scope.rs:291` reads `for_you` of `GET api/tasks` and repeats `chat_rows_ask.rs` (unify row 3) | −15 | read | goes with C4 and C5, which remove what it reads |

The rows add to 5,019. T2 overlaps T1 and T3 where a copied block sits in a removed test; that overlap is not
measured, so the test total is "up to 5,000".

Not found: an end-to-end journey (`crates/wsx/tests/no_screen_journeys.rs` guards it; `boundary` and `memory` are the two
declared scenarios). Unit tests that prove nothing: no script can tell. One pattern was tried, a test of at most 12
lines that compares a name's text to a literal (`reach.py tests '(?s)\A(?=(?:[^\n]*\n){0,11}[^\n]*\Z).*(as_str|label|name|words|to_string)\(\),\s*"' --list`):
2 tests, 17 lines, and neither restates a table (`ui/mod.rs:1064`, `mentions.rs:131`).

## 5. Shorter with the same behaviour

| # | What | Where | Lines | How estimated | Shared owner | Risk and cover |
|---|---|---|---:|---|---|---|
| S1 | 78 HTTP handlers repeat two to four lines of extractors (`State`, `Paired`, `UrlPath`, `Query`), `tasks_allowed`, `with_scope(..).map(Json)` | `wsx-web/src/http.rs` (1,597 lines in handlers; `1600-1668` shows six in a row) | −150 | 221 extractor lines become 78 (`rg -c '^    (State\(\|Paired\(\|UrlPath\(\|Query\(\|Json\(input\)\|headers: HeaderMap)'`: 221; `reach.py fns . 'State\(app\): State<Shared>'`: 78 functions), 2 lines in each of 21 scoped handlers, less a 40-line helper | one extractor that carries app, device, path and query, and a `scoped` wrapper for the 21 handlers that call `with_scope` (17) or `with_scope_long` (4) | a handler loses its permission or budget check: `wsx/tests/web_chat_scope.rs`, `chat_route.rs`, `wsx-web/tests/interact.rs` |
| S2 | Enum text tables written as functions | 25 functions, 250 lines (`as_str` ×10, `name` ×3, `words` ×3, `label` ×3, 6 more); `task/mod.rs:99-109,167-179,220-226` | −100 | 4 wrapper lines × 25: `reach.py fns . '(?s)\A(?=(?:[^\n]*\n){3,19}[^\n]*\Z)[^{]*-> &(.static )?str \{\s*match \*?self \{\s*(\S+ => "[^"]*",\s*){2,}\}\s*\}\Z'` (a function of at most 20 lines that is only a `match self` of names to texts) | one `macro_rules!` in core that declares the enum with its text, `ALL` and `parse` | a stored word changes: serde tests of each store |
| S3 | Session mode's keys are a `match` of 50 arms; chat mode has a key table | `wsx/src/event.rs:508-601` `translate_key` (a letter with and without Shift, or a letter and an arrow, takes three lines each), `wsx/src/keys.rs` (431 before its tests) | −40 | (16 Shift pairs + 4 arrow pairs) × 2 lines (`rg -c` of the `SHIFT .. \| NONE ..` arm: 16) | the table of `keys.rs` for both modes | a key stops working: `app/tests.rs` key tests |
| S4 | Config read as `if let Some(x) = file.a { config.a = x }` | `config/project.rs` (26 such blocks, 13 `*File` structs), `config/global.rs` (6) | −30 | 32 blocks × about 1 line with a small `set` helper (`rg -c 'if let Some\(\w+\) = \w+\.\w+ \{$'`); low confidence | a helper in `config/` | a bound check is skipped: `wsx-core/tests/*config_contract.rs` |

Looked at and left: 340 lines of `#[serde(skip_serializing_if = ..)]` could become one attribute per struct with
`serde_with`, but that adds a proc-macro crate to every build. Cron, dotenv and markdown parsing are already a
library or a small owner each.

## 6. Dependencies (lines to build, not wsx's lines)

`deps.py`: no dependency is unused (a package count is of `Cargo.lock`, which lists every target, so it can hold a
package macOS never builds); each crate's sources name every dependency it lists (fewest: `base64`,
`tokio-stream`, `aes-gcm`, `unicode-segmentation`, `pulldown-cmark`, 1 use each). Features: tokio's six and axum's
five are each used (`rg` counts in `wsx-web/src`: signal 2, time 6, net 1, sync 13, macros 7, `Json` 164, `Query` 37, `ws` 15).

| # | Crate | Dependency | What | Leaves the build | Risk and cover |
|---|---|---|---|---|---|
| P1 | wsx-web, wsx-daemon | `p256`, `hkdf`, `aes-gcm` | a second crypto stack beside `ring`, which `ureq`'s rustls already builds. Web push (ECDH, HKDF, AES-128-GCM, the VAPID signature) and wsxd's passkey check can use `ring` | 28 packages, 74,018 Rust lines (`deps.py --without p256,hkdf,aes-gcm`) | the stored VAPID key needs `ring`'s PKCS#8 form; wsxd then links `ring`: the push test in `wsx-web/src/push.rs`, `wsx-daemon/tests/secret_store.rs` |
| P2 | wsx-web | `tokio-stream` (one `use`, two places) | `ReceiverStream` around the event stream's channel (`http.rs:918`) and `StreamExt::next` on an upload's body (`http.rs:1977-1982`). `futures-util` does both and is already built (`cargo tree -i futures-util`: axum) | 2 packages, 28,015 lines (`tokio-stream`, `tokio-util`) | the event stream ends differently when its task returns: `wsx/tests/web_chat_scope.rs` reads `/api/events`; no test names the upload route (`rg -l 'api/media' crates/*/tests`: none), so the task adds one |
| P3 | wsx | `clap` default features | wsx turns on the defaults; `color` brings `anstream` (`cargo tree -i anstream`: only `clap_builder`). `default-features = false` with `std derive help usage error-context` | `anstream`, `anstyle-parse`, `anstyle-query`, `anstyle-wincon`, `colorchoice`, `utf8parse`, `is_terminal_polyfill`; not sized: needs `cargo tree -e features` | `--help` loses colour and "did you mean": owner's pick; `cli/tests.rs` |
| P4 | wsx-core | `yaml_serde`, `serde_ignored` | YAML only for `wsx.config.yml` and the ir index config; TOML and JSON are the other two formats | 3 packages, 27,811 lines | owner's pick: every project's `wsx.config.yml` is rewritten in another format |
| P5 | wsx-core, wsx-daemon, wsx-web | `toml` | TOML for the global config, the cache, site, theme and routine files | 6 packages, 63,523 lines | owner's pick: five stored files change format |

P4 and P5 are one choice: one config format in place of two frees one of the two rows.

## 7. What each feature costs (the owner's picks, not counted)

Past section 1 to 6 the lines are features. Product lines, for the sit-down; no row is a recommendation.

| Feature | Where | Lines |
|---|---|---:|
| Agent integrations for 17 agents (the owner runs Claude and Pi) | `wsx-core/src/integration` 2,922, `wsx-core/integrations` 825, per-agent arms (6 to 27 lines each) | 3,750; dropping the 13 unused agents is about −500 to −900 |
| Memory records | `wsx-core/src/memory` | 3,749 |
| Skills store and routing | `wsx-core/src/skill`, `task/skills.rs` | 1,500+ |
| Plugins and panels | `wsx-core/src/panel.rs` 1,088, `wsx-daemon/src/plugins` 539 | 1,627 |
| Stale worktree handling | `wsx-core/src/stale.rs` | 1,341 |
| Live daemon handoff | `wsx-daemon/src/handoff.rs` 591, `live_handoff.rs` 641, `wsx-terminal/src/handoff.rs` 366 | 1,598 (and 1,668 test lines) |
| Routines | `wsx-core/src/routine` 893, `wsx-daemon/src/routine.rs` 1,225, `ui/routine_editor.rs` 397 | 2,515 |
| Web themes | `wsx-web/src/theme.rs` | 497 |

## Summary

| Rank | Area | Rows | Lines | Of |
|---:|---|---|---:|---|
| 1 | Tests: rule-breaking, copied set-up, tests of removed code | T1 to T4 | up to −5,000 | 51,638 test lines (9.7%) |
| 2 | Dropped or replaced features, older stores | C1 to C7 | −1,321 | product |
| 3 | Duplicates | A1 to A11 | −995 (A12 unread, not sized) | product |
| 4 | Shorter, same behaviour | S1 to S4 | −320 | product |
| 5 | Nothing reaches | B1 to B3 | −27 | product |
| | **Product** | | **about −2,700** | 146,198 (1.8%) |
| | **Tests** | | **up to −5,000** | 51,638 (9.7%) |
| | **Total** | | **about −7,700** | 197,836 (3.9%) |
| | Lines to build, dependencies | P1, P2 | −102,033 registry lines, 30 packages | not wsx's lines |
| | Scripts | B4 | −895 | outside the areas |

Order to cut, largest and safest first:

1. C1 (−736) with its test file (−286, in T3): no behaviour, one gate (the sweep is empty).
2. T2 (−1,600): test helpers only, no product change.
3. T1 (−2,239): after the owner says which screen tests are rewritten at the view state and which go.
4. A1 with C4 and C5 (−350) and S1 (−150): the web server's two largest files.
5. C2, C6, C7 with T3: each after its gate; they are the owner's picks.
6. A2 to A11, S2 to S4, B1 to B3: small, one task per owning module.
7. P1 and P2: no wsx lines, but 102k fewer lines in every clean build.

## How each cut is verified

A cut's task records these before and after, on its own copy:

| Measure | Command | Decides |
|---|---|---|
| Lines | `python3 -B docs/design/loc-cut/lines.py` | the area's product and test numbers fall by the row's estimate (say so when off by more than a third) |
| Copies | `python3 -B docs/design/loc-cut/clones.py` and `--fold` | `extra` falls for a dedupe row; no new pair appears |
| Clean build CPU s | `cargo clean && /usr/bin/time -l cargo build -p wsx -p wsx-daemon --locked` (user + sys) | not higher; lower for P1, P2 |
| Private target size | `python3 docs/design/parallel-copies/private-size.py target` (`private_mb`) | not higher |
| The four checks | `cargo fmt --all --check`, the build, `clippy -D warnings`, `cargo nextest run --workspace --locked` | all pass; a removed test is named in the task's result |

No clean-build number for today's main is in this finding (nothing was built). The nearest measured ones:
a cold check run in a copy costs 569 CPU s and writes 2,348 MB; a one-line change in `crates/wsx-core`
costs 177 CPU s (`docs/design/parallel-copies.md`). The first cut task records the baseline with the commands above.
