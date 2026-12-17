# The machine's scheduler

One owner decides when a heavy run starts on this Mac: `wsx_core::task::schedule` (plain rules over plain
facts) and `crates/wsx/src/task/slot.rs` (the `flock` files and tickets that hold the runs). Heavy runs are: a
task's checks (lane `checks`, one at a time), a scenario round (lane `scenarios`, several at once) and a worker's
turn (lane `turns`, as many as the Mac has room for). Every run is on this Mac: with its disk low a run is refused.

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
  G --> R[result]
```

## Turns

A worker turn is admitted on what the Mac does now, not on a lagging average. The 1-minute load average needed a
60 s hold after every start to show its effect, and the hold made N waiting turns start one per minute whatever the
load (115 "waits on load" events in the chat log, 107 of them that spacing alone; a waiter also looked only every 30 s).

```mermaid
flowchart TD
  T[turn wants to start] --> Q{first in the turn queue?}
  Q -->|no| W[Wait: N tasks go first]
  Q -->|yes| M[read procs: cores in use now, cores of each running turn]
  M --> S{waited tasks.turns.waitSeconds?}
  S -->|yes| G[Go: hold a turn slot until the turn ends]
  S -->|no| R{in use + owed by turns started under watchSeconds + cost under headroom x cores, and RAM?}
  R -->|yes| G
  R -->|no| L[Wait: the Mac's cores are busy, with the groups that use them]
  W --> Q
  L --> M
```

- Cores in use: `procs::usage` (libproc CPU time of two samples), at most `pollSeconds` old. Where the system gives no
  table, the 1-minute load average stands in. Processes this user cannot read count for nothing, so the headroom
  keeps a margin.
- A turn holds one slot of `tasks/turn-slot/` for its life (as many files as `max`); the slot file's label is the
  `procs` group name (`<project> t<id>`) and its mtime the start. A turn started less than `watchSeconds` ago still
  owes `max(0, cost - its cores now)`, so the next turn counts it until its real CPU is seen; turns that fit start
  together, with no hold between starts.
- Cost: the cores one turn adds. One number in `tasks/turn-slot/cost`, moved at each admission toward the mean cores
  of the turns past `watchSeconds` (average over the last `costTurns`); `costCores` while the file is missing.
- A waiter looks every `pollSeconds` on its own clock; only the head of the queue reads the Mac. The turn at the head
  starts within about `pollSeconds` of the Mac having room, and the k-th behind it after about k x `pollSeconds`
  (each one must become the head first).
- Starvation: the turn at the head that waited `waitSeconds` starts anyway (never past `max`).
- The status says which: no note beyond the queue reads "Waiting for its turn to start" (`kind` `queue`), a note about
  the Mac "Waiting for room on the Mac" (`kind` `load`); the note says what is short (cores busy, with the `procs::blame` groups; free memory; the most turns at once). One owner of the
  words, `status::queue_words`.
- Settings, `tasks.turns` of the owner config only, because the queue is the whole Mac's: every ticket opens the same
  `max` slot files and applies the same limits. A project's own `tasks.turns` is refused like `tasks.boundary`
  (defaults in `TurnGate`): `headroom` 0.8 (share of cores),
  `costCores` 1.0, `costTurns` 8, `ramMb` 1024, `watchSeconds` 30, `waitSeconds` 900, `pollSeconds` 2, `max` 16.
- The checks and scenarios lanes keep their own rule below: their runs last minutes, so the load average fits.

States of a waiting run: the checks after a result show `queued for the check slot` (record `waiting.on =
check_slot`) until they take the slot, then `checking`. A worker's `check-run` never holds the task: its
`check_queued` log entry says where it waits.

## Rules

| Rule | Where |
|---|---|
| Sample: 1-minute load per core (`getloadavg`), free RAM (macOS `host_statistics64`, Linux `/proc/meminfo`), free disk of the working copy's volume | `schedule::sample` (`load_average` reads the load for it and for the `this-mac` panel) |
| Cause: when a load wait shows the load, its reason names the 3 groups that use the most CPU, `outside` included: `load 150 on 10 cores (wsx t551 6.1 cores (nextest 5.0, rustc 0.9), outside 2.3 cores (Chrome 1.4)), it starts under 25`. Read with libproc (CPU time of two samples, cwd, executable; the agents' boundary refuses `ps`), at most once per 10 s; the first read takes two samples 250 ms apart. A process counts for the task whose working copy is its cwd, else for its nearest ancestor that does; then `wsxd`, `web live` (an executable below `.work/web-live`), `manager <project>` (cwd in the task store), else `outside`. Processes this user cannot read (root and system, about 10 % of the table) count for no group. A wait says its reason again only when the text outside that list changes (`schedule::wait_key`) | `task::procs` |
| Width: at most `MAX_SCENARIO_RUNS` (3); `WSX_SCENARIO_SLOTS` lowers it. A first run needs load under `START_LOAD` 2.5/core, or has waited `LOAD_WAIT` 15 min with the lane free for it (`schedule::load_waited`: time queued behind another run does not count). Each extra run needs load under `WIDEN_LOAD` 1.5/core, `RUN_RAM_MB` and `RUN_DISK_MB` (3 GiB each) free, and the newest run older than `SETTLE` 90 s (the load average lags) | `schedule::decide` |
| PTYs: free = `kern.tty.ptmx_max` (macOS) or `/proc/sys/kernel/pty/max` minus the slave devices that exist (`/dev/ttysNNN`, `/dev/pts/N`). A run starts only with `CHECK_PTYS` 60 free, plus 60 for each holder that took its slot under `SETTLE` ago; an older holder's PTYs are open already and missing from free. Else `waiting for PTYs: <free> free, a run needs ~<n>`; no wait time lifts it, because a run that starts without a PTY fails with `failed to openpty`. Off with `WSX_SCENARIO_SLOTS` (fixtures) | `schedule::pty_wait` |
| Order: `Land` (a land's checks), `Urgent` (another open task waits for this one through `after`), `Asked` (the owner made the task), `Normal`; then arrival. A ticket's priority is fixed when it joins | `schedule::urgency`, `slot::ticket_name` |
| Turns: see "Turns" above. A turn waits as `waiting.on: load`, resumes by itself, its text rides `disk_wait` as a turn held for disk does | `schedule::decide_turn`, `host.rs` `wait_for_load`, `slot::admit_turn` |

The status and the log say why: `queued for the scenario slot behind <holder>; <note>` while it waits.

## Not done

- A turn that runs cannot be throttled: the gate holds only the start of a turn. The learned cost is the mean of
  running turns, so a burst (a `cargo check`) can still pass the gate; the headroom share is the margin.
- `disk_settle` (60 s) still spaces the disk queue's resumes; `START_LOAD`, `WIDEN_LOAD` and `SETTLE` stay constants
  of the scenarios lane. Fixtures set `WSX_SCENARIO_SLOTS`,
  which turns the machine rules off, so their turns start first come, first served.
- The load limits are first guesses: on a busy 10-core Mac the scenarios lane stays at width 1. Whether a wider lane
  fails more often is not measured.

## Measured

The basis of the constants in `schedule.rs`, on a 10-core, 24 GiB Mac with `kern.tty.ptmx_max` 511:

- PTYs a run adds at its peak: `cargo nextest run --workspace` about 53 (`CHECK_PTYS` 60). A run that finds none
  fails with `failed to openpty`; it waits with `waiting for PTYs` instead.
- A scenario round is about 11 min at width 1 (load 35 to 60 during it).
