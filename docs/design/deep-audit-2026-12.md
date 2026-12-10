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
| 13 | Two folds say which messages a turn still takes | `chat_runner::restore` (patched 5fbd4e1a, d8086396, 7c4d5f9b, e51e9d0b) and `thread::message_states` (3321a3a1), whose doc says it mirrors `restore` | one fold in `thread.rs`; `restore` queues what it names | 25 |
| 14 | "Stopped by request" is a host flag beside the record | `stopped: bool` is restored only with a check-run out (b328c9d3), so another restarted host lost the stop; `status.rs` reads the record inline | `TaskRecord::stopped_by_request`; the host restores from it at every start | 5 |
| 15 | wsx's item id written into the owner's words | `checks.rs` stored `To check c4 replied: …` beside the entry's `check` | store the words; the turn heading says it; the rewrite strips old lines | -20 |

Total about 2,300 of 215,719 text lines (`crates` 193,648, `docs` 15,050, `scripts` 7,021; tracked,
no vendor). Build: one commit per row.

Decided at review: rows 1-12 as picked, rows 3-6 are removed, and the scenarios lane stays apart
from the check slot. Rows 13-15 were added after it, for the chat read state, the task stop states
and host restart; row 15 is the owner's (wsx 7354).

## Built

One commit per row, then the review's fixes. Over tracked text lines of `crates/`, `docs/` and
`scripts/` (vendor, binaries and this page excluded), against main at `bbfda38a`: 218,041 to 216,007,
2,034 fewer (`crates` -845, `docs` -966, `scripts` -223). Three corrections to the table:

- Row 6: `docs/design/tui-refresh/measure.py` imported `wsxd_client.py`; the three calls it used are
  in it now.
- Row 10: the `asks` alias stays. The released 0.43.0 stores it in `task.json`; "0 use it" had
  counted this machine only.
- Row 8: 17 words went. `QUOTE` stays (`web_chat_scope` sends it since #630); `GLYPHS` and
  `MATCHED_RECORDS` are not words the stand-in reads.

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

Rows 13-15 are cited at `2ae68b71` (#630 landed).

**13. Which messages wait.** `wsx/src/task/chat_runner.rs:631-731` builds its own `delivered`,
`answered`, held and stop-cut sets; `wsx-core/src/task/thread.rs:52-114` walks the same entries
for the screens' state. One fold keeps both: `restore` queues what it calls waiting or read, less
the held ids and what a stand-in answered. Test: the fold over a log with an owner stop, a
stand-in's answer and a held turn.

**14. The stop.** `wsx/src/task/host.rs:287` `stopped`, set from the record only inside
`resume_check_run` (`:1090-1094`). A restarted host of a stopped task with no run out then starts
turns that a stop forbids, for example the checks of a child that lands. History of the rule:
d8086396, 80ac6953, 65d1e193, b328c9d3, db5703b3. Test: a stopped task's host is killed and
restarted; a second stop answers "already stopped".

**15. The item id in words.** `wsx-core/src/task/checks.rs:375,389` writes the prefix;
`compose.rs:49-56` already draws the quote from `check`. The heading now says `To check c4
replied` or `failed` from the item's state. `chat_migrate` strips the prefix that names the
entry's own `check` (35 stored lines). The `> In #617's thread…` line the owner also saw is gone
since #630: its rewrite took the quote line out, and the screens send `quote` as a field.

## Looked at, no change

- Task status words: one owner (`status.rs`, `needs.rs`), rebuilt on 12-09 (d956aa79, 28cf2181,
  1c7e3961). The reason shown for a stop is read from the log, the stop itself from the record
  (row 14).
- Host restart, the rest: one path each. A turn in flight: the task host logs it stopped and waits
  on the owner (`resume_state`), a hung one hands it over (`replace.rs` `restart_host`). Checks and
  a check-run: `start_checks`, `check-run.json`. The check slot is an `flock` the kernel drops with
  the process (`slot.rs:9-10`). Disk and limit waits are rebuilt from the record.
- Chat page, thread and quote path after #630: no name its "Deleted" table lists is left
  (`git grep` for `split_reply`, `quoted_task`, `thread_answers`, `threadReply`, `QuietReply`,
  `quote_of`, `quiet_reply`; `written_in` that remains is the TUI composer's own). Its follow-up,
  deleting `chat_migrate`, waits until no log holds an old line.
- Which questions are open (`chat.rs` `walk_asks`): it rebuilds each reply's turn from the
  `delivered` times, patched twice (a4614e45, bbf73eaf). Deciding `asks` when the reply is written
  would need the turn's start kept across a restart and one more log rewrite; not smaller.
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
