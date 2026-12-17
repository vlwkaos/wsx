# Check first: a worker's loop, and what it costs

A worker's loop after an edit is the language's cheap check and the tests of the parts it touched; the host runs the full build and all the checks once, after its result (docs/tasks.md "Profiles"). This measures what each costs in one task copy of wsx.

## Measured

One copy (`wsx-t713`, its own `target/`), the tasks' settings. Per cell `measure.py` runs the command once on the unedited tree, adds one line to one function, runs it again (the row), and reverts the edit. Raw rows: `check-first/results.jsonl`.

- **core**: a function of `wsx-core` (`task/profile.rs`); **wsx**: a function of `crates/wsx` (`task/claude.rs`).
- CPU is user plus system seconds of every process the command ran. Written is the blocks of the files under `target/` written during the run. Wall times are not compared: other tasks' builds ran meanwhile.
- `scoped` and `full` stop at building the tests (`--no-run`): running them costs the same either way, and a test that needs a PTY or a socket does not run in a command sandbox. `full` is today's `cargo build -p wsx -p wsx-daemon` and `cargo nextest run --workspace --locked`; clippy is not in it.

| Command | Setting | Edit | CPU s | Written MB | CPU vs `full` |
|---|---|---|---|---|---|
| `quick` (`cargo check --workspace --all-targets --locked`) | `CARGO_INCREMENTAL=0` (`tasks.env` today) | core | 28.4 | 23 | 21% |
| | | wsx | 5.8 | 0 | 22% |
| | `CARGO_INCREMENTAL=1` | core | 12.2 | 573 | **9.0%** |
| | | wsx | 1.6 | 106 | **6.2%** |
| `scoped` (`cargo nextest run --locked -p <crate>`) | `CARGO_INCREMENTAL=0` | core (`-p wsx-core`) | 54.8 | 618 | 41% |
| | | wsx (`-p wsx`) | 25.1 | 371 | 97% |
| `full` | `CARGO_INCREMENTAL=0` | core | 134.9 | 1,622 | 100% |
| | | wsx | 25.8 | 371 | 100% |

The copy's `target/` by `private-size.py` (not `du`): 815 MB after the first `quick` rows, 1,927 MB after `full`, 3,062 MB once `quick` ran incremental (the incremental folders of the check profile).

## What it decides

- **`quick` is kept, incremental.** The gate was under 10% of `full`. With the tasks' `CARGO_INCREMENTAL=0` it costs 21–22%: it recompiles every dependent crate from scratch each time. Incremental passes in both edits (9.0% and 6.2%). The profile's `quick` carries `CARGO_INCREMENTAL=1` itself, so the copy's other builds (`scoped`, the host's checks) keep `tasks.env`'s 0, and the profile's `env` stays empty: no change to the debug level or to the settings of the builds that make the copy's size (docs/tasks.md "Build output"). The price is disk, about 1.1 GB more in a copy that runs `quick` (3,062 against 1,927 MB), which `tasks.reclaimBelowGb` and `dropIdleHours` take back with the build folder.
- **`scoped` saves where the edit is deep.** An edit in `wsx-core` builds `wsx-core`'s tests, not the 84 test units of the workspace: 41% of the CPU and 38% of the bytes of `full`. An edit in `crates/wsx` rebuilds the same crate in both, so it saves nothing (97%): its own tests are most of the build.
- **`scoped` does not test a part's dependents.** `-p wsx-core` skips the tests of `wsx`; the host's checks after the result are what run them.
- **Of today's 252 failed Rust check commands in 30 days, 12 were compile or lint errors.** `quick` catches those in seconds; the rest were tests, which still need a real build, only of what the edit touched.

## Rerun

In a task copy, with 20 GB free (it stops under that):

```bash
python3 -B docs/design/check-first/measure.py   # all cells; --only, --edit, --setting narrow it
```

It edits one function and reverts it with `git checkout`, so run it on a committed tree. It appends to `.work/check-first/results.jsonl`.

## What workers ran

`loop.py` reads, without writing, every task's `log.jsonl` (the host's `check_run` and `checks` events: `ms`, `queued_ms`) and the worker's Claude transcript (its Bash commands), per task. A command is one count, the first of: `cargo check` (quick), `wsx task scoped`, a `--workspace` nextest or test run, any nextest or test run (`nextest` includes the workspace ones: `wsx task scoped`'s own line, `cargo nextest run -p <crate>`, counts here), `cargo build`, `wsx task check-run`. `runs` is the host's `check_run` events, which include the scenario runs it starts itself. `run s` and `wait s` sum the `ms` and `queued_ms` of those events; `final s` is the checks after the result. A `ci:` result of the end-to-end scenarios that were removed is left out. The cut is the landing of #713, 2026-12-17 12:25:55; the rows before it are the wsx project's tasks that have a transcript.

```bash
python3 -I docs/design/check-first/loop.py [--cut UNIX_MS] [--project NAME]
```

| tasks | quick | scoped | nextest | nextest_ws | build | check_run | runs | run s | wait s | final s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wsx before (224) | 0.9 | 0.0 | 12.1 | 1.7 | 7.9 | 9.6 | 6.6 | 3048 | 5472 | 570 |
| after (2) | 8.0 | 1.5 | 12.0 | 1.0 | 0.0 | 2.0 | 5.0 | 554 | 0 | 191 |

| task | quick | scoped | nextest | nextest_ws | build | check_run | runs | run s | wait s | final s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| wsx#716 | 10 | 1 | 18 | 2 | 0 | 2 | 8 | 877 | 0 | 381 |
| wsx#717 | 6 | 2 | 6 | 0 | 0 | 2 | 2 | 231 | 0 | 0 |

Read it as a direction, not a result: two tasks started after #713 landed (#714 and #715 started before it; #717 is this one, counted while it ran), and every task in the store is a Claude one, so Pi is not measured. The loop is used: quick checks went from under one per task to 6–10, `cargo build` by hand from 7.9 to 0, the check-slot wait from 5,472 s to 0 (the end-to-end scenarios are gone too, so that part is not the loop's alone). `nextest` did not fall: it is the scoped line itself, `cargo nextest run -p <crate>`, which the start block tells workers to run, and a filter of their own (`--test <file>`) is narrower than that.

## Why workers ran full check-runs

Read in #716's log (`check_run` events at 83803, 83879, 84062, 84106, 84464, 84516 s of its day) against its steps:

1. **The check-run was offered with no limit** (`claude.rs`, the text after "After your result wsx runs all of the project's checks once"): "`wsx task check-run 2 3` runs checks or scenarios ... before that", and the owner's review step asks for "all checks once with `wsx task check-run`". A bare run before the last step is a full rerun on a commit the next step changes. It is now refused before the last step (`Host::check_run`, `steps_remain`), with the cheap path in the answer; a named check or scenario still runs, because a test that needs a PTY can only run on the host. In the last step the run stays: its results are the ones the result's checks reuse, so it is not a second run.
2. **The host started the touched scenarios after every step's result** (`run_touched_scenarios`): #716 has five `check_run` events of one build (the `boundary` scenario, 30–50 s each), one per step's commit. It now starts them after the last step's result only.
3. **`scoped` is package-wide by design**, one `-p <crate>` run of the whole crate's tests. That is what `nextest` counts, and it is the cheap path the check-first numbers above measured; a narrower run (`--test <file>`, a name filter) is the worker's own choice and stays.

Both fixes are the host's, so every project and both adapters get them (the instructions are one text for `claude` and `pi`).
