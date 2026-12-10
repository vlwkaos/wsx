# Deep audit, 2026-12-10: stale paths and patched code (task 633)

Read-only audit at `3e9371ff`. Most findings are what 7a852f4b (12-08, web scenario and the
journey tests removed) left behind: the callers went, the machinery stayed.

▲ = used until 12-07/08 by those removed callers, so "no use since 10-29" does not hold; no use in
a dated agent transcript after 12-08. Removed as unneeded by the current model (owner 6041).

| # | Finding | Proof it is dead or patched | Step | Lines |
|---|---|---|---|---|
| 1 | Scenario fallback to GitHub CI | `ci-scenario.py` and the `ci.yml` scenario jobs are deleted; nothing reads `WSX_SCENARIO_ON` in 16 projects; last "went to CI" 12-02 | delete; a scenario waits like a check | 170 |
| 2 | PTY budgets for `task`, `web`, `runtime-smoke` rounds | their scripts are deleted; only `boundary` and `memory` are declared | one `CHECK_PTYS` for every lane | 40 |
| 3 | `check-run --part` ▲ | only `web` and `task` had parts; every worker prompt still describes them | delete flag, env, prompt text | 130 |
| 4 | `task slot`, `--alone`, deploy priority ▲ | made for the deploy's smoke test; no script or project config calls it | delete | 270 |
| 5 | `task touched-scenarios` ▲ | only `deploy-web-live.sh` called it (deleted) | delete the command; the host keeps `copy::touched_scenarios` | 90 |
| 6 | `task reap`, `wsxd_client.py` ▲ | the script has no importer; it is `reap`'s only caller | delete both and `stop_naming` | 290 |
| 7 | `FAILED section` parser | only the deleted scripts printed that line | keep the `FAIL`/`error` line rule | 130 |
| 8 | 20 stand-in agent words | no test, script or config sends them | delete from `fake-claude-stream.py` | 170 |
| 9 | Docs and comments naming deleted files | `secrets.md` proof rows cite `test-web-client.py` | delete rows, fix comments | 15 |
| 10 | `AgentSwitch` log event, `asks` alias | no writer, no reader; 0 `task.json` use `asks` | delete | 10 |
| 11 | "Is an agent calling?" asked three ways | one reads an unparsed value as the owner, two as an agent | one function in `task::owner` | 10 |
| 12 | `docs/design/chat-timeline` | #620's unbuilt proposal, replaced by `chat-scenarios` (built) | delete (also 6.8 MB of pictures) | 960 |

Total about 2,300 of 215,719 text lines (`crates` 193,648, `docs` 15,050, `scripts` 7,021; tracked,
no vendor). Build: one commit per row, in this order.

Lead's call, with my pick:

- Rows 3-6 (▲): **remove**. Their only callers are gone.
- Folding the scenarios lane into the check slot (drops load-based widening, about 150 lines):
  **do not**. Only wsx declares scenarios, but a `check-run boundary` would then wait behind a
  full check run of up to 20 minutes.

## Detail

Line numbers are at `3e9371ff`. Every row ends with a `git grep` for its names that finds no
caller, and the four project checks on the final head.

**1. CI fallback.** `crates/wsx-core/src/task/schedule.rs:12-23` (`ON_CI`, `CANNOT_RUN_HERE`,
`CI_ROUND_MS`, `CI_TIMEOUT`, `LOCAL_ROUND_MS`), `Verdict::Ci` and its branch in `decide`,
`typical_ms`; `crates/wsx/src/task/slot.rs:124-130` (`Taken::Ci`);
`crates/wsx/src/task/host.rs:3212-3232` and `3431-3510` (`Place::Ci`, `WSX_SCENARIO_ON`, the
exit-69 rerun); the wording in `status.rs`; `docs/design/scheduler.md`, `docs/tasks.md:368`.
Behavior after: with the disk low a scenario run is refused like a check; exit 69 is an ordinary
failure. One thing to fix on the way: `start_touched_scenarios` marks the commit done before the
run is accepted, so a refused run would be lost; mark it only when a run started. Test: a
scenario with the disk low is refused and starts on the next result.

**2. PTY budgets.** `schedule.rs:35-54` (`TASK_ROUND_PTYS`, `WEB_ROUND_PTYS`, `SMOKE_PTYS`,
`run_ptys`, `scenario_of`), `Want::command` in `slot.rs`. Three same-day patches shaped it
(856f69c4, a935f4e3, ddb573d5). Test: the PTY wait test in `schedule.rs`, with the one budget.

