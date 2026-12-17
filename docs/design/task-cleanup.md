# Cleanup of what tasks and chats leave behind

Status: built (task 585, 2026-12-04); the contract is docs/tasks.md "Close". The causes below were checked before the build; two differed from the first guess (marked *Found*).

## The goal beyond the goal

The owner never sees, counts or removes wsx's leftovers. At any time this Mac holds only the copies, branches, sessions, processes and scratch folders a live task, chat or project service still needs, and a failed or interrupted cleanup fixes itself.

## What is left over today (census of this Mac, 2026-12-04)

| Leftover | Count | Why it stays (cause) |
|---|---|---|
| Exited chat-host sessions `task-<chat>` | 17, in 12 projects | A chat host leaves 20 s after its last turn; its wsxd session is closed only by the next start of that chat in that same folder (`close_left_session`, `crates/wsx-core/src/task/mod.rs:1067`). A quiet chat, or one whose first repo changed (`task-pizzahouse` in wsx, pygmalion, iam-studio), keeps its dead session for good. *Fixed:* wsxd removes a session wsx launched for its own program when the program exits ([daemon-state-store.md](../daemon-state-store.md)), so `close_left_session` is gone; a start only waits for a leaving host (`wait_for_left_host`). |
| A landed task's folder git no longer knows | `wsx-t581`, 242 MB, and its branch `wsx/t581` | Close stopped 66 processes running from the copy (a test `wsxd`, fixture `wsx` binaries) and then removed it (`cmd/work.rs:600-615`, `copy::remove` `copy.rs:316`). The worktree's registration went, the folder did not, and the error returned before `git branch -D`. *Found:* the task's own check-run scenarios still ran at the close (`check-run-5/7/8/9.log` written until 18:19:05, close at 18:18:53); their driver `python3 scripts/test-task.py` runs from no file in the copy, so the stop by executable missed it, and it made `.work/tk79543` while the folder was removed. |
| A folder re-created after its removal | `wsx-t584/.work/web-25568` | Same cause: the `web` scenario of its check-run (`check-run-9.log`, until 19:45) wrote its scratch folder after the copy was removed (close at 19:45:18). |
| A landed task's copy kept for 5 weeks | `dotfiles-t13`, 100 MB, clean | *Found:* not git ancestry (`wsx/t13` is an ancestor of `main`). The sweep treated the closed task's copy as any worktree and waited `tasks.prune.removeDays` (30) of idleness, read from git's `logs/HEAD` mtime, which git touched on 13 Nov. The close in October left it for a reason its log does not keep. wsx's own record says landed. |
| Processes that outlive a task | 66 at #581's close, 35 at #582's | Stopped at close, so not a leak at rest, but each close kills dozens: check runs leave daemons and fixtures behind during the task's life. |

Every one of these was missed by a cleanup path that exists. There are seven of them, each with its own view of what exists:

| Path | Finds leftovers by |
|---|---|
| `task close` (`cmd/work.rs`) | the task record, once, no retry |
| `stale::sweep` | git's worktree list and wsxd sessions per worktree |
| `stale::stop_leaked` | closed task records + libproc |
| `stale::sweep_scratch` | `.work` folders of known checkouts |
| `copy::remove_orphans` | worktree names `<repo>-deploy-<pid>` |
| `close_left_session` (gone: wsxd ends the session with its program) | a chat's next start, one folder |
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
2. **One pass ends things.** The project service runs one pass (at start, after every land or close, and on its sweep timer): for each owner that ended, look for processes that run in its copy (a copy that one holds stays until it ends, #708; nothing is stopped), then remove its files, then its branch, then the record entry. Each step is idempotent; a failed step stays in the record and the next pass retries it. `task close` becomes "mark ended, run the pass now".
3. **Ended is wsx's word, not git's.** A landed or closed task's copy is ended because its record says so, not because git finds its branch merged.
4. **Unknown things.** A folder, branch or session with wsx's naming (`<repo>-t<n>`, `wsx/t<n>`, `task-<chat>`) and no live owner is ended; anything else is flagged once, as today.
5. The seven paths above become the one pass, plus the owner's manual delete (web Sessions tab, TUI `d`), which calls the same code.

What does not change: the safety rules of `stale` (never the main checkout, never uncommitted work without the owner's confirm), the `pruned: ...` event lines, `tasks.prune.*` numbers (a lead may change any of them).

## Proof (the outside judge)

- **Census.** One read-only count of leftovers with no live owner, across every project on this Mac, by kind (the table above is its first run). It goes into the ledger. Target: **0 within one pass**, not "fewer".
- **Crash points.** A test kills the closer at each step (after the sessions, after the stop, mid-remove, before the branch delete) and once restarts wsxd mid-pass; after the next pass the census is 0. The test fails on today's code for the `wsx-t581` case.
- **Live.** After the deploy, the census on this Mac goes from 17 sessions + 2 folders + 1 branch + 1 copy (342 MB) to 0 by itself, with no hand cleanup.

## As built

- The owner records are the ones that exist: the task record (copy, branch, state), wsxd's session list (label, folder, exited) and the pid in a run copy's name. A second list beside them could disagree, which is the cause above; the leftovers on this Mac today are in no new list.
- `stale::leftovers` is the one question; `stale::pass` (repo service), `stale::end_task` (`task close` and the pass) and `stale::census` (ledger `leftovers`) ask it. `stale::stop_leaked`, `copy::remove_orphans` and close's own removal are gone; `wait_for_left_host` stays as a chat start's guard against a doubled label while the leaving host's pane ends.
- Processes that hold the copy are found by their current folder or executable under it, and never stopped (#708: a close once killed jobs a worker had detached). The task's mark `wsx_owner` is used only when a check ends: its shell stops what the check left.
- `copy::remove_folder` removes the folder first and lets git forget it after, so git never forgets a folder that stays.
- Proof: `crates/wsx/tests/task_cleanup.rs` (crash points `sessions`, `processes`, `files`, `folder`; a pass without wsxd; wsx's naming without an owner; a check's leftover); `a_copy_a_running_process_holds_stays_until_it_ends`: the writer keeps running, the copy and branch stay, and the pass removes them once it ends.

## Steps (one task, in order)

1. Census command and the crash-point test (both fail today).
2. The owner record and the one pass; delete the paths it replaces; docs/tasks.md "Close" and "Stale worktrees" become one section.
3. Deploy; read the census on this Mac.
