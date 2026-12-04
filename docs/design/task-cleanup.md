# Cleanup of what tasks and chats leave behind (proposal)

Status: a plan for the owner (2026-12-04). Nothing is built.

## The goal beyond the goal

The owner never sees, counts or removes wsx's leftovers. At any time this Mac holds only the copies, branches, sessions, processes and scratch folders a live task, chat or project service still needs, and a failed or interrupted cleanup fixes itself.

## What is left over today (census of this Mac, 2026-12-04)

| Leftover | Count | Why it stays (cause) |
|---|---|---|
| Exited chat-host sessions `task-<chat>` | 17, in 12 projects | A chat host leaves 20 s after its last turn; its wsxd session is closed only by the next start of that chat in that same folder (`close_left_session`, `crates/wsx-core/src/task/mod.rs:1067`). A quiet chat, or one whose first repo changed (`task-pizzahouse` in wsx, pygmalion, iam-studio), keeps its dead session for good. |
| A landed task's folder git no longer knows | `wsx-t581`, 242 MB, and its branch `wsx/t581` | Close stopped 66 processes running from the copy (a test `wsxd`, fixture `wsx` binaries) and then removed it (`cmd/work.rs:600-615`, `copy::remove` `copy.rs:316`). The worktree's registration went, the folder did not, and the error returned before `git branch -D`. Assuming (not proven): `remove_dir_all` failed because a stopped process or its child was still writing. |
| A folder re-created after its removal | `wsx-t584/.work/web-25568` | Same race: a web check process wrote its scratch folder after the copy was removed. |
| A landed task's copy kept for 5 weeks | `dotfiles-t13`, 100 MB, clean | Assuming (not proven): the sweep judges a copy by git ancestry ("merged into the default branch"); a land rebases, so the branch is not an ancestor, and the copy is only flagged. wsx's own record says landed. |
| Processes that outlive a task | 66 at #581's close, 35 at #582's | Stopped at close, so not a leak at rest, but each close kills dozens: check runs leave daemons and fixtures behind during the task's life. |

Every one of these was missed by a cleanup path that exists. There are seven of them, each with its own view of what exists:

| Path | Finds leftovers by |
|---|---|
| `task close` (`cmd/work.rs`) | the task record, once, no retry |
| `stale::sweep` | git's worktree list and wsxd sessions per worktree |
| `stale::stop_leaked` | closed task records + libproc |
| `stale::sweep_scratch` | `.work` folders of known checkouts |
| `copy::remove_orphans` | worktree names `<repo>-deploy-<pid>` |
| `close_left_session` | a chat's next start, one folder |
| host disk prune | the host's own copies, when disk is low |

**Root cause.** No one owns "what did wsx make, and is its owner still alive". Each path looks at the world from one side (git, wsxd, a record, a name pattern) and does one try. Whatever falls between them (a folder git forgot, a session in another folder, a copy git thinks unmerged) has no owner and stays.

## The design: one owner, one pass

```mermaid
flowchart LR
  M[wsx makes a thing] -->|written first| R[owner's record: task, chat or project service]
  R --> P[one cleanup pass in the project service]
  W[what exists: files, git, wsxd sessions, processes] --> P
  P -->|owner ended| E[end it: stop, then remove, then forget]
  P -->|step failed| R2[stays in the record, retried next pass]
  P -->|exists, no record| F[flag once, or end if it matches wsx's own naming]
```

1. **Record before making.** Every thing wsx makes is written to its owner's record before it is made: a task's copy, branch, sessions, previews, check-run scratch folders; a chat's host session per folder; a project's deploy and release copies. One list per owner, in wsx-core.
2. **One pass ends things.** The project service runs one pass (at start, after every land or close, and on its sweep timer): for each owner that ended, stop its processes and wait until they are gone, then remove its files, then its branch, then the record entry. Each step is idempotent; a failed step stays in the record and the next pass retries it. `task close` becomes "mark ended, run the pass now".
3. **Ended is wsx's word, not git's.** A landed or closed task's copy is ended because its record says so, not because git finds its branch merged.
4. **Unknown things.** A folder, branch or session with wsx's naming (`<repo>-t<n>`, `wsx/t<n>`, `task-<chat>`) and no live owner is ended; anything else is flagged once, as today.
5. The seven paths above become the one pass, plus the owner's manual delete (web Sessions tab, TUI `d`), which calls the same code.

What does not change: the safety rules of `stale` (never the main checkout, never uncommitted work without the owner's confirm), the `pruned: ...` event lines, `tasks.prune.*` numbers (a lead may change any of them).

## Proof (the outside judge)

- **Census.** One read-only count of leftovers with no live owner, across every project on this Mac, by kind (the table above is its first run). It goes into the ledger. Target: **0 within one pass**, not "fewer".
- **Crash points.** A test kills the closer at each step (after the sessions, after the stop, mid-remove, before the branch delete) and once restarts wsxd mid-pass; after the next pass the census is 0. The test fails on today's code for the `wsx-t581` case.
- **Live.** After the deploy, the census on this Mac goes from 17 sessions + 2 folders + 1 branch + 1 copy (342 MB) to 0 by itself, with no hand cleanup.

## Steps (one task, in order)

1. Census command and the crash-point test (both fail today).
2. The owner record and the one pass; delete the paths it replaces; docs/tasks.md "Close" and "Stale worktrees" become one section.
3. Deploy; read the census on this Mac.
