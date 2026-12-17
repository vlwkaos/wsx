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
