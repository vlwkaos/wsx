# Optimistic landing: tasks never wait on another task's files

Owner wsx 7123 ("share one base, always the newest code, no git chores; history grouped by related work; finer async work without conflicts"), planned with `/develop` on 7126.

## Requirement

Every task starts at once and works on the newest main. Nobody (owner, lead, worker) runs git to keep up. A real conflict costs one worker turn, at land, and nothing else. History reads one change per task.

## Measured today (task logs, ~10 days, 47 tasks)

| | |
|---|---|
| Tasks parked behind another task for shared files | 22 (47%), median 3.0 h, max 36 h |
| "main moved, rebase at your next step boundary" notices to workers | 56, in 20 tasks |
| First ready → landed | median 0.64 h, p75 4.2 h |

## Cause (owners in the code)

wsx locks files before any line is written, and hands keeping up to the worker:

1. `refuse_meetings` (crates/wsx/src/task/cmd/new.rs:455) refuses a task whose `--files` meet an open task's: the lead must `add` or park it `--after <n> --because files`.
2. `AfterKind::Files` and `build_step`/`build_parked` (crates/wsx/src/task/host.rs ~870) hold the build until the other task lands.
3. The land notice (host.rs ~4467) tells every overlapping running worker to `git rebase` at its next step: a worker turn spent on git.

Landing itself already does the right thing: `land_on_tip` (host.rs ~4227) rebases onto main, lands at once when the tree is unchanged, re-runs the checks when it changed, and gives the worker one turn only on a real conflict (`resolve_conflict`). The lock in front of it is what costs the hours, and it exists for a conflict rate nobody measured.

## Design: check at land, never lock up front (optimistic concurrency)

```mermaid
flowchart TD
  N[task new: starts at once, --files is its scope, not a lock] --> S[step starts]
  S --> R{main moved since this copy's base?}
  R -- no --> W[worker turn]
  R -- yes --> Q[host rebases the clean copy itself]
  Q -- clean --> W
  Q -- conflict --> A[host aborts the rebase, copy stays as it was] --> W
  W --> NEXT{more steps?}
  NEXT -- yes --> S
  NEXT -- no --> READY[ready, review] --> L[land_on_tip: rebase onto main]
  L -- same tree --> LAND[land]
  L -- changed tree --> C[checks] --> LAND
  L -- conflict --> T[one worker turn resolves it] --> C
```

- Kept: `--files` (scope for rules, review and the uncommitted-main-checkout check), `--after <n> --because needs` (a real dependency), the whole land path.
- Deleted: the open-task branch of `refuse_meetings`, `AfterKind::Files` with `build_step`/`build_parked` and their docs, the land notice to overlapping workers, and the lead-instruction text that tells a chat to add or park on overlap.
- New: one quiet rebase by the host at a step start (`copy::rebase`, abort on conflict), so a worker's next step sees the newest main without a turn.
- History: a task lands as one commit (its title and its `changed` lines); its commits stay at `refs/wsx/task/<n>/r<k>`. This is the owner's choice (step 3).

## Steps and how each is judged

| Step | What | Judge (decides before the next step) |
|---|---|---|
| 0 Replay | `scripts/replay-landing.py`: the last 2 weeks' landed tasks, each as its ready revision on its base, landed in their real order with `git merge-tree --write-tree` on a throwaway clone, as if none had waited. `cargo build` on the trees where two overlapping tasks merged clean. | Share of the 22 parked tasks that replay with no conflict and a passing build. Go to step 1 at 80% or more; under that, try Jujutsu (`jj`, moves changes onto a new base and records conflicts) as the engine in the same replay first. |
| 1 Unlock | The design above. | Integration test (crates/wsx/tests/task_workflow.rs): two tasks with the same `--files` both start; A lands; B's next step starts on A's commit with no notice and no worker turn; B lands with no git turn; a real conflict costs exactly one resolve turn. A week later, the same log count: parked hours near 0, rebase notices 0. |
| 2 One commit per task | Squash at land. | Test: a task with 3 commits lands as 1 commit with its title; `refs/wsx/task/<n>/r<k>` still holds the 3. |
| 3 Only if step 0 says so | `jj` as the engine under the same land path. | The step 0 replay with `jj`, against step 1's numbers. |

## Owner decisions this needs

