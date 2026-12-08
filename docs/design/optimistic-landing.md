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