**3. Parts.** `args.rs:183-195`, `host.rs:262-266` (`with_part`) and `3107-3125`,
`claude.rs:435-443` (the worker prompt: failed sections, parts), `CHECKRUN_PART` in the stand-in,
the part test in `crates/wsx/tests/task_check_run.rs:67-135`, `docs/tasks.md:369`. Dated uses of
`--part`: none after 12-08.

**4. `task slot`.** `args.rs` `Slot`, `slot.rs` `run`/`take_alone`/`alone_lock`/`HELD_ENV`,
`schedule.rs` `Priority::Deploy` (added for the deploy gate, a370f169) and `has_room`,
`crates/wsx/tests/task_slot.rs`. Dated uses: last 12-07.

**5. `touched-scenarios`.** `args.rs:209-213`, `cmd/deploy.rs:214-250`, its test in
`task_deploy.rs:552`. No project's deploy command calls it (`git grep` in all 16).

**6. `task reap`.** `args.rs:217`, `task/mod.rs:196`, `wsx-core/src/process.rs` `stop_naming`,
`tests/process_contract.rs:244-326`, `scripts/wsxd_client.py`. `stop_found`, which the host
uses, stays.

**7. Section parser.** `wsx-core/src/task/failure.rs` `section_line` and its two selection passes,
the section tests, `docs/tasks.md:371`. Shared failures of nextest, clippy and the two scenarios
already match by the `FAIL`/`error` line. Test: the remaining `failure.rs` tests.

**8. Stand-in words.** `GLYPHS MSTEER QUOTE ANSWERLOOP ANSWERME ASKROW TABLE LISTTABLE LISTPLAIN
GLOBS TABLE5 DIAGRAM DASH MLIMIT AUTHSLOW MATCHED_RECORDS SUMMED THINK NOTIFY LATE_SIMPLIFY`,
used by the removed `test-task.py` and web client journeys. `scripts/fixtures/list-tables.md`
stays: a markdown test reads it. #630 edits this file too.

**9. Stale citations.** `docs/secrets.md:287-288`, `wsx-web/web/tasks.js:748`
(`scenario-flakes.md`), `scripts/design-lint.js:7` (`test-design-lint.sh`),
`wsx-core/src/model/workspace.rs:349` (`bench-lead.py`).

**10.** `wsx-core/src/task/mod.rs:577` `LogEvent::AgentSwitch` (old log lines are then skipped, as
any unreadable line is) and `mod.rs:131` `alias = "asks"`.

**11.** `task/mod.rs:351` `acting_as_chat`, `cli/secret.rs:260` `for_agent`, `task/broker.rs:180`.
CLI only; `wsx-daemon` and `wsx-core/src/runtime` are #632's and stay untouched.

**12.** Only `chat-scenarios/README.md:4` links it; that link goes with it.

## Looked at, no change

- Task waiting and stop states: rebuilt on 12-09 (#622), one owner (`status.rs`, `needs.rs`).
- Host restart: one path each (`restart_host`, `resume_after_disk`, `resume_after_limit`,
  `check-run.json`).
- Chat page, thread and quote path: #630 replaces it and names its own follow-up (delete
  `chat_migrate` once every folder is rewritten, `docs/design/chat-places.md` on its branch).
- Config keys and record fields: no unread one found. Migrations (`.gtrconfig`, old cache and
  group files, old hook commands, protocol 11 daemons, the `simplify` alias that 4 stored tasks
  still use): kept, released builds and stored files need them.
- Rare but used, so not stale: `chat approve`, `chat main`, `chat goal`, `project release`,
  `project sync`, `task digest` (1 use), `task post` (pizzahouse's `scripts/owner-notify`).
  `hand` and `preview` are the owner's keeps.
- Design capture scripts under `docs/design`, `tui_pty.py`, `web-cdp.mjs`, `eval-desk.py`,
  `replay-landing.py`, `retrospect.py`, `test-release-rerun.sh`: run since 10-29.
- TUI and web screens: they leave no use log, so none can be proven stale.

## How the counts were taken

Bash calls in the agent transcripts (Claude, Pi, Codex) and task logs since 10-29; "dated" counts
only transcript lines with a timestamp. Projects: the 16 that have a task store, `git grep` and
`wsx.config.yml`.