- Step 1 replaces the 2026-12-01 rule "a task's --files meet no open task's (else add to it or --after it)". The 2026-11-22 rule already says a small overlap is no reason to park.
- Step 2: one commit per task on main (the worker's own commits kept under refs only).

## Step 0 result

**No go for step 1: under the 80% gate.** Window: 14 days to 2026-12-08 21:00 +09:00, 43 landed tasks, 17 of them parked for files (108 parked hours, median 2.3, max 36; 61 rebase notices in 25 tasks).

| Under the replay | As written | Started at once |
|---|---|---|
| Tasks that conflict (one worker turn each) | 9 of 43 | 12 of 43 |
| Parked tasks that merge clean | 12 of 17 (71%) | 8 of 17 (47%) |
| Overlapping pairs that conflict, of 93 | 37 | 55 |
| Build breaks | not built | 0 of 15 built (all 8 clean parked tasks among them) |
| Parked tasks clean and building | at most 12 (71%) | 8 of 17 (47%) |
| Parked hours not waited | - | 25 of 108 |

- **As written** is the table's step 0: each first ready revision merged on its own base, in land order. It cannot judge a task that waited: 12 of the 17 have a first revision built on a base that already holds work of the task they waited for.
- **Started at once** first moves that change back to the commit the task was created on, then merges it onto main just before the task really landed. The gate is judged on it; both columns are under the gate.

### What conflicted (parked tasks, started at once)

| Task | Waited on | Hours | Conflicts in |
|---|---|---|---|
| #575 | #574 | 0.9 | `wsx-core/src/task/mod.rs` |
| #587 | #585 | 1.7 | `wsx-core` `config/project.rs`, `model/workspace.rs`, `stale.rs` and 3 more |
| #593 | #588 | 36.0 | `wsx-web` `src/tasks.rs`, `web/app.css`, `web/tasks.js` and 3 more |
| #597 | #593 | 0.9 | `wsx-core/src/task/chats.rs`, `wsx-web` `src/tasks.rs`, `web/home.js` and 3 more |
| #598 | #593 | 0.6 | `wsx` `task_chat.rs`, `ui/task_chat.rs`, `scripts/test-task.py` |
| #599 | #597 | 14.4 | `wsx-core/src/task/chats.rs`, `wsx-web/web/home.js`, `wsx/src/app/tests.rs` and 3 more |
| #601 | #597 | 11.4 | `wsx-core/src/task/chat.rs`, `wsx-web` `src/http.rs`, `src/tasks.rs` and 4 more |
| #610 | #599 | 11.7 | `wsx` `mentions.rs`, `ui/home.rs`, `ui/task_chat.rs` and 4 more |
| #618 | #610 | 4.5 | `AGENTS.md` |

Not parked, also conflicting: #606 (`tests/common/mod.rs`), #607 (`task/args.rs`), #608 (`task/instructions.rs`). #606 and #610 are the paths wsx itself recorded when they landed.

### Limits

- A worker running beside the other task might have written other code: this says only whether the code that was written touches the same lines.
- The other 5 parked tasks (#578, #576, #589, #600, #610) did write their first revision beside the task they waited for: 4 merge clean, #610 conflicts.
- The builds compile `wsx` and `wsx-daemon`; no test runs, so a break that compiles is not seen.
- A pair counts as conflicting when the later task's replay conflicts in a file the two share.
- Parked tasks ran their plan step during the wait, so not every parked hour was idle.
- #611, #617, #619 and #620 were still open and are not replayed.

### Next: the `jj` replay

The same script and window, with `jj rebase` moving each change instead of `git merge-tree`, and the same gate. Assuming: `jj` merges lines as git does and differs in recording a conflict rather than stopping, so it may clear few of the nine; not measured, `jj` is not installed here. If it stays under the gate, what is left to weigh is the owner's: 12 worker turns on conflicts against 108 parked hours.

### Rerun

```bash
python3 -I scripts/replay-landing.py --until 2026-12-08T21:00:00+09:00   # this window
python3 -I scripts/replay-landing.py                                     # the last 14 days
python3 -I scripts/replay-landing.py --builds 0                          # merges only, seconds
```

It reads the task logs and the repository, needs `cargo` and `zig`, and writes `.work/replay/result.md` with every parked task and pair. A full run with 15 builds took 8 minutes here, and removes its clone and build output when it ends.
