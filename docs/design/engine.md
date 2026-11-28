# Orchestration engine: one typed state machine, measured by a suite

Status: owner decisions 1 and 2 taken 2026-11-27 (section 7); step 1 partly built, step 2 started. It builds
[orchestration.md](orchestration.md) step 3 and changes the contract in [tasks.md](../tasks.md) only where section 3
says so.

## 1. Why

Failed desk runs were mostly not code quality: a unit of work stopped in a state that named no one who would move it
on, and each patch taught one more reader of that state to guess.

## 2. Goal and decision rule

- Goal: the desk passes the suite at least as often as solo, for no more cost per success, and leaves no orphan.
- Orphan: an open unit with no running turn, no running or queued job, no timed limit and no open owner item.
- Adopt a change when, on the same suite, the paired pass difference against the last accepted engine is 0 or more,
  cost per success is not worse, and the orphan count is 0. An arm that stops early is a failure.

## 3. The engine

```
event ──> next(phase, wait, event) ──> (phase, wait, effects)      pure, wsx_core::task::phase
                                            │
host executes effects: StartTurn{trigger, text}  RunJob{lane}  PostItem{inbox}  Land  Notify
```

**Turn end is typed.** A worker's result is one of:

| Turn end | Then |
|---|---|
| `done{evidence}` | the host's checks decide ready |
| `needs_owner{question, basis, options}` (stored as `blocked`) | one inbox item; the owning chat may answer first |
| `waits_on` (the host names the job: its one check-run out) | the job's answer is the next turn (a pass with `done` is evidence) |
| `failed{reason}` | terminal |

The schema refuses a pause with no question and no job. The worker never waits on a long job in its turn: a
`check-run` longer than the agent's command limit returns `waits_on{job}` at once.

**Wait is data.** `wait = {on: owner(item) | job(id) | slot(lane) | limit(account, until) | peer(task) | disk, since}`.
Every screen, the lead and the eval read this field. No reader infers a wait from prose or files.

**One invariant, checked by code each tick: no orphan.** An orphan gets one wake of the chat that owns it (bounded
by `status::CHAT_ANSWERS`: 2 stops per task, blocked and orphan together), then an owner item.

**Model calls.** Lead: route only (rules, then a small model). Goal chat: plan, write a worker's brief, read proof,
answer `needs_owner` when it can. Worker: build. No turn starts for an event except the orphan wake. Each unit has a
turn bound; a bound reached is `needs_owner`.

## 4. Who judges what

| Judge | Facts |
|---|---|
| Code | hidden tests pass; landed diff; orphan count; phase times; queue time; turn triggers; cost per call; owner items |
| Model grader (validated on 20 hand labels, kappa 0.7 or more) | failure mode of a failed trial (MAST modes plus harness); was an owner question needed; is a brief enough |
| Owner | the inbox and chat screens |

New log entries, so code can judge: `phase{from, to, event}`, `wait{set, cleared}`, `orphan{unit, since, event}`,
and the turn end with its type. The eval reads these, not `task show` text.

## 5. Evaluation plan

1. **Zero-cost gates first.** The fake-agent scenarios, plus one `test-task.py` section that drives the real host
   through every turn end × every wait (job running, queued, ended during the turn, stop, restart) and asserts no
   orphan and the right next owner.
2. **Suite.** 15 cases mined by the rule in orchestration.md "Evaluation": 3 plus 12 more. 5 are a frozen holdout.
3. **Arms and trials.** Solo and desk, 2 trials per case and arm, serial at one load. Train round: 10 cases × 2 arms ×
   2 trials = 40 arms, about $140 (estimate). This gives the direction and the failure Pareto, not a rate.
4. **Labels.** Code labels orphan, limit, refusal and no diff; the model grader labels the rest. Rank by count × cost.
5. **One fix per round** at the owner of the top mode, then the same suite again.
6. **Prompt optimization last.** GEPA `optimize_anything` on the worker instructions (`claude.rs`) and the brief
   template, with the suite as evaluator, after the orphan count is 0; acceptance on the holdout.
7. **Regression.** Cases that pass graduate to a nightly regression run on main.

## 6. Steps

| # | Step | Built | Open |
|---|---|---|---|
| 1 | Typed turn end, `waits_on`, the no-orphan invariant and its log entries | `waits_on`; `orphan` for every wait the host ends (`WaitOn::by_host`: check-run, disk, load, limit) | `phase` and `wait` log entries |
| 2 | `next(phase, wait, event)` in core; the host only executes effects | `phase::answer_to` (where a check-run's answer goes) and `phase::settle_to` (where a settled result goes); record moves go through `TaskState::may_move` | the waits and the resume |
| 3 | Eval: 15-case suite, serial, code labeller on the new log entries | | all |
| 4 | Paid round 1, Pareto, one fix, round 2 | | all |
| 5 | GEPA on instructions and briefs | | all |

## 7. Owner decisions

1. Decided 2026-11-27: `paused` leaves the result schema (built: `waits_on`, wait `check_run`, the orphan entry).
   `needs_owner` keeps its stored name `blocked` until the inbox (orchestration.md step 5) gives it `basis` and
   `options`.
2. Decided 2026-11-27: an orphan wakes the chat that owns it, then stays an owner wait (built).
3. Open: budget for round 1 (about $140) and round 2.
