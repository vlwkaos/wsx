# The machine's scheduler

One owner decides when a heavy run starts on this Mac: `wsx_core::task::schedule` (plain rules over plain
facts) and `crates/wsx/src/task/slot.rs` (the `flock` files and tickets that hold the runs). Heavy runs are: a
task's checks (lane `checks`, one at a time), a scenario round (`task`, `web`; lane `scenarios`, several at once),
and the deploy's smoke test and the release handoff (`wsx task slot <cmd>`). The scheduler watches the disk and
goes to the slow external CI only when there is nothing else.

## Flow

```mermaid
flowchart TD
  A[run wants the scenarios lane] --> S[sample: load per core, free RAM, free disk]
  S --> P{free PTYs under this run's need?}
  P -->|yes| W
  P -->|no| D{decide}
  D -->|first run: load under 2.5/core, or waited 15 min| G[Go: take the slot, run here]
  D -->|beside others: load under 1.5/core, RAM and disk for one more, newest run 90 s old| G
  D -->|none of these| W[Wait: ticket in the queue, reason says why]
  W --> D
  D -->|urgent run, local wait longer than a CI round| C[Ci: reason in status]
  G --> X{scenario.py}
  X -->|tool missing: exit 69| C
  X -->|ran| R[result]
  C --> R
```

States of a waiting run: the checks after a result show `queued for the check slot` (record `waiting.on =
check_slot`) until they take the slot, then `checking`. A worker's `check-run` (a scenario, here or on CI)
never holds the task: its `check_queued` log entry says where it waits or why it went to CI.

## Rules

| Rule | Where |
|---|---|
| Sample: 1-minute load per core (`getloadavg`), free RAM (macOS `host_statistics64`, Linux `/proc/meminfo`), free disk of the working copy's volume | `schedule::sample` (`load_average` reads the load for it and for the `this-mac` panel) |
| Cause: when a load wait shows the load, its reason names the 3 groups that use the most CPU, `outside` included: `load 150 on 10 cores (wsx t551 6.1 cores (nextest 5.0, rustc 0.9), outside 2.3 cores (Chrome 1.4)), it starts under 25`. Read with libproc (CPU time of two samples, cwd, executable; the agents' boundary refuses `ps`), at most once per 10 s; the first read takes two samples 250 ms apart. A process counts for the task whose working copy is its cwd, else for its nearest ancestor that does; then `wsxd`, `web live` (an executable below `.work/web-live`), `manager <project>` (cwd in the task store), else `outside`. Processes this user cannot read (root and system, about 10 % of the table) count for no group. A wait says its reason again only when the text outside that list changes (`schedule::wait_key`) | `task::procs` |
| Width: at most `MAX_SCENARIO_RUNS` (3); `WSX_SCENARIO_SLOTS` lowers it. A first run needs load under `START_LOAD` 2.5/core, or has waited `LOAD_WAIT` 15 min with the lane free for it (`schedule::load_waited`: time queued behind another run does not count; the deploy's smoke test, `wsx task slot`, waits like a task round and says `load N on C cores` in deploy.log). Each extra run needs load under `WIDEN_LOAD` 1.5/core, `RUN_RAM_MB` and `RUN_DISK_MB` (3 GiB each) free, and the newest run older than `SETTLE` 90 s (the load average lags) | `schedule::decide` |
| PTYs: free = `kern.tty.ptmx_max` (macOS) or `/proc/sys/kernel/pty/max` minus the slave devices that exist (`/dev/ttysNNN`, `/dev/pts/N`). A run starts only with its own peak free (`schedule::run_ptys`: 222 `scenario.py task`, 274 `web`, 71 `runtime-smoke.py`, else `CHECK_PTYS` 60) plus 274 for each holder that took its slot under `SETTLE` ago; an older holder's PTYs are open already and missing from free. A need above the pool never comes free: the run waits for the lane (`waiting for the lane: ...`), or starts when the lane is empty. Else `waiting for PTYs: <free> free, a round needs ~<n>`; no wait time lifts it, because a run that starts without a PTY fails with `failed to openpty`. Off with `WSX_SCENARIO_SLOTS` (fixtures) | `schedule::pty_wait`, `Lane::ptys` |
| Alone: a timing measurement (`wsx task slot --alone`, the smoke test's latency gate) holds `tasks/alone.lock`: no lane admits a run while it is held, and it measures once load is under `WIDEN_LOAD` 1.5/core, or after `LOAD_WAIT`. It takes no slot, so a run that holds one may ask. Runs already going and agents' own commands are not stopped | `slot::take_alone`, `schedule::has_room` |
| Order: `Deploy` (`wsx task slot`: the deploy gate, which runs the smoke test and the handoff in one slot, and the release handoff; a nested `wsx task slot` runs at once, `WSX_SLOT_HELD`), `Land` (a land's checks), `Urgent` (another open task waits for this one through `after`), `Asked` (the owner made the task), `Normal`; then arrival. A ticket's priority is fixed when it joins | `schedule::urgency`, `slot::ticket_name` |
| Turns: a worker turn takes a place in the `turn-slot` queue (one slot) before it starts. It starts under `START_LOAD` per core, or after `LOAD_WAIT`; the slot stays held 60 s (`disk_settle`) so the next turn sees the load this one adds. It waits as `waiting.on: load` and resumes by itself; its text rides `disk_wait`, as a turn held for disk does | `host.rs` `wait_for_load`, `slot::admit` |
| CI: only an urgent run, and only when its estimated local wait (rounds ahead times the median recorded `ms` of that command, else 15 min) is longer than a CI round (25 min, p50 of 40 runs) | `schedule::decide` |
| CI: any scenario-only run when free disk is under `tasks.minFreeGb` after the cleanup (`build::reclaim`); a run with plain checks is refused as before | `host.rs` `start_check_run` |
| CI: the scenario exits 69 (`cannot run here: ...`: cargo, git, node or Chrome missing) | `scripts/scenario.py`, `host.rs` `spawn_checks` |
| CI run: `WSX_SCENARIO_ON=ci` makes `scenario.py` run `scripts/ci-scenario.py`: push HEAD with main's workflows to `wsx-scenario/<name>/<time>-<commit>[--<part>]`, `ci.yml` runs the parts (`scenario.py --matrix` lists them), wait up to 70 min, print the failed section lines, fetch the captures, delete the branch | `scripts/ci-scenario.py`, `.github/workflows/ci.yml` |

The status and the log say why: `queued for the scenario slot behind <holder>; <note>` while it waits, and
`went to CI: <reason>` for a CI run (`task::status::slot`).

## Not done

- A turn that runs cannot be throttled: the gate holds only the start of a turn. Fixtures set `WSX_SCENARIO_SLOTS`,
  which turns the machine rules off, so their turns start first come, first served.
- The load limits are first guesses: on a busy 10-core Mac the scenarios lane stays at width 1. Whether a wider lane
  fails more often is not measured.

## Measured

The basis of the constants in `schedule.rs`, on a 10-core, 24 GiB Mac with `kern.tty.ptmx_max` 511:

- PTYs a run adds at its peak (the `PTYS in use` line of `scripts/scenario.py`): `task` 222 and `web` 274 (which is
  which is inferred from the order of the runs), `runtime-smoke.py` 71, `cargo nextest run --workspace` about 53
  (`CHECK_PTYS` 60). A run that finds none fails with `failed to openpty`; it waits with `waiting for PTYs` instead.
- A local scenario round is about 11 min at width 1 (load 35 to 60 during it); a CI round 25 min (p50 of 40 runs).
