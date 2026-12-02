# Internal state: who owns each fact

Every piece of state wsx keeps, and the one owner of each fact. A fact held in two places is
derived from its owner at read time, not stored twice. Paths are under `~/.local/state/wsx/tasks`
unless noted; `P` is `<project-id>`, `N` a task number.

## Inventory

| State | Where | Writer | Readers | Lifetime |
|---|---|---|---|---|
| Task record, state and wait | `P/N/task.json` (`TaskRecord`) | the task host (`host.rs`); `store` for closes and moves | every view through `view::project_tasks`, `status::status`, `needs::stage` | until the folder is removed |
| Task log (events) | `P/N/log.jsonl` (`LogEvent`) | the task host, `store` | `history::timeline`, `report::render`, usage, web detail | with the task |
| Worker result | `P/N/result.json` (`WorkerResult`: summary, evidence, `human_verify`, `left_open`, memo, checks) | the host, from the worker's answer | `view::read_result`, web detail, `show --json`, the ready event | with the task |
| Report | `P/N/report.md` (`report::render`) | the host at each revision and state change | web sheet (parsed by headings), review job, PR body, `show` | with the task; rewritten per revision |
| Turn record, check-run, views hashes | `P/N/turn.json`, `check-run.json`, `views.json` | the host | stall detection, the check-run waiter | the turn / the run |
| To check items | `P/checks.jsonl` (`checks::CheckItem`) | `checks::change` at the task's result (#574) | `checks::open_items`, `Attention`, web detail, TUI | until a verdict, captures per `tasks.captureBudgetMb` |
| Captures | `P/N/captures/` | copied when the items are added | web media, sheets | open items' captures stay; the budget sweep removes the rest |
| Approvals | `P/approvals.jsonl` (`ApprovalLine`) | `owner::` requests and decisions | `chat_host::pending_approvals`, `Attention`, the host that runs them | with the project; closed requests are dropped lines |
| Main chat | `P/home.json` | `chats::set_main` | `store::main_chat`, `chats::owner` | until changed |
| Overview | `P/overview.md` | the lead | web, TUI, ledger | with the project |
| Repo service state | `P/repo.json` (`RepoState`: `seen`, `decisions_seen`, `runs_seen`, `deploys_seen_ms`, `routines_seen`, `sessions_seen`, `stalls`, `checkins`, `suggested_close`) | the repo service (`repo.rs`) | the repo service only | `seen` keeps open tasks only |
| Deploys, locks, push keys | `P/deploys.jsonl`, `deploy.lock`, `push.lock`, `post-keys.json`, `follow-up.log` | `cmd/deploy.rs`, `cmd/push.rs` | ledger, web, the service | rotated by size |
| Memory digest | `P/search.jsonl`, `search.lock`; the memory store in the project (`docs/memory.md`) | `memory::` | search, notes budget | per `docs/memory.md` |
| Chat | `chats/<name>/` : `chat.json` (repos), `log.jsonl`, `state.json` (`ChatState`: `turn_seen`, session, context), `goal.md`, `context.md`, `decisions.md`, `closed`, sockets | the chat host (`chat_runner.rs`), `chats::` | web chat, TUI, ledger, `Attention` | open until closed; `turn_seen` keeps open tasks only |
| Routines | `~/.local/state/wsx/routines/` (`routine::store`) | `wsx project routine`, the scheduler in wsxd | the repo service, ledger | per routine |
| Session state, layout | wsxd `state.json` (`docs/daemon-state-store.md`) | wsxd | TUI, web, CLI | the session |
| Check slot, machine limits | `check-slot/`, `claude.rate.json`, `agents/` | the scheduler (`schedule.rs`, `slot.rs`) | the hosts | the run |
| Web: media index, push choices, overview cache | web server memory and `push.json` | `wsx-web` | the web client | the server run; push choices until changed |
| TUI: attention marks | `App::chat_asks` | `spawn_chat_asks` thread, keyed by `store::stamp` | Workspace tree, `n`/`N` | redrawn from the stamp |

## Overlaps and their one owner

| Fact | Held by | One owner | Now |
|---|---|---|---|
| What waits for the owner, and the pill counts | the ledger's `for_you`, the chat rows' counts, the web overview's `counts`, the TUI's `Needs` (a fourth rule: main chat's questions only, approvals of every chat) | `needs::Attention` (one pass: items and per-chat counts; `total()` for the Workspace marks) | merged. A question in any open chat marks the project; a task no open chat owns is in no count |
| Task state words and waits (`WaitOn`, `status`) | `status::status`, read by every view | `status.rs` | already one owner; the serde aliases for pre-`check_run` records are gone |
| To check items | `result.json`, `report.md`, `checks.jsonl`, captures, events | `checks.jsonl` from the result (#574) | merged by #574 |
| Report text | `report.md` repeats Summary, Evidence, To check, Left open that `result.json` holds | `result.json` | **open**: the review job, the PR body and the web sheet still read the whole `report.md` (see below) |
| Seen cursors | `repo.json.seen` and `ChatState.turn_seen` grew one entry per task ever made (576 of 577 tasks on a real project) | open tasks only | merged: a landed or closed task is kept until the event or the summary showed it, then dropped |
| Memo | `result.json.memo`, the memory record, the ledger's recent memo, the event | the memory record | already one owner |
| Recap, idle task, `project.idle` | repo state (`recap_ms`, `idle_*`), config, a second scheduler beside routines | none: deleted (no use since 2026-11-22; a lead schedules its own wake with a check-in) | deleted |
| Old layouts | `manager-host` argv, `ChatDir::old_host_args`, the old-store refusal, `created_by: manager`, the moved-command refusal, `--to manager`, `tasks.manager`, `tasks.agent.fallback`, `capture` string | none: formats no longer on disk | deleted; `.work/migrate-t575.py` (not committed) rewrites the three `checks.jsonl` and 105 `result.json` that still had `capture`, drops the dead `repo.json` keys, prunes the seen maps and the orphan files |

## Not done, and why

- **`report.md` keeps git facts only** (Summary, Evidence, To check, Left open read from `result.json`).
  Five readers take the whole file: the web sheet (parsed by `## ` headings in `task.js`), the review job's
  prompt (`host.rs`), the PR body, `show --json` and the fix task's path (`cmd/check.rs`). One owner needs one
  `report::compose` that every reader calls; that is a data-source change with the same sheet, and it needs the
  `task` and `web` scenarios, which only the host runs. It is the next step.
- The web wire still says `manager` (JSON key, SSE kind, push choice, `wsx-manager-drafts`): renaming it deletes
  no lines. Skipped by decision.
- The web's old `#/p/<id>` and `#/p/<id>/c/<chat>` redirect stays: a project route is also the way to a chat with no
  main chat set.
- Kept on purpose: `wsx chat checkin` (the lead instructions name it; a routine needs an owner approval), the old
  `manager:<project>` sender names in chat logs, `LegacyDaemon` and `state.pre-restart.json` (live-session
  continuity), `hand` and `preview`.

```mermaid
flowchart LR
  record[task.json + log.jsonl] --> status[status::status and needs::stage]
  result[result.json] --> checks[checks.jsonl To check]
  status --> attention[needs::Attention]
  approvals[approvals.jsonl] --> attention
  checks --> attention
  asks[chat logs: open questions] --> attention
  attention --> web[web overview, Home, For you]
  attention --> tui[TUI Workspace marks]
  attention --> ledger[ledger for_you and chat rows]
```
