# Tasks (lead flow)

A task is one headless worker on its own branch and working copy. The caller never types into it; every action is one CLI call. No wsxd protocol change.

```sh
wsx task new "<prompt>" -p <project> [--from <ref>] [--title <words>] [--model <name>] [--hold <why>] [--files <glob>]... [--plan] [--into <n>] [--after <m> --because needs|files|check] [--size small|full] [--skip <step>]... --json   # or `-` (stdin) or --prompt-file <path>
wsx task list -p <project> [--all] --json
wsx task show <n> -p <project> --json            # record, result.json, report path, host_running, socket
wsx task why <n> --json                          # status, what it waits on, the last message, the end of its story
wsx task review <n> --json                       # its prompt, adds and steers, commits and diff against its base
wsx task add <n> --now "<text>" --json            # into the running turn (no --files or --title; with no turn running it is a plain add)
wsx task add <n> "<text>" [--files <glob>]... [--title <words>] --json   # after the turn (queued while a turn or the land checks run; a task with a queued add does not land); --title renames the task to what it now carries
wsx task stop <n> --json                         # interrupt, and nothing else wakes it (see Host, Stop); the next add resumes the conversation
wsx project stop -p <project> [--off] --json     # every chat turn and running task of the project at once (see Stop all)
wsx task land <n> [--owner-said <id> [--after <m>]] --json   # rebase, check, fast-forward (see Landing)
wsx task hold <n> "<why>" | --off --json         # the owner decides when it lands; see Hold
wsx task after <n> <m> "<then>" --because needs|files|check | <n> --off --json   # park <n> until <m> lands, then add <then>; see After another task
wsx task hand <n> [--back [--owner-said <id>]] --json  # owner only (a chat: --back on the owner's message): work on the task by hand (see By hand); --back: its commits are checked as the next revision
wsx task check-run [<n>...]                      # from a worker: run the checks as after its result
wsx task scoped                                  # from a worker: the profile's test command over the parts its edits touched (see Profiles)
wsx task close <n> [--discard] --json
wsx project commit <file>... -m <message> [--owner-said <id>] --json   # commit main checkout files on the default branch once its light checks pass
```

Three groups: `wsx chat` talks and decides, `wsx task` runs one task's life, `wsx project` holds the default branch, deploys, checks and routines. `-p <project>` and `--json` work before or after the subcommand (`digest`, `checkin`, `post` ignore `--json`; `ledger` is always JSON); `-p` may be left out inside a project or with one registered. A task number is `3` or `t3`. `new --model <name>` picks the worker's model, else `tasks.agent.model` (default `opus`).

## Store

`$XDG_STATE_HOME/wsx/tasks/<project-id>/<n>/`, each folder 0700 and each file 0600, opened without following links.

| File | Content | Limit |
|---|---|---|
| `task.json` | id, project, base, branch `wsx/t<n>`, working copy, pane, adapter, model, tools, checks, agent session, state, revision, `created_by` (`owner` or `chat:<name>`, of this or another project: see Chats), `small`, `reviewed`, `review_asked` (see Workflow; older records say `simplified`, `simplify_asked`), `hold`, `after` (`{task, text, since_unix_ms}`), `files` (expected path globs), `plan` (true until a `--plan` task's first result), `waiting` (`{on, reason}` while the state is `waiting`, on `check_slot` while checks wait for the check slot, on `land_stopped` while a ready task's landing stopped, and on `asks` while a ready task's result asks the owner; on `limit` also `until_ms`) | 64 KiB |
| `log.jsonl` | append-only: `created`, `message{prompt\|steer\|add}`, `agent` (short progress; `said: true` on the worker's own words), `blocked{denials}`, `result`, `checks`, `check_retry`, `check_run`, `check_queued{reason}`, `disk_wait{free_mb, min_gb}`, `revision`, `landed{commit}`, `delivered{artifacts}`, `undelivered{reason}`, `closed{discarded, dropped}`, `hand{by, dropped}`, `handback{by, commits}`, `hold{reason, by}`, `after{task, text, by}` (`task` null: the wait was ended by hand), `after_ended{task, landed}`, `limit_wait{until_ms}`, `ping{usage}`, `stopped` | 8 MiB for progress, 16 MiB hard |
| `result.json` | latest worker result, check results and `denials` | 256 KiB |
| `report.md` | the git facts of the latest revision (Changes) | |
| `captures/` | the pictures of the task's looks; kept within `tasks.captureBudgetMb` of the project (see Looks) | 2 MiB each image, 25 MiB each video |

- A host's control socket is not in the store (`sun_path` limit): `<TMPDIR>/wsx-<uid>/<kind>-<16 hex of sha256 of the store path>.sock`, `t` and `w` (task host, its broker), `m` and `b` (chat host, its broker), `r` (repo service); `/tmp` replaces a `TMPDIR` over 64 bytes. Folder 0700, socket 0600; a host and its callers must share `TMPDIR`; `show --json` names the task's socket.
- `<project-id>` is `<name-slug>-<first 8 hex of sha256(project path)>`. Numbers come from a locked `next` counter and are never reused, also after a failed start.
- One writer: the CLI writes before the host starts and after it exits; the host writes everything in between.
- States: `working` (an agent turn runs, also the turn that resolves a landing conflict), `waiting`, `checking`, `ready`, `failed`, `landed`, `closed`. `landed` and `closed` are not open. A `waiting` task names what it waits for in `waiting.on`, with a `reason` in plain words:

  | `on` | Why | Ends when |
  |---|---|---|
  | `owner` | the worker returned `blocked`, was stopped, its host restarted during a turn, or the task lost its mover (an `orphan`, see Check-run); a stored `paused` reads as `owner` | an `add` |
  | `check_run` | the worker returned `waits_on`: its turn ended on its own `check-run`, which is out; nothing is asked | the run's answer as the worker's next turn (see Check-run), or an `add` |
  | `disk` | less is free than `tasks.minFreeGb` plus the build its copy will still write ("Free disk"), or another task resumes from its disk wait | the host finds space (every 30 s) and it is first in the disk queue |
  | `load` | the turn waits in the turn queue behind others (status kind `queue`), or the Mac has no room: its cores in use plus a turn's learned cost are over `tasks.turns.headroom`, free memory is short, or `tasks.turns.max` turns run (status kind `load`) | the host looks every `tasks.turns.pollSeconds` and starts the turn by itself, first in the turn queue by urgency |
  | `hand` | the owner works in the copy (see By hand) | `handback` |
  | `plan` | a `--plan` task's first result is its plan (see Workflow) | an `add` |
  | `limit` | the agent hit its usage limit (see Claude adapter); `until_ms` names when it resumes | the host continues the session at that time, first in the limit queue |
- A prompt, steer or add is at most 64 KiB.

## Status

One function, `task::status::status` in `crates/wsx-core/src/task/status.rs`, puts a task's state into words: a short **label** for a row or a pill, and a **sentence** that says what it waits for, how long, the facts wsx has and what comes next: `<label>[ for <how long>]: <facts>. <next>`. The web, the push, the ledger, `wsx task show` (its `status:` line and `status` in `--json`), the TUI and the lead's events all show these words, and none makes its own. Rows and pills show the label; a task's thread, the TUI detail and `show` show the sentence; the push uses the label alone. How long counts from the task entering its state (a check slot wait from its `check_queued` entry). JSON has `status: {kind, label, sentence, since_unix_ms}`: a client picks a tone by `kind`, never by the words. Decisions never read these words: they test the record (`state`, `waiting.on`, `hold`, approvals). `kind` is one of `approval`, `stuck`, `lead`, `stopped`, `interrupted`, `owner`, `plan`, `hand`, `disk`, `limit`, `queue`, `load`, `check_slot`, `checking`, `conflict`, `working`, `land_stopped`, `held`, `after`, `review`, `ready`, `unchanged`, `failed`, `landed`, `closed`. The first row that matches wins:

| Facts | Label |
|---|---|---| |
| a pending approval of the task | Waiting for your approval |
| `stall::stuck` (a view of one task only: it asks the host) | Stuck |
| `owner`, the log's last word a `stopped` "stopped by request" | Stopped |
| `owner`, another `stopped` (the host restarted, the new wsx did not start) | Interrupted |
| `owner`, `asks`, `plan` or a `failed` task that waits on the lead (`waits_on.kind` `lead`; kind `lead`) | Waiting for its chat |
| `owner` or `plan` the lead tried and asks nothing about (`status::stopped`; kind `stopped`) | Stopped |
| `owner`, the worker returned `blocked` | Waiting for your answer |
| `owner`, the worker returned `blocked` or idle and the task waits for another (`after`; `task::status::owner_waits_after`: idle, or parked after its stop, which answers it; no turn starts, no owner need; a `blocked` while it already waited, a stop or an interrupted host is no such wait) | Waiting for #m to land |
| `plan` | Plan ready, waiting for you |
| `hand` | Waiting for you to hand it back |
| `disk` | Waiting for disk space |
| `limit` | Waiting for the usage limit |
| `check_run` (kind `checking`) | Running checks |
| `check_slot`, checks lane | Waiting for the check slot |
| `checking` | Running checks |
| `working`, resolving a landing conflict | Resolving a conflict |
| `working` | Working on build (2 of 3), or Working |
| `land_stopped` (state `ready`) | Landing stopped |
| `owner` (state `ready`: the result asks; kind `owner`) | Waiting for your answer |
| `ready`, held | Held |
| `ready`, waiting for another task (`after`) | Waiting for #12 to land |
| `ready`, its review job runs or is due (see Review) | Ready, under review |
| `ready`, otherwise | Ready: <what to do> (see below; kind `unchanged` when it changed nothing) |
| `failed` | Failed |
| `landed` | Landed |
| `closed` | Closed |

### Ready

A ready task that waits for the owner says what to do, what to check and what lands, in words made once (`status::ready_ask`) and read at each read. Its chat row (`needs::Ask`: `line`, `check`, `lands`) is `#n: <row>`, the check line and `Your turn · <lands> · <title>`; Home the first line, its thread starts with the ask (a bold first line, `Lands <lands> on <main>.`, the worker's summary and Land) and its status label is `Ready: <the row without "open">`, its sentence `Ready for <how long>: <that>. <checks, and what lands where>.` (a held task and a stopped land keep the labels of the table above). `lands` is `2 commits, 3 files` (`commits` and `paths_total` of the revision). The first row that matches wins:

| Ready task | Row | Check line |
|---|---|---|
| its land stopped | open: the land stopped | the reason |
| held, with a change | open, try it, then Land | the hold's words |
| the review did not pass, or gave no verdict | open: the review did not pass, or open: the review gave no verdict | its first finding, or why |
| changed nothing | open and close it, it changed nothing | none (a held one: the hold's words) |
| a pull request (`pull_request` of the record) | `GitHub PR 33 (<what it is>): <proof>; merge it?` | The checks passed, or No checks ran |
| otherwise | `<what it is>: land it on main?` (`open a pull request into main?` in a `land: pr` project) | The checks passed, or No checks ran |

*What it is* is the task's readable title (`view::readable_title`, at most 60 characters). *Proof* is wsx's own checks (`the checks passed`, `2 of 3 checks passed`, or `no check proves it`): GitHub's CI is never read, so it is never claimed. The label of a pill is the decision alone (`land it on main?`, `GitHub PR 33: merge it?`).

**A result that asks.** The worker's `question` (the first line the question, choices below as `- ` lines) is typed: a `done` result with one is normalized to `blocked` (`WorkerResult::normalized`) before anything reads it, so the task waits on `owner` with the question as its reason, its row and its status sentence, at any step (a plan step included), and no revision is recorded for it. Nothing guesses a question from the summary's text. Every adapter gets the field and the wording: Claude's schema, and Pi's and any adapter without structured output through the same `worker_result_schema` in its instructions (`claude.rs` `worker_instructions`).

**A pull request.** A worker that pushed its branch as a pull request reports `pull_request {url, base}`: `base` is the commit of the remote's default branch the branch starts from. `result_refused` (the one check of a result, also `wsx task result -`) refuses a base that is not an ancestor of HEAD, so the worker corrects it. `record_revision` then measures `commits` and `paths` from `base` with the same `copy::commits_after` and `changed_paths`, and keeps `pull_request` on the record: the branch's commits that the remote already had are not the task's. Local refs cannot name the remote's main (a stale `origin/main`, a push that leaves no remote ref), which is why the worker names it. The task never lands by itself (`status::land_auto` is false for it). The owner merges the pull request on the remote and presses *It is merged: end the task* (`Press::Merged`; in the TUI `(L) merged, end task` on the thread's ask and on the task's detail, which reads `pull_request` from the ledger row): that runs the land, which for such a task only ends it as landed (`PrOpened` and `Landed` in its log) and never moves the default branch. A `land: pr` project's own land (`open_pr`) is the same end.

A question, the lead's about the task or the result's own, keeps its own words.

**Who it waits on.** `task::status::waits_on` is the one rule for who holds an open task now, from `state`, `waiting`, `hold` and `after`, with no stored copy: `{kind, task, since_unix_ms}` (none when landed or closed), carried as `status.waits_on` and `flow.waits_on` and read by the stall check, the owner's needs and the lead's event model. `kind`: `check` (checks run) or `queue` (they wait for the check slot, or a `load` wait); `disk`, `limit`; `task` (a `ready` task with an `after`, a `plan` wait with one, or a parked `owner` wait); `review` (`status::under_review`); `host` (`working`); `lead` (a stop the task's chat was woken to answer and has not tried, `status::wakes_its_chat`: blocked, an orphan, an interrupted turn, a plan, a failure, a result that asks, nothing to land under auto land); `owner` (any other `owner`, `plan`, `hand`, `land_stopped`, held, `ready` or `failed` case, a `lead` one once the lead has tried, and any while the lead's open question names this task alone, `status::lead_ask`: since the question, also past the age a chat question expires, up to 30 days).

**The lead's try** (`status::lead_tried`): its reply to an event of the task since the task entered its state, or no reply within `tasks.ownerReminder.firstHours`. A worker that stopped to ask (`blocked`) keeps its question and choices for the owner. A tried stop with no question is `Stopped` for the owner: its row says why, what the lead said, and offers `Try again` and `Close it`, each sent to the chat as the owner's answer. A dismissed question leaves the task there too.

A task needs the owner (web Home, TUI marks) when it waits on `owner`, on `disk` or on a `limit` that is a failed sign-in, unless the owner works on it by hand. A usage limit ends by itself.

An `owner` wait's `waiting.reason` is the worker's whole summary (`text::question`: multi-line, at most 4000 characters), carried whole in `status.ask`; a place with room for one line shortens it.

**Moves.** One write changes `state` and `waiting`: `TaskRecord::move_to` (`crates/wsx-core/src/task/mod.rs`), which the task host and a `close` without a host call. It allows only the moves in `TaskState::may_move`; staying in the same state is always allowed. A `waiting` task holds any wait except a check's or a stopped landing's. A check slot wait holds in any other state; `land_stopped` holds only in `ready`. A result that asks the owner never reaches `ready`: it is `blocked` ("Ready", "A result that asks"). The host refuses any other move: it logs `move_refused` and leaves the record as it was.

| From | To |
|---|---|
| `working` | `waiting`, `checking`, `failed`, `closed` |
| `waiting` | `working`, `checking`, `failed`, `closed` |
| `checking` | `working`, `waiting`, `ready`, `failed`, `landed`, `closed` |
| `ready` | `working`, `waiting`, `checking`, `failed`, `landed`, `closed` |
| `failed` | `working`, `waiting`, `checking`, `closed` |
| `landed` | `closed` (`close --discard`) |

- An open task with a hold that is not ready adds "Held: <hold>." to its sentence, one waiting for another "Then it waits for #12 to land." with the reason; the task waited for adds "Waited for by #14, #15.", `status.waited_by` `[{task, because}]` and, on the waiter, `status.wait`.
- A task's title is `--title` (at most 60 characters, no control characters; either refuses the whole `new` or `add`), else the prompt's first line (at most 120 characters), shown without a leading `Owner <words>:` (`view::title`); `task add --title` replaces it. The web and the needs list name a task without `--title` by the first sentence of the worker's latest summary (`view::readable_title`).
- Each revision records `base` (where the branch leaves the default branch, `copy::fork_point`, so it follows a rebase, or the `base` of its `pull_request` ("Ready"); the end of an `--after` wait refreshes it too) and the paths changed in `base..r<k>`: at most 500 paths and 32 KiB in `paths`, the full count in `paths_total`.
- `new --files <glob>` (repeatable; `add --files` extends) records `files` in `task.json`: at most 64 globs, each at most 256 bytes, relative to the checkout, without `..`, a valid glob (`*` stays in one folder, `**` crosses folders). A glob without wildcards also covers what is under it. A `new` whose globs meet another open task's is made all the same and plans at once; `list` and `show` name the overlap.
- `list --json` gives each open task `overlaps: [{id, count, complete, declared}]`. A task's paths are those its revisions changed plus its `files` globs. Changed paths shared exactly come first; only when none are shared does a meeting through a glob count (`declared: true`). Two wildcard globs meet when their literal heads and tails agree (`src/*.rs` meets `src/**/*.rs`, not `src/*.md`). `show --json` adds up to 20 of the meeting `paths` per task. `complete` is false when a side kept fewer paths than it changed.

## Asks

An **ask** is one thing that waits for the owner (`task::needs::Ask`), derived at each read from the task records, `approvals.jsonl` and the chat logs; nothing stores it. `needs::Attention::read` is the one reading: the web, the TUI, the ledger's `for_you`, the push and the counts all use it. Home's read is `needs::Home` (an `Attention` and one row per open chat, `chats::open_rows`): files only, no git and no task's result, and the TUI reads the projects (and their routines) at once with `task::at_once`. The TUI's Home and the web's Home both list their chats from it; the ledger's `chats` stays for the lead, and its `recent` rows read their result file only for the `RECENT_TASKS` it keeps.

| `kind` | Comes from | The owner |
|---|---|---|
| `question` | a task that waits on the owner's answer, or an open question of a chat | answers (choices, Reply, Dismiss) |
| `fix` | a task that waits on disk or a failed sign-in | frees space or signs in; it then goes on |
| `stopped` | a tried stop ("Status") | `Try again` or `Close it` |
| `approval` | a pending request | Approve, Deny |
| `land` | a ready task nobody else holds | Land or Close |
| `look` | the newest look of an open task, unanswered (see Looks) | answer in words |

Each ask has the key of the thread it is answered in: the task's topic for one of a task (also an approval of that task, which then is the task's only ask besides its looks), else the thread of the reply that asks (`reply-<id>`); `Ask::task` says which task. Two tasks of one topic that ask are one row, at the most urgent. **For you** is one row per thread that asks (`needs::rows`): its most urgent ask, in the order of the table (`fix` second). The counts (`ChatCounts.turns`) are those rows, so a number and its list agree. A lead's question that a task's row asks is that row only.

## Words

The owner reads one of four words for a task, by whose move it is (`task::needs::word`); `Closed` tasks leave the lists, and why a task waits shows only in its thread ("Status"). Colour marks the owner's turn.

| Word (`stage`) | Rule, first match wins |
|---|---|
| `Your turn` (`your_turn`) | it has an open ask other than a stop, also when it waits for another task or has landed |
| `Stopped` (`stopped`) | its ask is a tried stop |
| `Closed` (`closed`) | closed |
| `Live` (`live`) | landed, and deployed where the project has `tasks.deploy.command` (`needs::Live`: a successful deploy's record in `deploys.jsonl` names it in `live`; a record from before that field has what had landed when it started; a task that changed nothing in the repository is live at once) |
| `In progress` (`in_progress`) | everything else, also a landed task no deploy has yet |

A thread says `Your turn`, `Lead working` or `Done` (`thread::ThreadState`). Each owner message
says where it stands (`thread::message_states`, from the log alone): `Waiting` (logged), `Read`
(`delivered`: a turn has it), then answered (a reply names it in `to`, a stand-in's does not),
which shows no mark. A turn that ends with no reply (`stopped`, `limit`) leaves it waiting, a held
turn that runs again logs its ids `delivered` again. The owner's stop drops what a turn had, and
so does a later turn's reply: no turn takes that again. A stand-in's call logs no delivery, so what
it answers stays `Waiting` for the lead, and `Held` while a `limit` with a time lasts (until the `limit` without one, or the lead's next reply with usage): the chats show it waiting where it was written, not queued at the end (`waiting_ids` queues only a stop's or an error's hold).

## Working copy

`<parent of main checkout>/<repo>-t<n>`: a detached `git worktree` at `--from <ref>` (default: the default branch; recorded as `base`), filled by an APFS clone (`cp -c -R -p`, which keeps folder mtimes; a plain copy as fallback) of the seed (see Build output), or of main without one, every top-level entry except `.git` and `target/<profile>/incremental`, then `git reset --hard`, `git clean -fd` (ignored build output stays warm) and `git switch -c wsx/t<n>`. Ignored files such as `.env` are copied and readable by the worker (a run copy of a deploy, release or commit check gets no `.work`); nested worktrees are removed. Projects with `.gitmodules` are refused. A failure removes all of it.

## Host

`wsx task new` starts hidden `wsx task host <project-id> <n>` as the argv of a wsxd session named `task-<n>` in the working copy. The host:

1. starts the adapter and sends the prompt;
2. prints one progress line per agent step to its terminal;
3. serves its control socket (see Store): one JSON request per connection (`status`, `steer`, `add`, `stop`, `land`, `hold`, `hand`, `handback`, `close`), one JSON answer `{ok, state, message}`;
4. reports its pane through `AgentReport` with provider `task`: working, checking and a wait on its check-run as Working, waiting on the owner as Blocked, ready as Done, failed as Error, waiting on disk or hands as Idle;
5. keeps running through `wsx daemon restart` (live handoff), because it is a pane process.

**Stop.** `wsx task stop <n>` (an open task that is not worked by hand) kills the agent, drops queued adds and logs `stopped`; the task waits on `owner` until an `add` from the lead or the owner. Nothing else starts a worker turn for it: not the end of a limit or disk wait, a rotation, a ping, a check retry or a land notice. The stop also drops the agent's late output and the checks that run (their results go to the log only). A worker's `check-run` started before the stop still ends: its entry and kept result are written, and its answer joins the prompt of the next `add`'s turn. A wake and a stop in the same second end stopped. A second `stop` answers "already stopped". A host restart keeps the wait on `owner`.

A host restarted by a cold daemon start or `wsx session restart task-<n>` (an exited pane) logs `stopped` for a running turn and waits on the owner. A host restarted while it was checking runs the checks again on the worker's last result, with the project's current checks.

**A deploy of wsx.** Before each agent turn and before landing a ready task, a task host whose executable file changed (device, inode, size, mtime) writes the turn to `handoff.txt` (first line `trigger: "<name>"`), answers its caller and execs the new file with the same pid and pane. A chat's host does the same. A land is dropped unanswered and the caller's retry (up to 3 s) reaches the new host. Install by renaming over the path (`cargo install`, `install`, a package manager), never moving the old file away first or overwriting it in place.

**Replacing a host.** `call_task_host` starts a new host in the session `task-<n>` and sends the request once more when, after 3 s of retries: the host closes a request it cannot read and the task is at rest (`ready`, `failed`, `waiting` on `owner` or `plan`; in any other state the caller gets an error to repeat later); or the socket is gone for an open task (a missing session or exited pane at once, a live pane after up to 20 s). `wsx task new` does the same after 10 s without an answer. Task, conversation, `after` and `hold` stay; a `working` task starts its turn again.

**A host that is gone** holds no turn, check or wait, so that restart loses nothing.

**A host hung in a turn.** A host that runs an older wsx and whose turn shows no output past `stall::turn_quiet_ms` is replaced (`wsx_core::task::replace`) after a `wsx project deploy` or `release`, when a chat's host starts, before a task request and by `ensure_lead`. The caller closes its session, stops processes with its `WSX_AGENT_TREE` mark (macOS) and logs `stopped`; the turn is handed to the new host. A stale host still writing output follows at its next turn.

## Stop all

`wsx project stop -p <project> [--off] --json`: the owner's, or the lead's agent on the owner's word, in one call and no model turn (`cmd/work.rs` `stop_all`).

1. It writes `tasks/<project-id>/stopped.json` (`store::set_project_stopped`) first, so a turn that ends now starts no other.
2. Each chat of the project whose host runs gets `ChatRequest::Stop`: its running turn and any limit or error hold end with no retry and no reply, `stopped{reason: "the owner stopped the project"}` is logged, and its queued events and chats' messages go; queued owner messages stay. That entry is a cut a restarted host keeps: before it, only owner messages never delivered queue again. The asking chat's own turn goes on to its reply.
3. Each open task that runs or would go on by itself (working, checking, waiting on disk, load, a slot, a limit or its check-run) gets the task `stop` (Host, Stop) from its running host; a gone host runs nothing and no new one starts. A task at rest (ready, failed, waiting on the owner, a plan or hands) stays as it is.

While the file is there: no chat takes a turn (events, check-ins, routine ends, chats' messages and owner messages from before the stop wait in its queue); an agent's `task new`, `add` and `land` are refused ("the owner stopped this project"); no review job or auto land starts. The owner's next message in any chat of the project removes it as it comes in, so its turn takes what waited; `--off` (owner only) removes it too. A message the owner types in one chat while the stop reaches the others ends the stop early, and that chat's turn may be the one the stop then ends. `crates/wsx/tests/project_stop.rs` replays the 2026-11-28 case, where a chat still in its turn restarted a task the lead had stopped.

## Agents

A task host and a chat's host drive one headless agent through an adapter (`crates/wsx/src/task/agent.rs`): `claude` or `pi`, picked by `tasks.agent.adapter` and `tasks.chats.adapter`. `tasks.agent.effort` and `tasks.chats.effort` (`low`, `medium`, `high`, `xhigh`, `max`; default `high`) go on every launch as Claude's `--effort` or Pi's `--thinking`; a task keeps its own as `effort` on the record (`high` with `--size small`), and the views show it after the model. The hosts never read an adapter's stream: each maps it to the same turn results, usage and usage limit.

- Registry: the global `config-v2.toml` names the agents, each `[[agents]]` with `name`, `command`, and for tasks `adapter`, `model`, `budget_usd_per_day`, `may` (see Permissions) and `extension` (Pi). `tasks.chats.standIns` lists up to 4 names, best first (a project without it uses the owner's `~/.config/wsx/wsx.config.yml`); only an entry whose `may` lists `answer` can stand in. `tasks.agent.fallback` and `maxWaitMinutes` are refused.
- A limit belongs to an account: `claude`, or `<adapter>-<provider>` for a model written `provider/id`. Every limit an agent reports is kept for the machine in `tasks/agents/<account>.json` (`since_ms`, `until_ms`, and for a provider's limit its `window` and the refused `model`), so no other host makes a call to learn it. A backoff within 15 minutes of the last one's end keeps its `since_ms`.
- A limit can lift before its reset, so the account record decides every wait (looked at every 10 s). It comes only from a provider answer and goes when a Claude call reports `rate_limit_event` `allowed`/`allowed_warning`, or by one host's probe every 30 s (`claude::probe_account`). A limit wsx made (budget, backoff, Pi refusal) shows "tries again at".
- Budget: a non-Claude account may spend the smallest `budget_usd_per_day` its agents set (1..=10000, default 10) per local day (`tasks/agents/<account>.spend.json`, the current day only). Past it the account counts as limited until midnight. A local model reports no cost.
- One conversation for life: a usage limit or failed sign-in is waited out on the agent the task or chat started on, and the conversation resumes; no other model takes over (`agent::next`: `Wait` or `Stay`).
- Turn record: `turn.json` in the task or chat folder (`stall::Turn`, the last turn only): `started_ms`, `agent`, `output_ms`, `quiet_ms`, `deadline_ms`, `ended{unix_ms, reason}`. Only the agent's lines move the deadline; `wsx task why` prints it.
- A hung turn ends: a turn with no agent line past its deadline (`stall::turn_quiet_ms`: `tasks.checkTimeoutSeconds` plus 10 minutes) is stopped by its own host with "no output for <span>: the agent was stopped". It is the turn's error: a worker's `failed` result, a chat's hold and retry (see Chat host).
- A failed sign-in (`agent::auth_failed`: Claude's OAuth expiry or revocation, a token refresh it could not finish (`can't save to the Keychain`, `another Claude Code process is refreshing it`), `Please run /login`, `Not logged in`, `Invalid API key` or `API Error: 401`, not a bare `Failed to authenticate.`) is waited out like a limit. The record `tasks/agents/<account>.auth.json` (`since_ms`, `until_ms`, `refused`, `refreshed_ms`; Pi on `anthropic/...` is `pi-anthropic`) makes every host on the account wait; it retries every 5 minutes (`store::sign_in_retry_ms`) and the first turn that succeeds, or that meets a usage limit, removes it. A worker waits on `limit` (`sign-in expired; tries again at HH:MM`) and resends the turn in a new process; a chat holds and resends held messages in full.
- Claude's sign-in is first refreshed by the host: inside the boundary a worker cannot save a new token to the keychain ("Permissions"), so the probe's call (`claude::probe_account`, same claim and 30 s period) runs outside it, at once and at each look of a wait. A call the provider answers, also with its usage limit, ends the wait (`refreshed_ms`) and every waiting worker and chat resumes. The sign-in is the owner's (`refused`: the For you item pushes, the chat says to sign in) only when that call fails, or a turn fails again: within 5 minutes of a refresh that went through, or on its retry time. Pi's is the owner's at once.
- Stand-in: during a hold, an unanswered owner message goes to the first agent that fills `organizer` with no limit on record (`may = ["answer"]`, `adapter: pi`). It is one call with no tools or stored conversation, given, in this order, the ledger summary, the notes cut to 4 KiB (`NOT SHOWN: the rest of the notes.`), the last exchanges and the held message(s) after "Answer this question first, in its language:", at most 3 minutes. Its system text names it (the agent choice's name) and the lead's return time (`status::resume_time`, left out when unknown); the user text never says the lead is away (kaos `train/standin`: this order and text lifted the mean score 0.237 to 0.455). Its reply is logged `reply{provisional: <name>}` and drawn as "Stand-in · <model>" (docs/design/stand-in-mark). It answers once the newest held message is 20 s old, all the held messages without a stand-in answer together, each under its own `> message <id>` line (`compose_reply` files one entry per place), and its call does not repeat the limit (the system text says it). The message stays due: the own agent answers after the hold, sees the stand-in's replies, and is asked to correct them. A stand-in that fails counts as limited for 5 minutes. Events never go to a stand-in.
- Local floor (`floor.rs`, [local-model](local-model.md)): the built-in stand-in `local-model`, used when no `standIns` agent fills the job.
- Shown agent: `agent{adapter, model, effort}` is the agent the task or chat runs on (`view.rs` `task_agent`, `chat_agent`).
- Process tree (`agent.rs` `AgentProcess`): each agent leads its own process group and gets `WSX_AGENT_TREE=<host pid>-<n>`. A stop (close, `stop`, rotation, discard, re-exec, end of output) closes stdin, sends SIGTERM to the group and the tree (`process::Tree`: processes with that value and their descendants), SIGKILL after 5 s, then reaps; `close` and the sweep also find strays by executable. The host never signals itself, a `__wsx_resume_supervisor` or anything by name. A host closed with its pane gets SIGKILL (`Terminal::terminate`) and never runs a stop: each agent start also starts `wsx task agent-guard <host pid> <leader> <tree>` in a session of its own, which waits until the host is gone (it ends when the leader ends first), then stops what carries the mark the same way. Stdin is written by a thread; after 64 waiting lines a send fails.
- An adapter without structured output returns a worker's result with `wsx task result -` (result JSON on stdin) through the host's broker during the turn; the host checks it against the result schema and uses the last one.

## Claude adapter

`claude -p --input-format stream-json --output-format stream-json --verbose --setting-sources project,local --permission-mode bypassPermissions --disable-slash-commands --model <model> --append-system-prompt <rules> --settings <no AI attribution, autoMemoryEnabled: false> --json-schema <result schema>` (see Permissions and Skills), with `--session-id <uuid>` first and `--resume <uuid>` after a stop. `--disable-slash-commands` leaves out the skill listing and the `Skill` tool. A chat other than the trusted lead also gets `claudeMdExcludes` in `--settings`: no CLAUDE.md files. The environment keeps only `HOME USER LOGNAME PATH SHELL LANG LC_ALL LC_CTYPE TMPDIR CLAUDE_CONFIG_DIR ANTHROPIC_API_KEY`, the proxy variables (a strict agent gets its egress proxy's, see Permissions), `NODE_EXTRA_CA_CERTS SSL_CERT_FILE CARGO_HOME RUSTUP_HOME`, then `tasks.env` (see Config); of `WSX_*` only what the host sets. A profile's `claude_config_dir` (docs/configuration.md "Profiles") becomes `CLAUDE_CONFIG_DIR`, and a missing folder stops the start. `GIT_EDITOR=true`. A stdout line over 4 MiB is dropped.

- No subagents: every launch adds `--disallowedTools Agent,Workflow,ScheduleWakeup,ReportFindings` (`NEVER_TOOLS`). On 2026-11-28 the 39 subagents of six tasks were 80% of the workers' tokens: each Explore or general-purpose one read about 6M, and a fork started from its parent's 149k context. A worker searches and reads itself; the review job ("Review") is the independent reader.
- Steer (`wsx task add --now`): a stream-json user message during a turn. Claude does not save it in its history, so the host logs it. With no running turn it is an add. The lead sends the owner's messages the same way (see Chat host).
- Reply text: a turn's text is its text blocks (main-conversation `assistant` lines, not a subagent's or API error's) joined with a blank line, since `result` holds only the last, without the progress lines: a block with a tool call after it in the turn that is one line of at most 200 characters (`LINE_CHARS`) and holds no `> message` marker (`chat_host::progress_line`). The last block is always the reply; one before a tool call that is longer, in several lines or with a marker is an answer and stays. A block of `-` or nothing is dropped (quiet, `says_nothing`). With none, `result` is the text. Pi does the same (`agent::turn_text`). Every text block is also logged as it comes (`ChatEvent::Agent` with `said`, whole up to 200 characters), so a progress line is never lost; it is no row of the chat. The typing bubble and the TUI's working line show the lead's last such line since its last reply (`chat_host::last_line`, `activity`), and the bubble leaves out the lead's name when the lead's bubble is right above. A reply stored before this keeps its progress lines as written. A worker's result is its structured output. Thinking is never shown: a chat turn with at least 100 thinking characters and twice the reply's gets one hidden follow-up asking for it as reply text or `-`, once until the owner writes.
- Usage (`usage` on `result` and the lead's `reply`): token counts summed over the turn's model calls; `context_tokens` and `model` from the last main-conversation call; `session_cost_micro_usd` is the session's running total and `cost_micro_usd` this turn's part; `calls`; `adapter`. A worker `result` also has `step` and `trigger` (`step`, `message`, `check_retry`, `verify`, `review_skill`, `review`, `check_run`, `conflict`, `result_retry`, `limit`, `rotation`, `disk`, `restart`; `reexec: true` when a re-exec carried it). A ping turn logs `ping{usage}`. `scripts/usage-report.py` tabulates them. Ref: [cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking).
- Usage totals (`crates/wsx-core/src/task/usage.rs`): `{cost_micro_usd, input_tokens, cache_read_tokens, cache_creation_tokens, output_tokens, turns}` per task (`show --json`, ledger rows) and project; the ledger's `usage` is `{today, week, days}` with `{workers, manager}` and per-day cost parts (`build`, `plan`, `context`, `review`, `memo`, `other`, `manager`).
- Usage filters (`usage::Filter`): the web's `api/tasks/usage` and the TUI filter by `period` (`today`, `week`, `five_hour`, `seven_day`), `who` (`workers`, `manager`) and `agent` (`claude` or `adapter/model`), and add `total`, `agents`, `projects`, `limits`.
- An updated agent: when the agent program's file changed, the host restarts the idle agent on the same conversation before its next turn (`agent claude <old> -> <new>`).
- Claude's limit state: the newest `rate_limit_info` is kept in `tasks/agents/claude.rate.json` (dropped after 8 days); `usage::limits` gives `[{agent, as_of_ms, status, windows: [{kind, status, utilization, resets_ms, start_ms}]}]`. Pi reports no limit.
- A structured result that arrives while background jobs run is taken at once and logged.
- A turn without a valid structured result: with no tokens it is Claude's own background-job notice turn, ignored. A model turn that ends while background jobs run (`background_tasks_changed`) waits for the turn after their `task_notification`, at most `tasks.checkTimeoutSeconds`. Otherwise one fixed turn asks for the result; a second failure fails the task. An error result fails at once.
- Usage limit: a `result` with `api_error: "usage_limit_reached"` is no result (no checks, no retry). The reset is the last-resetting rejected window of `rate_limit_info.unifiedWindows`, else `rate_limit_info.resetsAt`, else the text in this machine's zone; with none or one over 8 days ahead it backs off 5 minutes, doubling to an hour. The task waits on `limit` (`Claude 5-hour limit, resets <HH:MM>`), logs `limit_wait{until_ms}`, and 5 s after the reset sends the session "The session limit has reset. Continue the task where it stopped." with messages since (`stop` and `hand` end the wait). Tasks resume one at a time, oldest first (`tasks/limit-slot/`). A chat's host holds its turn the same way (`limit{until_ms, attempt, ids, events}`, a `limit` log entry) and delivers nothing else until then.
- Only the worker's own word makes the task wait without checks: `status: blocked` (on `owner`, the summary as reason) or `status: waits_on` (it needs its own `check-run`'s answer: on `check_run`; see Check-run). Denied tool calls (`permission_denials`) are evidence: logged on `result`, listed in `result.json` (`denials`) and the report; checks still run.
- Result schema: `{status: done|blocked|waits_on|failed, summary, changed[] (one to four plain lines of what the whole task does for the owner, the first at most 70 characters; the landed report and the chat row read it; missing reads as empty), decisions[{choice, reason}], evidence[{check, proof}], look{say, pictures[]}, left_open[], notes, memo}` (`memo`: see Memo; missing reads as empty). Also `question` (the one question only the owner can answer; empty for none; see Ready) and `pull_request{url, base}` (both empty for none; see Ready).

## Pi adapter

`pi --mode rpc --session-id <id> --session-dir <owner's Pi folder>/sessions/wsx --model <model> [-e <extension>] --no-extensions --no-mcp --no-prompt-templates --no-themes --no-context-files --no-skills --no-approve --append-system-prompt <rules> [--append-system-prompt <project AGENTS.md or CLAUDE.md>]` (`crates/wsx/src/task/pi.rs`, Pi's `rpc.md`). The owner's interactive setup is left out; the project's context file comes in. `--session-id` opens or creates the conversation, so the host's ID is the conversation.

- Extension: an `[[agents]]` entry with `adapter = "pi"` may set `extension = "<absolute path>"`; a launch with that entry's model adds `-e <path>`. A path that is not a file fails the launch.
- Runner policy: a launch with an extension writes `policy.json` (0600, `{tools, read, write, secrets}` from `Boundary::runner_file`) and sets `PYGMALION_POLICY` and `PYGMALION_POLICY_SHA256`; the Seatbelt profile stays the gate. The runner's `{"pygmalion":"deny"|"policy"}` stderr lines become progress lines.
- Pi folder: each launch sets `PI_CODING_AGENT_DIR` to a 0700 `TMPDIR` folder `wsx-pi-<host pid>-<n>` holding a copy of the owner's `models.json`, removed when the agent stops. The owner's `settings.json`, packages, extensions and `auth.json` are not read: a provider key comes from the environment (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`) or `models.json`.
- A message is an RPC `prompt` with `streamingBehavior: steer`; `agent_start` to `agent_settled` is one turn. Usage sums the run's assistant messages; the context is the last message's input and cache tokens.
- The worker's result comes through `wsx task result -` (Agents); the instructions carry the schema.
- A run that ends in an error naming missing credit or billing, a refused login or an unknown model counts as a 6-hour limit. A 429, rate or usage limit, quota or unreachable server is a limit with no reset: the host backs off (Claude adapter "Usage limit"). Another error ends the turn as an error. A `prompt` Pi refuses (`success: false`) is the turn's failed result with the same limit rule.
- A stand-in's call adds `--no-session --no-tools --thinking off` and its own `--system-prompt`, in place of the session id, Pi's coding prompt, context file and skills.
- `set_model` takes `provider/id`. Stop queues `abort`, then stops the process tree.

## Agent stream recordings

`crates/wsx/tests/fixtures/agent-streams/<claude|pi>/<scenario>.jsonl` holds scrubbed turns of the real CLIs; `stream_tests.rs` runs them through the adapters and `agent_stream_fakes.rs` holds the fake CLIs to their shape. Refresh with `python3 -B scripts/record-agent-streams.py [claude|pi] [scenario ...]` (logged-in CLIs), as the folder's `README.md` says, and review the diff for anything personal.

## Permissions

wsx owns the boundary (`crates/wsx/src/task/boundary.rs`). The task host and a chat's host start the agent as `/usr/bin/sandbox-exec -p <profile> <adapter argv>`, so one macOS Seatbelt profile per role covers the whole process tree. Inside it the adapter runs in its no-prompt mode, so nothing waits on a permission. Without Seatbelt (Linux) an agent start fails. Before each start the host applies the profile to `/usr/bin/true`; a refusal (a profile it cannot parse, or a host inside another sandbox) fails the start with sandbox-exec's words.

The profile is a deny-list on `(allow default)`; the last matching rule wins:

| Rule | Worker | Lead |
|---|---|---|
| no read or write | `~/.ssh`, `~/.aws`, `~/.gnupg` | same |
| no write | `~/Library/Keychains` (reads stay: sign-in reads it), the wsx config and state folders, the routine store (`routines` beside wsxd's socket, which wsxd runs outside the boundary), other task copies `<repo>-t<n>` (also later ones), the default branch's ref and reflog and their `.lock`, the main checkout's files, index and HEAD, and the git folder's `hooks` and `config`. The rest of the git folder stays open: a copy keeps its objects, branch and `worktrees/<copy>` there | the same, but the trusted lead (the main chat with no goal) writes the main checkout and git folder (not `hooks` and `config`) as a plain session does. Any other chat, and an untrusted lead, write neither: their `wsx` commands run in the host through the broker, so `land` and `commit` write them |
| no write, unless listed | `/Volumes`. The owner's `tasks.boundary.writable` (`~/.config/wsx/wsx.config.yml`, folders `/Volumes/<volume>/<folder>`, at most 32; a project's config is refused) opens folders for every role; the denials above still win, and a project on another volume keeps its copy and git folder | same |
| no signal | to any process outside its own sandbox (`(allow signal (target same-sandbox))`): never another worker, the lead, wsxd or the owner's processes | same, but the trusted lead signals any process, as a plain session does |
| no exec | nothing | `git-remote-*`, `git-receive-pack`, `/usr/bin/ssh`; `url.wsx-task-push::.pushInsteadOf` is also set, so every `git push` fails |
| written again | its working copy and task folder | `tasks/chats/` |

Everything else is open: writes in home, any host, loopback listen, PTYs and Chrome. Paths are matched as real paths. Nothing is granted: there is no permission wait. A record that waited on `permission` reads as `owner`. A worker that cannot go on returns `blocked`. The instructions say to stop a job only by the pid or process group it started, never `pkill -f` or `killall` (such a match can hit other agents' argv). Seatbelt does not nest, so tests that start task hosts run as checks. `wsx task boundary-profile` (hidden) prints a profile.

**One rule: role, agent, trust.** What an agent may do is decided outside the model, in `wsx_core::task::policy`: `Policy::of(trust, role, agent)` is the role's capabilities cut to what the agent's `[[agents]]` entry passed; the brokers refuse the rest (exit 2).

*Capability* (one enum, `Capability`): `read` (`list`, `show`, `ledger`, `deployed`, `chat read`, `search`, `check`, `routine list|show|logs`), `notify` (`post`, `digest`, `say`), `answer` (reply text to the owner), `backlog` (`after`, `hold`), `note` (the lead's notes), `handoff` (rotation notes), `create_task` (`new`), `direct` (`add`, `stop`, `move`), `close`, `discard` (`close --discard`), `land` (also `project commit`), `deploy` (`deploy`, `release`, `push`, `sync`, `project add`), `routine` (`routine add|edit|delete|enable|disable|run|cancel|fire`, `checkin`), `approve` (the owner's commands: `approve`, `deny`, `hand`, `chat new|list|close`, `dismiss`, hidden host commands; the CLI judges these itself for a chat), `result` (`result`, `check-run`), `recall` (`wsx memory search|recall|status|list`), `remember` (`wsx memory add|update|supersede|reindex`), `decide` (a `rule` record), `ask` (`run`, see Approved runs) and `skill` (`wsx skill propose|revise|activate|retire|restore|sweep`; reading skills is `recall`; docs/skills.md). `recall` and `ask` are every holding role's whatever `may` lists; an untrusted agent has none of `remember`, `decide` and `skill`; a worker never has `skill`. `TaskCmd::needs` and `MemoryCmd::needs` name each command's capability.

*Role* (a built-in table; an entry's `may` picks which it fills, see Agents):

| Role | Capabilities | Runs as |
|---|---|---|
| lead (`Role::Lead`) | all, and it works as a plain session ("Lead") | the main chat's host when that chat has no agent of its own, whatever its goal (`chats::runs_as_lead`) and its agent is trusted; `Policy::of` makes an untrusted lead a chat |
| chat (`manager`) | all | every other chat's host (`WSX_TASK_ACTOR=chat:<name>`) |
| organizer | `read`, `answer`, `backlog`, `note`, `recall` | the stand-in during a hold |
| worker | `result`, `recall`, `remember`, `ask` | the task host |
| reviewer | `read`, `recall` | the review job (see Review) |

*Agent*: `may = ["read", "answer"]` lists the capabilities an entry passed; no list is all of the role's. Several entries with one adapter and model give what all of them pass. The owner writes the list by hand.

*Trust* decides the profile and approval rules, not capabilities. `trusted` is only the Claude adapter with no `ANTHROPIC_BASE_URL`; every other agent (Pi, Claude on another endpoint) is `untrusted`, derived at each start. An untrusted agent gets the same denials and also: writes only `/dev/null`, terminals, `$TMPDIR`, its role's folders (a worker: copy, task and git folder; a chat: its folder) and the adapter's state folder (credential file unreadable); no reads of `~/.config/gh`, `~/.netrc`, `~/.npmrc`, `~/.claude` (but the owner's skills folder, "Skills"), Keychains or wsx config; network only loopback, the broker socket and the egress proxy (no other Unix socket, wsxd's included); no `sudo`, `su`, `osascript`, `launchctl`, `open`; only its provider's API key; and every outward command is a request to the owner (`--owner-said` ignored).

A strict agent on a remote provider reaches only it, through an HTTP CONNECT proxy on `127.0.0.1` that its host runs per agent process (`crates/wsx/src/task/egress.rs`; the profile allows only loopback, since `sandbox-exec` cannot name a remote host). The provider is `baseUrl` in Pi's `models.json`, the built-in `api.anthropic.com` (plus `platform.claude.com`) or `api.openai.com`, or Claude's `ANTHROPIC_BASE_URL`. Other targets and plain HTTP get 403; private or loopback resolutions are refused unless the provider is there; at most 32 tunnels; a request head over 8 KiB or slower than 10 s ends, and so does a tunnel idle for 10 minutes. The agent gets `HTTPS_PROXY`/`HTTP_PROXY` and `NO_PROXY=127.0.0.1,localhost,::1`. Loopback stays open on every port (a private chat's agent: its model's port only, "Private chats"), and a built-in provider's `auth.json` stays readable.

A chat's host checks every `chat`, `task`, `project` command its agent sends against the policy, a task host a worker's the same way (only `result`, `check-run`, `wsx memory`, and `wsx project run` for its own project, with no `-p`). A refusal exits 2 and names the cause (`<command> is not for the <role> role`, or beyond what the agent's `may` passed). The CLI keeps the finer rules (the owner's word) for commands that reach it another way. A command without the broker (`WSX_TASK_BROKER` unset) runs as the owner's CLI, but writes the state, which the profile denies. A missing `WSX_TASK_TRUST` means trusted; any other value than `trusted` is untrusted.

- The broker: a host serves `b-<hash>.sock` (chat) or `w-<hash>.sock` (task) as `WSX_TASK_BROKER`. Under it the `wsx` CLI sends its argv, folder and a `-` stdin (at most 1 MiB) to the host and prints the answer; other commands exit 2. A chat's host takes `chat`, `task`, `project`, `memory` (old forms and hidden host commands refused) and, for the trusted lead only, any other `wsx` command (`session`, `daemon`, `routine`, ...), which it runs as the owner's CLI would; other chats' other commands exit 2. The group is the parsed command's, so a flag before it changes nothing. A command clap does not run, other than a group with a word after it, gets clap's own help, version or usage error from the host. It runs its own binary with `WSX_TASK_ACTOR=chat:<name>` and `WSX_TASK_TRUST`, keeps 1 MiB of each stream and stops a command after 15 minutes (exit 124); a deploy or release answers once started. Approval rules still see the lead actor.

## Skills

Every worker and chat has all of the owner's skills, with no config. Before each launch the host links `skills-plugin/skills` in the task's or chat's folder to the owner's skills folder: `<profile claude_config_dir>/skills`, else `$CLAUDE_CONFIG_DIR/skills` or `~/.claude/skills` (`claude::skills_link`). The instructions list only the names, the folders that hold a `SKILL.md`, and say to read `<link>/<name>/SKILL.md` when one fits (`claude::skills_note`). No agent gets a skill listing, a `Skill` tool, `--plugin-dir` or Pi's `--skill`. Their boundary leaves that folder readable, also where a strict profile hides `~/.claude` (the lean runner's policy has no exception, so its `secrets` name every other entry there, as `~/.claude/!(skills)`); where a link at the folder itself leads opens nothing the profile hides, so a skills folder linked into one is unreadable to a strict agent. Without a skills folder the instructions say nothing of skills. The review job gets none.

**One name.** A skill is `<name>`, its folder, for the owner and for both adapters: no agent loads a plugin that would prefix it, so a message's `/<name>` reaches the agent as typed. `owner:<name>` is only how a workflow step prompt stores a skill (see Workflow); what the owner reads says `/<name>`.

## Workflow

The stages are fixed: the lead talks the request through with the owner and sizes it (the trusted lead builds its own line of work itself, "Lead"), workers build (a larger task plans first), the host checks, a review job reviews and lands (see Review). The words each stage gets are the project's:

```yaml
tasks:
  workflow:
    build: "..."         # added to every worker's instructions
    review: "..."        # added to the review job's instructions (see Review)
    steps:               # the worker's turns in order; none (default) is one build turn
      - name: context
        prompt: Use owner:recall to load the context of this task.
      - name: plan
        prompt: Use owner:develop to explore and plan. Do not edit yet.
      - name: build
        prompt: Implement the plan.
```

**Steps.** With `steps` the host sends each step as its own turn of the same worker conversation (first turn: the prompt and "Step 1 of N, <name>: <prompt>"); a `done` result starts the next, with any message queued meanwhile. Each step's text asks the worker to wait for or stop its background jobs before its result, and the last asks for the memo (see Memo). Checks run after the last step; retries, conflicts and adds after that are ordinary turns. A step that returns `blocked` waits on `owner` and the answer continues it. The record keeps `steps` as at `task new` and the index `step`. A project's `tasks.workflow.steps` wins; without them the owner's `~/.config/wsx/wsx.config.yml` (or under `$XDG_CONFIG_HOME`) is used, of which only `tasks.workflow.steps` is read. At most 12 steps; a name is 1 to 32 letters, digits, `-` or `_`, unique; a prompt is 1 to 16 KiB. A bad step refuses `task new`. So does a step that names an owner skill the owner does not have: a prompt names a skill as `owner:<name>` (letters, digits, `-`, `_`), and `<owner skills folder>/<name>/SKILL.md` (see Skills) must exist, else `task new` says which step and name and creates no task (`claude::missing_skills`, one check for both adapters; its line names the skill `/<name>`). Only the steps the task runs are checked: a `--skip`ped step, or one `--size small` leaves out, is not. `task new --skip <step>` (repeatable) leaves a step out; an unknown name, or skipping every step, is refused.

**Changing a step.** `wsx project workflow show [--global]` prints the steps the project runs, the file that names them and any owner skill they lack; a skill reads `/<name>` there (`--json` gives the stored `owner:<name>`). `wsx project workflow step <name> <prompt>|-|--prompt-file <file> [--global]` replaces the prompt of one step, in the project's `wsx.config.yml` (left uncommitted) or with `--global` in the owner's file. It is the owner's; a chat's agent runs it only with `--owner-said <id>` of an owner message of its turn (the gate of `chat new`), and its host does the write, outside the boundary that keeps the owner's file from it. So a chat gives the prompt as text or on standard input (`-`, `--prompt-file -`), never by a file's path, which the host would read for it. A worker never runs it. It refuses a step the file does not name (it adds and removes none) and a prompt that names an owner skill the owner lacks. A `/<name>` of a skill the owner has is stored `owner:<name>` (`claude::stored_prompt`). Only that prompt changes, written as one quoted line: comments and other keys stay (`config::workflow`), the file is refused unless the new text differs by that prompt alone, and a step not in block style is not changed. A project file that is a link is refused; the owner's link is followed.

**Lean flow** (`crates/wsx/src/task/cmd/new.rs` `folded_steps`, `host.rs` `task_context`). No turn runs only to load context or write the memo:

- The first turn adds, after the prompt, the host's task context: the task's `--files`, the open tasks that share them and the memory's start block ([memory.md](memory.md) "Start set"), at most 4 KiB with what did not fit named.
- A step named `context` is not a turn: its prompt joins the next step as "If the task context above is not enough: <prompt>". A step named `memo` joins the step before it as "For the memo: <prompt>". With no other step the task is one turn.
- `task new --size small` (a change the lead can state: what, where, how it proves itself) runs only the `build` step on `tasks.agent.smallModel` with effort `high`. `--model` still wins; `--skip` does not go with it. The default `full` runs every step on `tasks.agent.model`.
- **Review skill check** (`TaskRecord::review_skills`, `review_missing`): the skills the step named `review` names (`owner:<name>`) are its proof; with none, or with no `review` step, there is no check. A full (not `small`) task that ends `done` without reading the `SKILL.md` of any one of them (and has a change to land) is sent back once (trigger `review_skill`); if it still has not, it is ready with `review skill did not run`. The read is what the agent's stream shows: a Claude `Read` or a Pi `read` of the listed path (`claude::skill_read`). A shell command that prints the file does not count. A renamed review skill moves the check with the step's words.

- Defaults name no skill. `build`: keep the change lean, reuse what exists, remove what the change makes dead, and simplify the diff. `review`: nothing beyond the fixed review.
- Plan first: `task new --plan` asks for a short plan as the first result, with no edits and no checks; the task waits on `plan` until `wsx task add`. Use it, or `--hold`, for large or costly-to-undo work.

**Context rotation.** A worker conversation that grows past `tasks.agent.rotateTokens` (default 200000, 1000..=2000000; the main checkout's config at that turn) continues in a fresh one (`host.rs` `rotation_due`). The size is the last model call's context, read at the next turn's start; a turn that passes the limit runs to its end (Pi reports the size only with its result). A conversation of at least half that size also rotates when the agent last answered more than `tasks.agent.rotateIdleSeconds` ago (default 3600, 0..=86400, 0 = never; Claude's prompt cache lives 1 hour). Before the next turn the host asks, in the old conversation, for handoff notes in `rotate-notes.md` of the task folder (at most 12 KB; its result is not checked, logged `agent` "handoff notes: …"). It then ends the conversation, logs `rotated{tokens, reason}` and starts the waiting turn in a new one that opens with: the task continues from a closed conversation, see git for the working copy, load project knowledge again, the task's prompt, the newest instruction wins, the step (only when the ended turn was a step or check retry), the waiting turn and queued messages, then the notes (inline, a path when over 16 KiB). `rotate-notes.md` is deleted before each request and once inline, so stale notes are never fed. The notes are also stored as a memory record, deleted when the task ends ([memory.md](memory.md) "Deletion"). Never for the turn that asks again for a missing result, nor while a `check-run` waits.

**Keep-warm pings.** A task waiting on its checks (also on the check slot) or its `check_run` is pinged, not rotated (`host.rs` `ping_due`): when the agent last answered `tasks.agent.keepWarmSeconds` ago (default 3300, 0..=3599, 0 = never), one no-op turn ("wsx keep-alive: ...") reads the cached context and writes it again. It logs `ping{usage}` and counts as an answer.

- At most 3 pings in a row (`KEEP_WARM_PINGS`); a real turn resets. No ping in a usage limit or disk wait, by hand, over 1 h after the last answer, at `rotateTokens`, or for a ready or owner-waiting task. A turn that comes during a ping follows it.

## Checks, revisions and report

After each result that is not `blocked` or `waits_on` the host runs `tasks.checks` with `/bin/sh -c` in the working copy. Checks and `tasks.checkTimeoutSeconds` (default 1200) are the main checkout's config at that moment, and the record's `checks` follow. Each check's whole output goes to `check-<n>.log` in the task folder (`check-run-<n>.log` for a `check-run`); the result keeps the last 8 KiB, naming the cut and the log. The environment has no `WSX_*`, plus `tasks.env`; a timed-out check's process group is killed. The host then sets `refs/wsx/task/<n>/r<k>` to the worker's HEAD; the host commits nothing. `ready` needs worker status `done` and every check at exit 0, else `failed`. A `done` result with a failed check is first sent back: the host logs `check_retry{revision, attempt, commands}` and starts a turn with each failed command, how it ended and the last 3 KiB of output. After 2 such turns the task is `failed`; an add allows 2 more. A landing's checks are never retried.

### Artifacts

A worker commits every change to the repository. A deliverable that belongs outside it (a PDF in iCloud) is not copied in: the worker lists its absolute path in the result's `artifacts` and makes no commit for it. A `done` result with artifacts ends the task by itself (`host.rs` `delivery`) when the branch and HEAD have no commit off the default branch, the copy has no changed or new file but the look's pictures, each path is absolute, exists and lies outside the copy and the project's checkout, and nothing keeps the task (a hold, `after`, a queued message, an open child, a summary that asks the owner). No check, review, land or deploy runs: the task goes from `checking` to `landed` with `delivered{artifacts}` in place of `landed{commit}`, so a task that waits for it goes on, it closes itself; its status reads "Delivered", the report has `## Artifacts`, and the `done` event names the paths. Artifacts that are refused (a path or a changed file as above) log `undelivered{reason}` and leave it `ready`.

A `ready` revision that changed nothing (`paths_total` 0) is never reviewed or landed by itself: its status has kind `unchanged`, the owner's button is Close instead of Land (`view::owner_actions`), and `wsx task close <n>` ends it. Under auto land nothing else would move it, so it wakes its chat ("Chat host").

**Check slot.** Machine-wide, two lanes (policy and widths: [scheduler](design/scheduler.md), `wsx_core::task::schedule`): `checks`, one at a time, for `tasks.checks` runs and plain `check-run`s; `scenarios`, load-bounded and at most 3 (`WSX_SCENARIO_SLOTS` lowers it), for runs that name a scenario. Worker turns have their own lane (`turn-slot`, `waiting.on: load`): a turn starts when the Mac has room now, several at once, and holds a slot while it runs (`tasks.turns`). Slots are `flock`s (`slot.rs`), so a dead host never blocks. Order: landing checks, runs another task waits for, owner-made tasks, the rest. A `check-run` of only plain `cargo fmt`, `build` or `check` commands skips the queue. A waiting run shows `waiting: {on: check_slot}` and logs `check_queued`; timeouts count from the start.

**Time.** Each check result (log events, `result.json`, `show --json`, the ledger) has `ms`, `queued_ms` (slot wait) and, when reused, `stored: true` with that run's `ms`.

**Check-run.** Before its result a worker may run `wsx task check-run 2 3` (checks by the number its instructions list, or scenario names). The CLI sends it to the task host's broker, which runs them in the check slot as after a result, answers each command and its end (a failed one's output), exit 0 when all passed, and logs `check_run{results}`; no revision. The CLI waits without a read timeout. A run that must wait for the slot answers every waiting call at once with exit 0 and `queued for the machine's check slot: its answer comes after your result`. A failing check in code the worker did not touch is not the task's: it names it in its summary and does not rerun it. After a rebase or conflict fix the worker runs no `check-run`. A bare `check-run` (every check) is answered only in the workflow's last step, where it is the run the result's checks reuse (`kept_checks`); in an earlier step it is refused with the cheap path (the profile's quick check, `wsx task scoped`), and a named check or scenario still runs. The scenarios a done result touches start after the last step's result, not after each step's. It is refused while the owner works by hand.

- Kept results: from a clean, unchanged tree with no timeout or full disk the host keeps each result by tree id (in memory, one tree); later runs and the checks after a result reuse them (`stored: true`). A check that exits 75 (temporary failure) is never kept.
- Restart: `check-run.json` records a pending run, and a restarted host on the same HEAD runs it again. The host does not exec a replaced binary meanwhile.
- Overlap: a repeat of the same checks on the same commit joins the pending run; on another commit it queues behind it (`queued behind your check-run on commit <12 chars>`); other checks on the same commit, or any while a result's checks run, are refused.
- **A run never holds the task.** A result that comes before its answer settles at once, and `land` does not wait. A task waiting on it (`check_run`) gets the answer, pass or failure, as the next turn, also on a moved HEAD; if an add's turn started meanwhile, the answer waits for that result. Otherwise a pass starts no turn (on a clean tree with a `done` result the host adds one `evidence` entry `wsx task check-run <names> passed (recorded by the host)`), and a failure of the task's own reopens it with one `check_run` turn holding the answer. A failure on a commit that is no longer HEAD, or of a closed task, is only logged; one that ends after the land is an event in the owner's chat (see Scenarios). A run that ends while the task is stopped keeps its answer for the next add and gives the lead one event.
- **No orphan.** `wsx task result -` refuses `waits_on` with no run out. A structured `waits_on` without one, a `check_run` wait whose run is gone, or a `disk`, `load` or `limit` wait whose held work is gone has nobody to move it: the host logs `orphan{reason}`, the task waits on `owner` and the owning chat hears it. Checks of a result never run beside their own earlier run.

**Scenarios.** `tasks.scenarios` maps a name to a slower end-to-end command; `tasks.scenarioPaths` maps a name to path globs (a literal covers what is under it). A scenario runs only by name or number in `check-run`, or by paths: never in a bare `check-run` or a land. It uses the slot, timeout, `tasks.env` and kept results; like checks it is the main checkout's config, never the copy's.

- By paths: after a `done` result on a clean tree (not a plan, not stopped, no run pending) the host runs, in the background, each scenario whose `scenarioPaths` name a path the task changed and that has no kept result on this tree. A changed path that no `scenarioPaths` and no `tasks.scenarioFree` glob names (or a change past 500 paths) runs every scenario with paths; a change only `scenarioFree` names runs none (`copy::touched_scenarios`). A land is no wait for them: one still out goes on, and with none for the landed commit they start at the land (a pull request or a child's land starts none). `wsx task close` follows the run's end; a failure posts `#N landed, but check-run <names> failed on <commit>` with the end of its output to the owner's chat, which wakes it, since the task has no turn left to reopen.
- Outside the change: a named scenario whose paths name none of the changed paths does not fail the task when it fails: the host records evidence `wsx task check-run <names> failed outside the task's changed paths: <line>` and the lead gets one event a day to start one fix task. No automatic rerun.
- Where: scenarios run on this machine; the checks of one run run at once. With disk under what the task needs ("Free disk") after cleanup a run is refused (`not run, disk space is low: ...`), as a check is; a refused background run is tried again at the next result and at the land, and one refused there too does not run: the owner's chat gets `#N landed, but its scenarios did not run: <why>`. There is no CI fallback: the CI scenario jobs were deleted, so the code that sent a run there was dead.

**Shared failure.** A check that fails the same way in two tasks fails on main: `task::failure` keys the command and its cause line (the last `FAIL`/`AssertionError` line, else the last `error` line, digits normalized; timeouts and full disks give none) and compares it with the project's other tasks of the last 24 h. With two or more, the lead gets one event a day that starts no turn, `checks fail the same way in #a, #b, likely on main: ...`, and the worker's answer says they are not its to fix.

**Known failure.** When every failing check of a `check-run` is known (a key other tasks show), the worker gets one short turn instead: do not run it again, name it in the result and return again. When every one is outside the change on a clean unchanged tree, a `done` result gets the host's `failed outside the task's changed paths` evidence and no turn; the `ready` event lists it.

**Profiles.** A worker's loop after an edit is the language's cheap check and the tests of the parts it touched; the host runs the full build and all the checks once, after its result. Measured: [check-first](design/check-first.md). A profile is data, `tasks.profiles.<name>`, and a new language is a new profile, never new code. Wsx ships `rust` (`wsx-core` `task/profiles.yml`); a project's entry of the same name changes it field by field (`env` by variable), and `detect: []` turns it off. `output` lists the folders its build leaves in a copy from the root (`rust`: `target`); the host removes them after the last check ("Build output"), a name that is absolute, holds `..` or is the root is ignored, and a profile with no `output` leaves nothing to remove.

| Field | Meaning |
|---|---|
| `detect` | Globs over the tree's tracked paths: `Cargo.toml` is the root's, `**/go.mod` any folder's. Every project whose tree matches has the profile, with no edit to the project. |
| `env` | Set for the worker's commands and the checks, under `tasks.env` (`profile::task_env`, kept in the record's `env` when the task is made). |
| `quick` | The check after each edit (`rust`: `CARGO_INCREMENTAL=1 cargo check --workspace --all-targets --locked`: incremental for the check only, see check-first). |
| `scoped` | The tests of the touched parts, with `{units}` (`rust`: `cargo nextest run --locked {units}`). |
| `unit` | `marker` is the file that makes a folder a part; `name` the key in it that names the part (`name = "x"`, `name: x`, `module x`); `arg` what the part adds to `{units}`: `{name}`, and `{dir}` (`.`, `./sub/dir`). `rust`: `-p {name}`. A path belongs to the nearest folder above it with the marker; one under none, or whose marker has no name, belongs to no part. |

The worker's start block lists each detected profile's `quick` and says to test what it touched with `wsx task scoped`: the host answers (the worker's role grants it with `result`) with the `scoped` line over the paths that differ from the task's base in its working tree, committed, changed or new, or `no touched part has tests to run with `scoped``. A part's dependents are not tested by it: the host's checks are.

**Free disk.** Before an agent turn and before checks the host needs `tasks.minFreeGb` (default 5; see Config "Build output") plus the build its copy will still write free on the copy's volume (0 turns the check off). The build is measured: a copy holds the bytes of its `target/` files written since it was made (a clone keeps its source's times, so what it was born with does not count); the expected build is the median of the project's copies that hold one, else the last measured, kept in `tasks/<project>/build-mb`; the copy adds the expected build less what it holds. Under that the host first takes the build folders of the project's idle copies (`tasks.reclaimBelowGb`, default 15, is the goal), then the task waits on `disk` (`4.0 GB free of the 5 GB a task needs (3 GB minimum + 2.0 GB for its build: a built copy holds 2.0 GB, this one 0.0 GB)`, log `disk_wait`), looks every 30 s and then runs the turn or checks, with no retry spent; messages meanwhile join the waiting turn. Tasks resume one at a time through the disk queue (`tasks/disk-slot/`), oldest first, each holding it at most 60 s; one behind reads `queued for disk behind <project> t<id>`. A check that says `No space left on device` waits and reruns, and so does a worker that returns `blocked` while the disk is low.

**Report.** `evidence` (`{check, proof}`) is for what a command, test or capture shows, `look` only for how it looks or feels. `report.md` holds only what git says of the revision: Changes (commits, diffstat, removed or changed `assert` lines, uncommitted files). The report every reader sees (`report::compose`: the web sheet, the review job, the pull request, `wsx task show --json` as `report_text`) is built when asked: the state from the record, Summary, Evidence and Left open from `result.json` and the log, Changes from the file, so it cannot be older than its sources.

## Looks

Showing the owner how something looks is a plain message of the task in its thread, in free words that fit the moment: "it will change like this", "I'll change it like this", or, once built, "it's changed; it should look like this now, check it". There is no item, no list and no Pass or Fail: the owner answers in words and the lead acts on them.

- A worker result has `look: {say, pictures}` (`task::Look`): `say` the words, `pictures` the paths of images or short videos in the working copy, written under `.work/look/` (wsx adds `/.work/` to the repository's `info/exclude` when it makes a copy, so they are never changes). Any step's result may carry one, a plan step's before the screen is built included. Empty `pictures` posts nothing. With several pictures the worker writes one short paragraph for each and puts a marker `![](<file name>)` on its own line right after it (`worker_instructions`, the one prompt of every adapter: Claude, Codex, Pi). The marker names the picture by the path the worker gave or its file name.
- When the result settles the host keeps each picture inside the copy in the task's folder (PNG, JPEG, WebP up to 2 MiB; MP4 with first box `ftyp` up to 25 MiB; iPhone videos need `-movflags +faststart`) as `captures/l<unix_ms>-<k>.<ext>` (`pictures::load`, `pictures::save`; other files are dropped with a line) and posts one events message to the chat that owns the task, with a `short` that holds the `task`, the words and the kept names (`Short::look`). It starts no turn of the lead. A result that repeats the last look (the same words and the same picture bytes, `pictures::signature`) posts nothing; a new picture written over the same path is a new look.
- Where each picture sits is stored when the look is written: `pictures::parts` turns the words and the kept names into ordered `Short::parts` (`Text` and `Picture`), a marker putting its picture after the words before it, a marker that names no picture staying as words, and a picture no marker names going last (a look without markers is its words, then its pictures). `Short::text` is the words alone and `pictures` the names in order; a look stored before parts has no `parts` and is drawn as its words then its pictures. The chat draws it as one message of `#<n>` in the task's thread (`ChatRow::parts`, `ChatRow::pictures`): the web draws each part in order in one gallery, and serves a picture at `api/tasks/<project>/t/<n>/pictures/<file>`; the TUI lists the file path right after its paragraph (`task_chat::with_picture_paths`). The media archive lists the pictures as `capture` items.
- **Your turn.** The newest look of a task is unanswered, meaning the owner has not written in the task's topic (or quoted the task) since it, while the task is open. A lead's reply after it does not end the wait. Only the tail of each chat's log is read, so a look older than that window stops being the owner's turn (`thread::waiting_looks`, read in `needs::Attention` as an ask of kind `look`; nothing is stored). The owner writing in the thread, the task landing or closing, or a newer look ends it. The owner's words reach the lead like any other message. A look holds no land, deploy or release.
- **A look's pictures are never committed.** wsx keeps them in `captures/`; a second copy in git only grows history. wsx recognizes them by their bytes, not their name, path or type: a land (the owner's too) is refused while any commit of the branch since it left the default branch adds a file with the bytes of one of the task's `captures/` files, under any name, even one a later commit deletes (`copy::sent_pictures_added`, git's blob ids). The refusal names the files and asks to remove them (a look's pictures go in `.work/look/`, which git ignores) and rewrite the branch. The same check runs first in the worker's checks and fails them with that list. Any other image or video (an icon, a fixture, a screenshot of the product) lands with no setting. The worker's instructions say the same: never commit a look picture, a real asset of the project may be committed. A capture the budget sweep removed (`captureBudgetMb`) is no longer recognized.
- Pictures stay until the project's pictures exceed `tasks.captureBudgetMb` (default 1024, 1..=1048576). The repo service checks at start and hourly, removing the files of the oldest ended tasks first (`pictures::prune`); an open task's are never removed.
- `checks.jsonl`, `wsx project check` and `--owner-said` on an item are gone: nothing reads an old list. A log from before looks keeps its old To check lines as text, and a quote of an old item.

## Media

The media archive (`wsx_core::task::media`) lists what was captured or posted, newest first, 24 per page (`before`, `<unix_ms>:<id>`), filtered by `kind` (`image`, `video`) and `task` (captures only). A gone item stays marked "Removed" or "Expired".

| Source | What | Date | Gone when |
|---|---|---|---|
| `capture` | a picture of a task's look, with its task and the look's words | the look's | the budget removed it |
| `file` | a picture or video `files/<path>` that a lead, chat or peer message links (paths off the checkout excluded; `task/<n>/<path>` shows only in chat, not archived) | the message's | not in the main checkout |
| `upload` | a file an owner message attached (`[attached files]`) | the message's | not in the web's media store (the TUI lists none) |

## By hand

The owner can take a build over, with the worker's context.

1. `wsx task hand <n>` (web *Take over*) is refused for a chat's agent, and while the task is `checking`, `landed`, `closed` or already by hand. The host stops a running turn, drops queued messages, logs `hand{by: owner, dropped}` and waits on `hand`.
2. The owner works in the task's own copy on `wsx/t<n>`. `hand` opens one wsxd session `task-<n>-hand` there running `claude --resume <agent_session> --fork-session --system-prompt-snapshot off` (or the login shell with no conversation yet), so the worker's transcript stays as it was and the owner gets Claude's own prompt and settings. `hand --json` gives `session` and `context` (copy, branch, HEAD, short `git status`, report and result paths); `show --json` gives it as `hand`.
3. While waiting on `hand`, `add`, `land` and `check-run` are refused, nothing starts a turn or checks, and nothing lands. `close` keeps its rules.
4. `wsx task hand <n> --back` (*Hand back*) refuses with uncommitted tracked changes. A chat's agent may run it only with `--owner-said <id>`, the owner's message of its turn that asks for it (`owner::check_owner_said`, as `project commit`). Otherwise it logs `handback{by: owner, commits}`, writes a `done` result keeping the worker's memo, runs checks on the next revision (a failure is not sent back to the worker), and closes `task-<n>-hand`.

## Landing

`wsx task land <n>` asks the host to:

1. refuse unless the task is `ready` (a task by hand names `hand <n> --back`);
2. refuse uncommitted tracked changes;
3. when the branch contains the default tip and HEAD has the ready revision's tree, keep its results and go to 4; when HEAD moved past it, check it as a new revision; otherwise rebase:
   - a conflict aborts, logs `conflict{onto, paths}` and starts a worker turn that rebases and resolves; checks make it `ready` and under auto land it lands again, without a second review;
   - a clean rebase with the current revision's tree and unchanged checks keeps its results and fast-forwards;
   - any other clean rebase reruns the checks as a new revision, then returns to 3 (a moved default is rebased again). A failure logs `land_stopped`;
4. fast-forward the default branch (`git merge --ff-only`, refused only when that checkout has changed or new files the land also changes; `git update-ref` with an old-tip guard when no checkout has it). wsx never stashes or commits the owner's files. An `index.lock` older than 5 minutes that no process holds is removed (`lock_cleared`) and the merge retried once; otherwise the land names the lock, age and holder;
5. log `landed{commit}`, set `landed`. A landed or closed task refuses `add`. The land closes the task ("Close"): a process still running in its copy keeps the folder until it ends, and the land stands.

**Adds are new work.** An add that waits for the worker (queued while a turn or the land checks run) is never dropped by a land. When the land checks end with an add waiting, the task does not land: the add is the worker's next turn, and the task goes through ready, review and land again after it. `wsx task land` (also `--owner-said`) is refused while an add waits (`an add waits for the worker`). Every land (auto land after review, after land checks, a child into its parent) goes through `land` or `AfterRebase::Land`, which hold this rule.

**Auto land** (`tasks.land.auto`, default `true`): a ready task with at least one check, not held and not waiting for another goes to its review job, which lands it. Only a landing's own revision lands at once (after a resolved conflict). A stopped landing (dirty main checkout, uncommitted work) logs `land_stopped` and leaves it `ready` waiting on `land_stopped`, the owner's need; the next move out of `ready` ends it. With no checks, or `auto: false`, a task waits for a land by hand.

**Contracts** (`tasks.contracts`, globs): files holding decided behavior. A line removed or changed in one (or a binary change) is a changed contract; only added lines make it stricter (`copy::contract_change`). A changed contract lands only by a land someone asked for: auto land stops with `it changes the contract <files>: the owner lands it with wsx task land <n>`; a chat's `land` raises an approval unless it passes `--owner-said`. After a stricter one lands the main chat gets an event: `#<n> adds to the contract <files> and changes none of its lines`.

**Pull request** (`tasks.land.mode: pr`, default `local`): step 4 pushes `wsx/t<n>` to `origin` (never overwriting a branch without this task's commits), then uses the open PR from `gh pr list --head`, else `gh pr create` with the title and the report (each step gives up after a minute). It logs `pr_opened{url, branch, commit}` and ends `landed`; the default branch does not move, and CI, review and merge are GitHub's. A failure leaves it `ready`. A child lands into its parent as always.

### Review

Code acts on a ready task (`status::under_review`; `host.rs` `start_review`, also after a restart). Under auto land with checks, for a revision that changed the repository, the host starts one review job:

1. A fresh agent of the lead settings (`tasks.chats.adapter`, `model`, `effort`), role `reviewer`, in the working copy, with copy and git folder read-only (`Boundary::reviewer`); it writes only `<task>/review/`.
2. Its prompt is `task::review_instructions`. When the diff changes what a person reads or clicks (`skills::kinds` of the diff's paths names `ui`: ui, web, views, components, pages, tui, i18n or locales folders, web file types, or a file named `status`, `messages`, `strings`, `labels` or `words`) it holds the **reader's pass** (`READER_PASS`): render the changed words with real current examples (the status of live tasks through the changed code, or the strings the tests produce); each line must say what the thing is and what to do without opening anything, and no internal term (land, open, revision, r3, base) may be its only explanation; a line that fails is a `changes` finding with the line, what a reader would misread and better words. A diff that changes nothing a person reads gets no pass; `tasks.workflow.review` follows the built-in prompt and never replaces it.
3. It gets `wsx task review <n>`'s text (cut at 256 KiB), the report, the round (`Review round 1 of 2`) and the last findings, plus `tasks.workflow.review`. It lands what does what was asked, is proved by checks and has no bug, security hole or dead code; else at most 10 findings (file, line, what, what to do), never style or unasked work.
4. Its answer `{verdict: land|changes, findings}` (structured output or last-text JSON) is acted on and logged `review{revision, round, verdict, findings, agent, usage}`; until then the task stays the review's, and a host that ends first reviews again. Usage part `review`.
   - `land`: the host lands it;
   - `changes`: a worker turn (`trigger: review`) gets the findings; the next ready revision is reviewed again;
   - none (no verdict, error, limit, 20 minutes, or no findings): it stays ready for the owner, status saying why.
5. After 2 rounds of changes since the last prompt, add or steer, the review logs no verdict and leaves it to the owner. A person's message starts a new chain.

A move out of `ready` or a host's end stops the job, and a verdict that is outdated by then is only logged. A task under review whose host does not answer stalls as `its host is down`. The owner can land it any time; chats take no turn for any of this.

**Land notice.** After a land the host tells each open task sharing files with it the commit and files and to `git rebase <commit>` at its next step boundary without a `check-run`. It is an `add` that joins a turn starting anyway and never starts one; ready, checking and failed tasks get none.

**After a land** the host starts, detached (output in `tasks/<project-id>/follow-up.log`, emptied past 4 MiB): `wsx project deploy --if-new --quiet <secs>` when `tasks.deploy.auto` is on and main is ahead of the last deploy, then `wsx task close <n>`, which removes the copy, build and branch. The task stays `landed`; its folder and `refs/wsx/task/<n>/r<k>` stay.

## Hold

The lead holds a task the owner should see before it lands (large, long, costly to undo, or unable to roll back on a live site): `new --hold` or `wsx task hold <n> "<why>"` (one line, at most 240 characters; the web holds and releases too). A held task never lands by itself or gets a review job, the lead lands it only on the owner's word, and a held ready task is the owner's need. `hold <n> --off` releases it to a land by hand.

## After another task

`wsx task after <n> <m> "<what to do then>" --because <kind>` parks a task until another lands (`--off` ends it). The kind is required: `needs` (it builds on #m's change), `files` (it changes the same files, so it lands after it) or `check` (its checks fail on main until #m lands).

It is `after.because` in `task.json` and the `after` event, and shows in `show --json`, the ledger and web (status kind `after`, "Waiting for #m to land"); an older wait without it shows no reason. It is not a hold.

- `new --after <m> --because <kind>` sets the wait at creation. With `needs`, a `--plan` task, or steps without `plan`, no turn starts. With `files` or `check` the steps up to `plan` run at once and the next step waits (`planned; its build waits for #m to land`). On a running task `after` only parks its review and land.
- When #m lands or closes, or `--off`, the host moves the copy onto the default tip and starts the turn with the queued adds and the after text; a failed start keeps the wait, and a task the owner stopped while parked waits for their next add.
- An `add` to a task not yet started is queued; at wait end the first turn gets the prompt, every logged add, then the task context.
- It is refused for a task that is not open, `m` equal to `n`, or `m` that is not an open task of the project; a role acts only on its own tasks. While set, a ready task is not reviewed or auto-landed; an owner hold shows first.
- The repo service looks every 10 s and logs `after_ended{landed}`; for a closed or missing #m nothing is added and the lead gets `wait over`. A ready event ends `; waits for #<m> to land`.
- A wait open over 24 h is a stall, reported once (see Chat host).

## Parent tasks

Long work in steps lands on main once. An open task becomes a parent when a child names it: `wsx task new --into <p>` (not with `--from`); one level only.

- **Create.** `--into` holds p ("parent of #n"), so p lands only on the owner's word. The child starts from p's tip, its `default_branch` is `wsx/t<p>`, `task.json` has `parent: p`, and its boundary denies p's and the default branch's refs.
- **Child land.** Only onto a parent at rest (`ready` or `failed`), else it refuses "parent #p is busy" and p's next event names it. It rebases onto p's tip, fast-forwards in p's copy, and p logs `child_landed` and checks a new revision. No `deploy --if-new`.
- **Unchecked HEAD.** A land whose branch already has the default tip fast-forwards only when HEAD has the ready revision's tree; otherwise checks run first.
- **Close or land of p** is refused while it has open children, also with `--discard`.
- `parent` is in `list --json`, the ledger and the web; a parent row has `children` (open count). `overlaps` leaves out parents and children.

## Where a task goes

Open tasks form a forest: a task sits under the task it waits for (`after`), else its parent. `wsx_core::task::chains` orders it once: bands by who has the ball (`moving`: an agent turn or check running now; `waiting`: includes the owner's needs and queued checks, `queued 12 min`, which share a `place.card`), then the chain with most work, then oldest. The ledger, web and every list draw that order and `flow.place`; no client sorts again.

`wsx_core::task::view::flow` is the one read of where an open task stands, carried as `flow` by the ledger, the web and a task's thread: `held`, `after{task, because}`, `parent`, `into`, `step{name, at, of}`, `children[{id, state}]`, `blocks`, `place{root, under, depth, holds, band, sibling}`, `waits_on` and `phrase`, the words after the status label (hold, wait, step, what a land frees, children counts, `into`), for example `build 2/3 · into #451`.

## Ledger

`wsx chat ledger -p <project>` prints JSON of at most 16 KiB, the lead's source of truth:

- `auto_land`, `for_you` (`needs::Attention::items`: `{chat, kind, rank, task, label}` of needs, approvals, open questions and looks).
- `open`: number, title, state, revision, `parent`, `children`, overlaps, last summary, `checks`, `waiting`, `land_blocked_by`, `usage`, in the order of "Where a task goes".
- `recent`: the last 10 landed or closed tasks with `usage` and `memo` (600 chars); `history` names the older read, `wsx chat search --task <n>`.
- `usage`, `deploys`, `routines` (at most 20), `main` (path, branch, changed files).
- `stray_worktrees`: worktrees that are neither main nor an open task's copy, `{path, branch, dirty, unmerged, missing, sessions}` (at most 20, `stray_worktrees_omitted`); see Stale worktrees.
- `leftovers`: the census of what wsx made that no live owner needs, on this Mac ("Close"); only in `wsx chat ledger`, not in the TUI's ledger or the web's brief.
- `broken`: `{id, path, error}` per `task.json` that does not parse.
- `notes`: facts left out because git did not answer in 10 s.

Past 16 KiB, memos go first, then the least urgent open tasks (`open_omitted`).

## TUI

The mode is the command, as `wsx web` opens the web client. **Keys.** Chat mode is mode-based: Normal, where letters act, and Write (the message line, find, a form field), where every key types; the footer's badge says which (`NORMAL`, `WRITE`). Esc is the one way out, innermost first: Write, the sheet, thread or task beside the chat, the chat list (the sidebar at a wide terminal), Home, quit; `Enter` or `l` goes back in. One cursor: `j`/`k` move over the cards and links, `Enter` opens what is selected. The footer is session mode's form, `(x)word` with the key in the word, the selected card's keys first; modifier keys only edit inside Write, each with a plain path. `crates/wsx/src/keys.rs` holds one table per screen and is the one owner of the keys the handlers read, the footer's hints and the `?` sheet; `docs/design/tui-keys/README.md` has the table per screen, the old keys and the letters. `wsx` opens session mode, the workspace of projects, worktrees and sessions; it has no lead screens. `wsx chat` with no subcommand opens chat mode, the lead mode of the TUI, which has the web's structure (`crates/wsx/src/home.rs`, `ui/home.rs`; the open chat is `chat_view.rs`, `ui/chat_view.rs`, `task_chat.rs`, `ui/task_chat.rs`). Every `wsx chat <subcommand>` stays the CLI. Under the broker an agent's bare `wsx chat` is refused like a bare `wsx` ("the wsx screen does not run for an agent"); `wsx chat --help` prints clap's help. `?` lists the keys (`ui/help.rs`); in the chat only where it types nothing.

**Home** is the web's Home: one row per open chat of every project that is listed (`chats_home::listed`), newest message first, from the ledgers' `chats` (`chats::open_rows`, the rows the web's Home reads; `message` is one of its fields: the newest message's words and thread, `chats_home::row_message`). A chat is one row, under its main project or the first project it runs in. Line 1: the shown name (the project's for its main chat) and, muted and cut first, the projects a chat that is not a main chat runs in, what waits for you in words (`2 for you`, nothing for none; the working lead's spinner beside its name, never on the second line) and the time since its newest message; the name is in the warning colour while the chat asks. Line 2: its most urgent need in words, else the changes not applied, else the goal, else the newest message (who: first line), else "No tasks yet" or "Nothing needs you". The selected chat is one block over both lines. `Enter` opens the chat, at the thread of its newest message when that is in a thread (`message.thread`, as the web's row); `n` the New chat form in the row's project; `c` closes the chat (`y` confirms); `d` dismisses the row (`chats_home::dismiss`); `g` puts the chat in a folder (a one-line form; `chats_home::set_folder`) and `e` renames it and its agent (a line each, `Tab` between; a main chat the agent alone; a name left as it reads is not saved; `chats::rename`); an empty line clears; `u` the usage of every project (Claude's limit state, the spend today and over 7 days with the chats' share, the days; `u` again flips cost and tokens, `a` counts one agent); `Esc` or `q` ends `wsx chat` (`Esc` on Activity or Routines is Home). Chats in a folder are listed under its heading as the web lists them (`chats_home::sections`, no folder last); `h` or `←` folds the row's folder to the heading with its count and marks, `l`, `→` or `Enter` opens it, `Space` or a click on the heading does either. What is folded is not kept after `wsx chat` ends.


**Chat.** `Enter` on a row opens it over the screen it came from; `Esc` goes back to it (with a task drawn beside the chat, it closes that first), keeping the unsent line. A task is one thread: `t` lists the chat's threads, two lines each (line 1: a mark glyph in its state's colour, its first words and how long ago; line 2: a short word in the mark's colour, `Your turn`, `Working`, `Waiting`, `Done`, or a task's own word `In progress`, `Stopped`, `Live`, `Closed`, then who said what last in it, the lead not named), the chat ends in `<lead> is replying in <thread>` while the lead answers threads alone (a link), and a `#n` link shows the task beside the chat (below).

**Deploy note and message line.** A deploy's end note is one line: its `#n` open those tasks' threads and its time opens the Deploy sheet (the tasks put live, a failed run's output, the commits `since..commit`) in the file view; `Esc` closes it. A running deploy or release is a line over the message line, and the log ends with the lead's working line (`thread::reading`) while its turn holds a message of the place shown. The message line edits as a text box: `⌥⏎`, `⇧⏎` or `^j` a new line; Home/End and `^a`/`^e` the line's ends; `⌥←`/`⌥→` words; `^w`/`⌥⌫`, `^u`, `^k` delete; a paste keeps its lines. Up on the first line of the text (or in an empty box) shows the owner's previous message of this log, Down goes forward and back to the draft that was typed; elsewhere Up and Down move between the lines of the text. The web's composer has no prompt history (a web gap).

**Task.** `Enter` on a `#N` link shows the task beside the chat (from 120 columns of the pane, what the sidebar leaves; narrower it fills the pane; `j`/`k` scroll, `Esc` closes it, `h` gives the chat the keys with the task still drawn): State (with the agent, muted), a landed task's Changed, Proof and Left open, Waits on, Goes (only for a parent or a workflow step), Checks, Result, Next and Chain, then Details (usage with keep-warm pings, each check, a closed task's memo). It offers the web's owner actions by one rule (`wsx_core::task::view::owner_actions`): `L` lands (not while an approval of the task is pending; a task that changed nothing `c` closes), also from the thread of a task that waits to land, `r` answers (the chat's message line gets `#<n> `), `H` takes over or hands back, `s` opens its shell. Land and hand ask `(y)es (n)o` first. Each runs `wsx task land|close|hand <n> [--back]` as the owner (`owner::run_as_owner`) off the UI thread; a refusal keeps the task as it was. The footer names a key only while it applies.

Each project's ledger is read again when a store file changed (`store::watched_files`, checked every `refresh.chats_ms` off the UI thread); a failed read keeps the last rows and says why. A chat's lead shows working or not running from its host's status; a status that comes late changes neither.

**Other keys.**

| Key | Does |
|---|---|
| `m` | media list ([Media](#media)): `f` kind, `F` task, `Enter` details, `Enter` on the last line `Load more` reads the next page (the TUI draws no pixels) |
| `s` | a shell: the project's one `shell` session in the main checkout (`ops::project_shell`, the web's too; its id in `<state>/shells/`), or on a task a free session of its working copy, else a new one (`action_task_shell`). The worker keeps running. The shell's exit comes back to the chat |
| `w`, `i`, `Enter` | write; `Enter` sends as `wsx chat say` (starting the lead), `⌥Enter`, `⇧Enter`, `^j` or a line ending in `\` then `Enter` is a new line, `↑`/`↓` walk the earlier messages. An unsent line stays per chat while `wsx chat` runs; a failed send comes back to it |
| paste | into the message line: text. A text over 2000 characters or 30 lines (the web's rule), and a paste that is only the paths of pictures, PDFs, sound or video (a file dropped on the terminal), are attached instead: kept in the web site's media store ([web-client.md](web-client.md) "Media"; `[chat] site` names the site where there are several), shown on a row above the line, dropped by `⌫` at the line's start, and sent as the web's `[attached files]` block, which a message shows as the files' names. Without a store the paste stays text and the status line says why |
| `f`, `/` | find, case-insensitive, over the whole chat (`Window::Find`); `Enter` keeps it and its matches are the cursor's stops (`j` newer, `k` older), `Esc` clears |
| `j` `k` | the cursor: the next card or link toward newer or older, else a line; `Enter`, `l` opens what is selected (a task's card its thread with the ask and its looks, a link, a `#n`, a thread bar) |
| `1`-`6` in a task's thread | send that choice of its ask |
| `a` `d` | the selected approval: approve, deny (`(y)es (n)o` first); on a private chat's changes `a` applies and `D` drops |
| `r` `d` | an open question: reply in its thread (opens it, message line focused), or dismiss it |
| `PgUp` `PgDn` `Home` `End` `G` | scroll; oldest loaded, newest |
| mouse | the wheel scrolls the region under the pointer (Home, the sidebar, the messages also while the message line has the keys, the task beside the chat, help); a click selects the row, gives the keys to the region, opens a link as `Enter` does and a Home row's chat. One map of the last frame's areas (`chat_areas::Areas::at`) serves every screen |

**Activity** (`Tab` from Home) is the web's: the newest line of each place of every listed chat (wsx-core `feed::read`, off the UI thread and only while it shows; 50 at most), two lines each: the chat and the place, a dot ahead of an unread one and the time; who said what. `Enter` opens the chat at that place. A thread card under a reply (`> link`, below) is a line `▎ #<n> · <title>` that `Enter` opens.

**Sidebar and markdown.** From `chat.wide_columns` columns (global file `[chat]`, default 110) Home's list is a sidebar of fixed width with its own border: the chats only, every project's open chats newest first as Home lists them, no project heading; the selected row's chat shows beside it, live, and follows `j`/`k`; a chat New chat just made shows there at once and its row is selected when it is listed. Narrower is the one-screen flow. A message is drawn by chat mode's one markdown renderer (`ui/chat_markdown.rs`, pulldown-cmark): links show their words (styled as links, not their address), bold, italic, strikethrough, inline and fenced code, headings, lists, quotes, rules and GFM tables (`ui/chat_table.rs` lays the columns out; a table right under a list item's line is one, as on the web, [web-client-chat.md](web-client-chat.md) "Markdown"); find and the cursor (`j`/`k`) work on the drawn text. A skill word is in the accent, in a message and the message line as it is typed, by the web's rule ([web-client-tasks.md](web-client-tasks.md) "Project screen"; `ui/chat_markdown.rs` `mentions`). A web link (`https:`, `http:`, `mailto:`) opens nothing through wsx: `Enter` or a click shows its address on the status line, and a terminal that reads OSC 8 (iTerm2, WezTerm, kitty, Ghostty, foot, VS Code, Windows Terminal, VTE 0.50+; not through tmux) opens it from the words (`hyperlink.rs` writes the visible links again inside the escape after each frame). An image (`![alt](files/<path>)`, `![alt](task/<n>/<path>)`) is a link whose words are its path: `Enter` or a click open the file in the system viewer (`open_file.rs`; `open` or `xdg-open`), as `o` does on a media item. Both open only a picture, PDF, sound or video file, by its name and its first bytes; any other file is refused on the status line. A chat whose lead works has session mode's spinner before its line on Home and first on the chat's status line; it turns on the TUI's animation clock (`refresh.animation_ms`) while such a row or chat shows. Whether it works is the chat host's status, the call the chat itself reads; Home asks every listed chat's host at once, apart from the ledger reads, so a host that does not answer delays neither. The message line, the find and the New chat form wrap at the width up to `chat.composer_lines` lines (default 5). A long chat lays out the newest rows, the view and `chat.window_margin` rows more (default 40), keeps each row's lines, and lays out older rows as it is scrolled to. Scrolling up at the top of what is loaded pages older entries in from the log (`chat.page_entries` of them a page, default 40; `Window::Around` the oldest loaded message, "Log window"), back to the first the log keeps; the lines in view stay, and a find or a jump to a quote reads its own window again. In the message line a word that starts with `#`, `@` or `/` lists the project's tasks, the other listed chats (each with its agent's name) or the owner's skills above it, as the web's composer does (`mentions.rs`): `↑` `↓` choose, `Enter`, `Tab` or a click types it, `Esc` shuts the list. `Tab` from Activity shows Routines: every project's routines in words, `r` runs one now, Space turns it on or off, through wsxd's scheduler.

**Chat.** The rows are `wsx_core::task::chat::chat_rows`, the web's ("Chat host", the row rule), over `chat_window` ("Log window"). The items that wait are cards in the chat, as on the web, with no strip under it and no fold: a task that asks is its own row, the lead's reply that asks is its row, an approval is the reply it was asked under (the selected card's rows are lit across the width); an item with no row in the chat (an approval or a question whose reply is not in the rows) is a line or three after the last row (`ui::task_chat::card_lines`). `j`/`k` move the cursor to the next card or link and show it; the keys below act on the lit card. A reply that asks has an accent bar until answered; a post of wsx (a reply marked `post`) a secondary bar. Markdown tables draw as aligned columns, narrowing to one record per row (`ui/chat_table.rs`); a `mermaid` block that fits draws as a Unicode diagram with its source behind a link, else only the link (`ui/diagram.rs`, on a worker thread). The status line asks the chat host every second.

**Links.** `[text](session/<id>)` enters the session; `[text](files/<path>)` (an image too) shows the file of the main checkout (at most 256 KiB, no binary, nothing under `.git` or outside the project); `#N` shows the task beside the chat (from 120 columns of the pane; narrower it fills the pane), with the detail's actions; `[text](https://…)` shows its address on the status line; `[text](task/<n>/<path>)` shows its words, then the address. A quote line (`> <line>`) is link 0 of its message: with an id ("A quote" under "Chat host") it jumps to that message, reading the log around it (`Window::Around`) when needed, `Esc` back to the newest; without one it jumps to the newest message above with that first line.

**Routines** are in the Workspace tree: the preview and detail show `Last:` and the run's stdout and stderr paths.

**Workspace tree marks.** A project's name is in the accent while any of its open chats has an open question (`chat::asking`). After it: `…N` tasks at work and approved actions waiting for a landing, `!N` waiting, failed and ready tasks and pending approvals, `◈N` enabled routines (warning or error color after such a run). The counts are `task::needs::Attention::total`, the sum of the chat pills the web's Home and the ledger read, read every 2 s and again only when `store::stamp` or `land.auto` changed. `n`/`N` stop at sessions and projects that need attention (a blocked session first under `blocked_first`); the tree is not reordered by need. The Terminal prefix `n`/`N` visits sessions only.

## Log window

Every reader of a chat log reads it from its end (`ChatDir::read_back`, `wsx-core` `task/store.rs`): 256 KiB, then four times as much until it has what it needs, or the newest two files whole (at most 16 MiB). A task's `log.jsonl` uses the same reader (`TaskDir::last_entry`). What a chat shows is `task::chat::read_chat` with its `Window`, the one rule for the web's chat route, the TUI and `wsx chat read`:

| Window | Shows | Reads back to |
|---|---|---|
| `Tail` | the newest 200 entries | 200 shown entries |
| `After(id)` | the newest 200 after message `id` | an entry at or before `id` (ids grow) |
| `Find(words)` | from the oldest entry whose row shows the words (name, tag, quote, text; case-insensitive) to the end; `Tail` when none does | the start |
| `Around(id, before)` | 200 entries from the `before` before message `id` (40 for web `?around=<id>` and `wsx chat read --around <id>`; `chat.page_entries` for the TUI's older pages), back to a message or reply; `Tail` when `id` is not in the log | over every rolled file (`ChatDir::read_around`; the others read the newest two) |
| `Threads(roots)` | the `Tail`'s entries and, of every older part of the log, each entry with a place (`thread`), each thread's root, the thread reads and moves, and the messages `roots` name (the roots of the tasks that belong to a thread); the web's and the TUI's Threads list and its topics are made from it, so a thread older than the newest 200 entries is listed | the `Tail`'s, then `task::chat_older`: every file once for each process, later reads only what was appended (a full parse of a log of 6 MB took 0.5 s, the `Tail` 16 ms) |

Each also reads back 7 days for the open questions ("Questions"). A quoted entry older than the window is read back to over every rolled file. Finding an old message across projects is `wsx chat search` ("Search").

## Search

`wsx chat search <words> [-p <project> | --all] [--task n] [--limit n] [--reindex] [--json]` finds an earlier message, decision or step of a task's story, so a chat in a new conversation (and the owner) finds an old decision and quotes it by id. It is the built-in index of the `memory` contract (`wsx_core::memory::index`; [memory.md](memory.md) "Search backend" says how it differs from `wsx memory search`: transcripts only, raw BM25, `--task` before ranking). A JSON hit has the fields of a memory hit beside `project`, `chat`, `id`, `task`, `unix_ms`, `by`, `line`, `reference`, `quote`, `outcome`. An owner message also gets the project's top 5 `rule` and `fact` records ("Notes budget"). The web and the TUI have no search box.

| Searched | Record | Where it comes from |
|---|---|---|
| Messages of the owner and other chats | `message` | the lead log and each chat's log |
| Replies that say something | `reply` | the same logs; events, recaps, quiet posts and `-` are left out |
| A task's title and prompt | `task` | `task.json`, the first prompt in its `log.jsonl` |
| A task's latest result: summary, memo, decisions, left open | `result` | `result.json` |
| A task's story: start, each add, every turn's result summary, revisions, checks, stops, landing, close | `history` | its `log.jsonl` (`task::history::line`) |
| Decisions and memo lines | `decision`, `memo` | `notes/decisions.md`, `notes/context.md`, as they are now |

Tool steps and agent commands are not indexed. A record keeps 4 KiB of text (`history` 1 KiB).

A hit's `line` is at most 160 characters; `reference` is `<project>:<id>`, `<project>:<chat>:<id>`, `<project>#<task>` or `<project>:notes/<file>`. A message of the searching project's chat has `quote` (`> message <id>`); another project's message cannot be quoted by id. A hit naming a task has `outcome`, read at search time (`landed 11-07 cd67238e1f90`, `closed: discarded`, `ready r2`). A chat reads other projects with `--all` only. Ranking is BM25 (k1 1.2, b 0.75) over lower-case words; a run of Han, Kana or Hangul is cut into neighbouring pairs; equal scores go to the newer.

Each project keeps a digest, `tasks/<project-id>/search.jsonl`, brought up to date by the search itself under `search.lock`: logs are read back only to the newest id held, a result again when `result.json` is newer, a task log from the end of the newest `history` line held. Hosts write nothing for it. A bad line is skipped; `--reindex` rebuilds from the logs (the newest rolled file and the current one) and tasks that exist. An unregistered project is not searched by `--all`.

`wsx chat search --task <n>` with no words reads one task's story from its log, open or closed: `<date> <hh:mm> <label> <first line>` (UTC; labels `start`, `prompt`, `add`, `steer`, `result`, `revision`, `checks`, `stopped`, `landed`, `closed`; a run of progress is one `steps` line), the last `--limit` (40), saying how many are left out. JSON: `{task, title, state, outcome, skipped, entries: [{unix_ms, label, text}]}`. The web sheet's History uses the same builder (`task::history::timeline`). The ledger keeps no history; its `history` field names this read.

## Chat host

```sh
wsx chat lead -p <project> --json             # start the main chat's host, or report the running one
wsx chat say -p <project> "<text>" --json        # or `-` or --prompt-file; returns {id} at once
wsx chat read -p <project> [--after <id> | --around <id>] --json # messages, replies, rotations; asks
wsx chat search -p <project> [--all] <words> --json # ranked earlier messages, decisions, history ("Search")
wsx chat search -p <project> --task <n> --json   # one task's dated history ("Search")
wsx chat dismiss -p <project> <reply id> --json  # the owner's: an open question asks no more
```

A chat of a project runs as hidden `wsx task chat-host <chat>` in a wsxd session `task-<chat>` in the main checkout (no working copy; once the host left, the cleanup pass closes the exited session, "Close"); `say` and every event the repo service sends (see Chats) start it when it is not running. The web client shows chats and tasks: [web-client-tasks.md](web-client-tasks.md).

**Agent.** `tasks.chats` sets `model` (default `opus`), `eventModel` (default `off`) and `rotateTokens` (default 400000 on Claude, 150000 on any other adapter; `chats_rotate_limit`). It loads project and local settings only (so the MCP tools those allow), uses every tool without a prompt inside the lead boundary ("Permissions"), and sets `GIT_OPTIONAL_LOCKS=0`. It has the owner's skills as every agent does ("Skills"). User settings stay unloaded. Its environment is the worker allowlist plus `WSX_TASK_BROKER`, `WSX_TASK_ACTOR` and `GIT_OPTIONAL_LOCKS=0`; the host puts its own `wsx` first on `PATH` and runs those commands with its own environment. A command whose shell names another wsx (`WSX_HOME` or `WSX_SOCKET`, as `scripts/dev.sh` sets) is refused (exit 2, `broker::other_wsx`): the host would run it on its own wsx, as `scripts/dev.sh stop` once stopped the live wsxd.

- The instructions (`crates/wsx/src/task/instructions.rs`) hold judgment only (root cause first, facts, replying, talk or work, task prompts, review, the owner's word, waits, memory, other projects); what a command does or refuses is left to the command, its refusal and `--help`. They stay at most 5,000 bytes as `instructions()` renders them.
- Gates, not rules: what the lead must not slip on is refused by wsx. `wsx project commit <file>... -m <message> --owner-said <id>` is a chat's one way to commit in the main checkout (the trusted lead also commits its own work with `git commit`, with no gate, as a plain session does, "Lead"), on the owner's yes when a land refuses on the owner's uncommitted changes (the owner may omit `--owner-said`). It refuses unless the default branch is checked out and each file has a change; it commits those files as they are on disk through a private index, runs the light checks of `tasks.checks` (`cargo fmt`, `build`, `check`) on that commit in a scratch copy `<repo>-commit-<pid>`, and moves the branch only when all pass (a failure answers command, exit and output's end). `wsx task why <n>` gives a task's status sentence, `waiting`, `after`, `hold`, whether its host runs, its last message and newest 15 story lines. `wsx task review <n>` gives its prompt, adds and steers, then log, diffstat and diff of `refs/wsx/task/<n>/r<k>` (its branch before one) against the merge base (cut at 256 KiB).
- Log: `chats/<name>/log.jsonl` rolls to `log.<n>.jsonl` past 8 MiB (`log.1.jsonl` oldest; every roll kept uncompressed; whole-log readers and usage totals read the newest roll and the current file). Entries: `message{id, from: owner|events|chat:<n>|chat-reply:<n>, text, short, quote, for_owner}` (`short`: one `{text, task}` per event as the chat shows it, e.g. `#3 done`; `for_owner`: on a chat's answer, the owner messages it comes back for, those of the turn that asked that chat last, with those the answers in that turn came back for (`chat_host::asked_for_owner`, written with the answer, since a view's window may not hold the `sent`); a question of any other turn stores none), `delivered{ids}`, `reply{id, to, text, usage, quiet, asks, post, quote}`, `answered{id}`, `agent` (its commands), `rotated{tokens, reason}`, `stopped` and `limit`. `asks`: the last line ends with a question mark and is no table row or closing fence (`asks_owner`). `quiet`: the turn held only events or only other chats' replies, none with `for_owner` (such a turn also takes the owner's messages, "Messages during a turn"), and the reply is one line of at most 200 characters that does not ask. `post`: posted with no agent turn (`wsx task post`, the digest, session news). `state.json` keeps the conversation, the instructions digest, the next id and what was reported.
- A log written before stored places is rewritten once (`task::chat_migrate`): by a chat host at its start, for its folder and every folder no host runs, and by `wsx web serve` at its start, under the folder's `log.lock`. A running host writes without that lock, so the web server tries its chat again every 5 s until the host has left; until then that chat reads without the lead's earlier replies. The original stays as `<file>.pre-places`, which nothing reads. Every id is kept; the extra entries a split reply becomes take new ids, so ids do not rise along such a log.
- Row rule (one owner, `task::chat::chat_rows`; web and TUI only draw): every reply entry that says something is a bubble, whatever its length. A host's quiet post (`Skipped: <check>`) is a muted line, a pointer a bubble of its quote line alone, and `-` or empty draws nothing unless it carries an approval; no length makes a reply quiet. Other chats' words fold into one row per exchange with a chat, `with <chat>`, `<n> messages`, both directions, that opens to every message in order with its writer and way; another row, or another chat's words, starts a new one. A task's event lines fold into one row, its newest; another line repeating the one before it shows once.
- Places and quotes ([design/chat-places.md](design/chat-places.md)): an entry is in one place, and both are stored when it is written; no reader works one out from words. `thread` is the key of the thread's root row (`message-<id>`, `reply-<id>`; none is the main chat; never a task's). `quote` is a reference (a message or reply by id, or a task's ask row with its line), and the line shown is drawn from what it points at. An owner message is in the thread it was sent from (the say request's `thread`, resolved to the root), else the thread of what it quotes, else the main chat. The lead's words are cut at write time into one reply entry per message answered (`compose::compose_reply`): each has `answers`, its own id and the `thread` of the message it answers, so a question is with the words that ask it, and a Reply on a bubble quotes that bubble. An owner message of the turn that no marker names joins an entry in its place; with none there it gets a pointer entry (`see`: no words, drawn as `Answered in <place>: <line>`), so no answer is only elsewhere (also a chat's message, and also when the turn's words sit under a `> task <n>`: the agent is told to put the words to a message under its own `> message <id>` or `> main`). A turn with no owner message is in the task's thread when a `> task <n>` line says so or all its events name that one task (`Short.task`), else in the main chat. A row in a thread shows only in the thread, also an open ask: its root shows a bar with the thread's state (`thread_state`: your turn, lead working, done; a task's thread follows its task, so it says lead working while the task is in progress, whoever wrote last), its reply count and newest reply, a dot while `unread`, and opens it. A thread whose root is older than the rows read gets a line with the root's words; a read after an id places its rows among the chat's newest and brings the root of each thread they are in (`chat::page`). Home's row, its news and the push name the thread of a reply in one (`in thread: <root>`) and open it, the entry that asks winning over the others of its turn (`thread::news`). `thread_read{key}` (`wsx chat read-thread`) is the one entry stored: the owner opened the thread. `moved{ids,to,said}` (`wsx chat move <id>... --to <thread key|main> --owner-said <id>`, the lead on the owner's word) puts messages and replies in another place: it is appended, the log is never rewritten, and every log read applies it (`chat_host::apply_moves`), so ids, quotes and order stay and no reader works it out. A task's looks, the owner's answers to them and the lead's replies are one row, the task's card, in its topic's thread (`thread::task_cards`: the row's key is `task-<n>`, `thread::card_key`; a row no log entry wrote starts with `#<n> <title>`, `thread::follow_tasks`). A post about a task (a reminder "wsx #N waits on you ...") replaces that task's earlier event line or post, and a run of `pruned:` lines is one row (docs/design/task-threads.md "Volume of the main chat"). Stops, pauses, resumes and new conversations with nothing between them fold into counted lines. An owner message not yet taken while a chat is held shows as waiting.
- Talk or work: no switch, no command. The lead judges from each message whether the owner wants to talk it over or wants work done. Talking, it reads (read-only), answers point by point and starts no task; once told to do them it runs one `wsx task new` or `add` with all of them.
- Questions: each reply that asks is one question, open until answered (`task::chat::open_asks`, the one rule of web, TUI and agent). An owner message quoting it answers it, as one quoting a task's ask row answers the question in that task's thread; one with no quote answers the newest open question of its own place (the thread or the main chat it is written in); one quoting something else answers none. The owner's dismiss (`wsx chat dismiss`, the web's reservoir, the TUI's `d`) writes `answered{id}`, wakes no turn and is refused to an agent. A question expires after 7 days; a reply whose turn made an approval card asks nothing ("Approvals"). Each turn's input ends (before the ledger summary) with `Open questions`, `- <reply id> (<place>): <first line, 120 characters>`.
- One turn at a time. Waiting owner messages go together, each headed with its id, before waiting events.
- Messages during a turn: an owner message goes into the running turn at its next tool call (`ChatRunner::steer_waiting`), is logged `delivered` at once and is in the turn the reply answers. One chat runs one turn at a time (one conversation, one checkout), so threads are not answered in parallel: the lead starts each part of one reply with `> message <id>`, and each part is written as its own entry in that message's thread. After the last tool call, and during an events-only turn or a stand-in's call, it waits for the next turn, as events and other chats' messages do. A steer that still lands late runs a second turn whose reply answers nothing. No quiet window holds a turn back.
- The lead's markers and the turn text: a line that is only `> message <id>` (from the first column, outside a code fence) names the message the words after it answer, `> task <n>` the task a turn of only events speaks of, and `> main` ends either: the words after it are in the main chat (a `> task` part has no other end); all three are read once and dropped, so no stored text holds a quote line. A marker names only an owner's or another chat's message (else it is dropped with a note to the agent). An entry shows its quote when it had a marker, or, unmarked, when it will not sit under what it answers (`chat::quoted_message`). The turn text names each owner message with its place and what it quotes, with that entry's first 300 characters: `Owner (message 12, in thread task-5, replying to reply 9 in the main chat: "…"):`; held messages, open questions, the handover and the stand-in's turn say the same, and `Your last reply: 14 (in thread task-5), 15 (in the main chat).` The owner's *Reply* (web, [web-client-chat.md](web-client-chat.md)) and `r` on an item (TUI) send `quote` in the say request (`Quote`), never words; only a bubble can be quoted. A reply's quote closes no question. `scripts/usage-report.py` and `scripts/retrospect.py` read a turn's entries as one and count quotes.
- Which events wake a turn: a task's events start none (`Short::task`), nor does a check failure shared by tasks (it goes to the main chat), except that a task that cannot go on by itself starts the owning chat's turn (the main chat's for a closed chat), every time (`status::wakes_its_chat`): a worker stopped on a need (`blocked`, which a done result with a `question` becomes), a plan, an `orphan`, an interrupted turn, a `failed` task and, under auto land, a `ready` one with nothing to land. The chat answers with `add` when the goal and the owner's words decide it, else asks or closes; from the stop after `status::CHAT_ANSWERS` (2) the event says to ask the owner or close it, and add no more. A stop someone asked for, a wait for another task and an owner's own task wake nobody. Adds dropped at a land start the owning chat's turn. An approval decision, an approved run's end, a failed deploy, a release and a routine's end start one; a successful auto deploy and a closed chat do not. Other events are logged and shown at once and go with the next turn under `Events`, after any owner messages ("Answer message <id> first."). A restarted host reads `wakes` from the logged short.
- A failed turn: the log gets `stopped{reason}` and a `limit` retry time, and the turn retries with the usage limit's backoff; after 3 in a row the next try is a fresh conversation. A failed sign-in (`agent::auth_failed`) is held on the account's record and retried in a new process resuming the same conversation, as soon as the host's own refresh goes through, else after `store::sign_in_retry_ms` (5 minutes); the host never moves to another model ("Agents"). It logs no `limit`, and `stopped` once per hold, only when the sign-in is the owner's: a refresh that fixes it posts nothing. A turn silent past the quiet bound ends like an error. **Alert:** the first failed turn of a hold (a failed sign-in only once it is the owner's), and a turn whose agent process ended, post `turn failed` at level `bad` (pushed) with the reason, retry time and open task counts; retries post nothing more, and a usage limit posts none. A message waiting behind a held turn is listed as `waiting`.
- Events: the repo service checks task records every second. A change of (state, revision) into `ready`, `failed`, `landed`, `closed` or `waiting` (not on `hand`) becomes `#<n> <state> r<k>: <title, 80>; [waits on <on>: <status sentence>; ]checks <p> of <t> passed; [check-run <names> passed (recorded by the host); ]worker says (unchecked): <summary, 160>`, plus `; memo: <one line, 600>` and `; <n> to check` on a landing. Deploys and releases become `<kind> of <commit, 12> failed (exit <n>); its output ends:` with 10 lines, or `succeeded after <s> s[: #<n>, #<m> live]` (`made_live`: tasks the previous success of that kind did not hold). Routine runs become `routine <name> succeeded after <s> s` (none when stdout is empty) or its failure with the last 10 lines. Lines are logged as one `events` message after 3 s of quiet with no turn running. A turn gets `since then: #<n> <state> r<k>[ on <wait>], ...` for tasks that moved since their line (`since_then`). `RepoState` keeps what was reported.
- Stalls: every 10 s the repo service looks at each open task (`crates/wsx-core/src/task/stall.rs`) and reports `#<n> stalled r<k>: <title>; <state> for <how long>; <evidence>`. A stall seen only in the present must persist 60 s (`WSX_TEST_STALL_GRACE_SECS`, `WSX_TEST_STALL_SWEEP_SECS`: test only).

  | Stall | When |
  |---|---|
  | its cause is gone | waits on `disk` with what it needs free ("Free disk"), or on `limit` past `until_ms`, and is not queued |
  | its queue does not move | queued behind a task (of any project) that is not working or checking, whose host does not answer, or that is silent |
  | silent | working or checking with no wait and its turn record (`turn.json`, "Agents") open past its deadline: a host that did not end its own turn; reported once per `output_ms` |
  | its host is down | working, checking, waiting on `disk`, `limit` or `check_run`, or under review, and its host does not answer `status` |
  | waits for another task | `after` still open after 24 h |

  A stall has a marker, kept in `stalls` per task, so it is reported once, also across restarts; progress or a new wait makes a new one. It starts no turn. A task under review is no stall.
- Owner reminders: an owner wait (`task::stall::owner_wait`: ready for the owner, held, stopped after the lead tried, waiting on the owner, a question, a stopped landing, hand) is no stall. The sweep pushes it once after `tasks.ownerReminder.firstHours` (default 4) and every `everyHours` (default 24) after, unless `enabled: false`; the sweep reads the project's config each time (a project that names no `ownerReminder` takes the owner config's, `~/.config/wsx/wsx.config.yml`, which Settings > Notifications writes as one number), so a lead's change takes effect at the next with no restart (after a change one reminder may go out at once or one may be skipped; a config that does not parse counts as the defaults). It is a `post --level warn` titled `waits on you` (no turn; starts the main chat's host if none runs): `<project> #<n> waits on you for <time>: <reason, 160>`, keyed `owner.<n>.<wait start>.<step>` in `post-keys.json`; a failed post is retried.
- Restart: a turn's messages are logged `delivered` before the agent gets them, so a command it runs at once reads the running turn. A restarted host queues logged messages never delivered and those delivered to a turn that got no reply (except ids a limit hold keeps), reports changes not yet reported, and on a failed agent start retries in 30 s. Its first start takes existing tasks as they are.
- Messages from another chat are headed `Chat <name>` (or `Chat <name> replies`), after owner messages and before events.
- Every turn ends with `Ledger summary from wsx (...)`: open tasks by state, approval counts, tasks changed since the last turn (all open ones in a fresh conversation), at most 12 `#<n> <state> r<k>: <title, 60>` lines and the last deploy (`turn_seen`). `wsx chat ledger` is for more.
- Model per turn: a turn of only events or replies runs on `eventModel`, any other on `model`, switched with the stream-json `set_model`, keeping the conversation (default `off`: each switch rewrites the prompt cache).
- Rotation: after a reply whose last model call's context (`usage.context_tokens`) passes `rotateTokens`, the next turn is a fresh conversation (`rotated`). Before a turn, a conversation idle over 60 min with over 150k tokens rotates too.
- Changed instructions: `state.json` keeps their digest; a host with other instructions starts a fresh conversation, except a warm one (reply under 60 min ago, context under 100k), which gets "Your instructions changed" as a message.
- **What the owner's chat shows**: messages, one card for each task that needs the owner, one `with <chat>` talk card for each exchange with another chat (both directions, each message with its way) and a stop. wsx's own upkeep (events messages: state changes, deploys, prunes, check-ins; `rotated`; `limit` and its end; the phone reminder, a `post` that the push watch reads) has no row: the log keeps it, and `wsx chat read` prints it as `(words)` lines for the lead. A usage limit is the header's `paused until <time>` (`chat::paused_until`: the newest `limit` entry's time). The lead's reply to an event of one task is in that task's thread. A lead's question is a task's ask (`status::lead_ask`) only when it answers an event of that task and names it alone; the owner's answer to the task's row (`> #n: ...`) hands the stop back to the lead (`chat::lead_replied` reads nothing before it).
- A fresh conversation opens with the notes (`notes/decisions.md` newest first, then `notes/context.md`; "Notes budget"). After a rotation a handover follows: the last 8 owner messages and replies (600 characters each; a post shows as `Posted:`), the owner's answers to its questions (`chat::answered_asks`, newest 30 within 8 KiB), and unacted routine results, at most two lines per routine.

## Chats

A chat has a name, a goal (one line of what the chat is about now: the first owner message seeds it and the chat's own agent rewrites it when the direction changes), its own log and notes; the project (files, tasks, the owner's rules, the memory store) is shared. A project has several: the first is its main chat unless the owner chooses another, the others are for one area each. A repo has a chat only when someone opens one. A chat starts with only its own context and reaches another's by `wsx chat search` or `say`. `wsx_core::task::policy` is the one table of what a role may run in another project (`-p <other>`). Research is a task with research skills, not a chat.

```sh
wsx chat new <name> [--goal <file>] [--agent <entry>] [--private] [--owner-said <id>] -p <project> --json   # --goal - reads stdin
wsx chat list -p <project> --json          # open and closed chats: shown, title, projects, agent, adapter, model, main, running, busy
wsx chat close <name> [--owner-said <id>] -p <project> --json  # notes and log stay
wsx chat goal <name> [--goal <file>|-] [--owner-said <id>] -p <project> --json  # no --goal shows it; an empty one clears it; a chat's agent sets its own chat's without --owner-said
wsx chat main <name> [--owner-said <id>] -p <project> --json   # choose the repo's main chat
wsx chat rename <name> [<title>] [--lead <agent>] -p <project> --json  # the owner's names; "" clears one
wsx chat say --to <name> "<text>" -p <project> --json
wsx chat read [--chat <name>] -p <project> --json
```

- Store: a chat belongs to the machine; `tasks/chats/<name>/` holds `log.jsonl`, `state.json`, `notes/`, `skills-plugin/`, optional `goal.md` (at most 8 KiB, in the instructions' preamble as "This chat's goal"; a changed goal restarts the agent at the next turn), `chat.json` (`{agent?, repos, title?, lead?, owner_lead?}`; `repos[0]` runs its host; `title` at most 40 characters; `lead` is the name of the chat's agent, one word of a list of 128 picked at random when the chat is made or, for a chat from before, first read, under a lock on `tasks/chats/names.lock`, so it is none of the names, ids and titles of the open chats of the machine; it stays across the agent's restarts and rotations, is in its instructions ("Your name is ...": it signs what it sends to another chat) and is shown as `Juniper (lead)` wherever the agent speaks, never in place of the chat's own name; with every word taken a number follows, `Otter 2`; `owner_lead` is the name the owner gave in its place (`wsx chat rename --lead`, the web's rename sheet: one line of at most 24 characters, may repeat, for the main chat too; empty goes back to the word, and a running agent starts again with a new name at its next turn)), and `closed`. `tasks/<project-id>/home.json` (`{chat}`) names the main chat, which gets what no chat owns: routine results, the owner's tasks, hand-backs and another project's `say -p`; with none or a closed one the first three go to nobody and such a `say` is refused with an error that names `wsx chat main`. Web route `#/c/<name>`. A name is a lowercase letter then lowercase letters, digits or `-`, at most 24; `manager` is refused. `chat new` of a closed name reopens it with its notes.
- Projects: a task an agent starts in another project (`new -p <other>`) adds that project to the chat's `repos` (`chats::join`), so it lists the chat, may hold its rules, and the task's events come back.
- Agent: `--agent` names an `[[agents]]` entry with adapter and model (checked at open), used in place of `tasks.chats.adapter`/`model`/`eventModel`. A name the config no longer holds runs the lead's agent. `chats::runs_on` is what views show.
- Chat host: hidden `wsx task chat-host <chat>` in session `task-<name>`. It only talks: it starts when a message or event comes and leaves 20 s after the last turn with an empty queue; a start first closes every dead session of its label. A start whose host does not answer takes the lock beside the host's socket (`<socket>.lock`) and checks again; it holds the lock until its host answers, so starts that come at once start one host. Usage-limit stand-in ("Agents") and notes-view checks run in it. Its agent runs as `WSX_TASK_ACTOR=chat:<name>`. No keep-alive pings.
- Repo service: hidden `wsx task repo-host <repo-id>` in session `task-repo-<repo-id>` (so no chat name starts with `repo-`), one per repo, always on, no agent. It does the project duties: events, stalls, approvals, deploys, routines, session news, capture and stale-worktree sweeps and check-ins; state in `repo.json`. It sends each event to the owning chat, else the main chat (none: dropped), starting that host, and saves a change as seen only after the host took the line. `say`, `post`, `checkin` and a deploy's host handoff (`replace::sweep`, which also restarts an unanswering service) start it.
- Idle chats: hourly, a named chat with no message for 7 days and no open task gets one quiet line at the main chat with the close command, at most every 7 days. Nothing is closed.
- Ownership (`chats::owner`): a task made by an open chat (`created_by: "chat:<name>"`) and an approval it asked belong to that chat; everything else to the repo's main chat, or to nobody (still in the ledger, Tasks list and push counts). Looks follow the task. A chat shows only what it owns; the main chat also lists every open task of its repo and has the deploys and routines.
- Move: `wsx task move <n>... --chat <name>` gives open and landed tasks to another open chat (`moved_to`). The owner moves any task; an agent only its own.
- What a chat may do: its agent creates, adds to, lands and closes any task of its repo and asks the owner for approvals. In another project it runs `new|show|list|add|stop|hold|land|close` (not `close --discard`) and `ledger`; the task lives in that project's store, `created_by` the asking chat, whose events return to it. `--owner-said` names a message of its own log.
- Lifecycle on the owner's word: the owner runs `chat new|close|goal|main` directly; an agent only with `--owner-said <id>`, the message of its running turn that asks for it ("Approvals"), except `chat goal` of its own chat, which it runs freely: its instructions say to keep the goal one line of what the chat is about now. The first owner message of a chat with no goal becomes its goal (`owner::fork_goal`, the first line), as a fork's words do; a later message never replaces it, and the running agent does not restart on that goal. A new chat starts from `goal.md` and, while its notes are empty, the main chat's notes. Closing writes one message into the main chat's log (goal, open tasks, last 5 `decisions.md` lines); its tasks become the main chat's. A route that grows deployable code becomes a project with `wsx project add`.
- **Threads and tasks, one model.** A *thread* is a conversation about one topic, rooted at a main-chat message or reply (`message-<id>` / `reply-<id>`; `chat_host::Thread` has no other kind). A *task* is data inside exactly one thread, its **topic** (`TaskRecord::topic`): the thread lists it as a chip (`ChatRow::tasks`, `thread::topics`) and its card (the row `task-<n>`, `thread::card_key`, a row key and never a thread's) is a row of that thread's page; a task is never a thread of its own and never a row of the Threads list. What is said about a task is said in its topic: the lead's `> task <n>` marker, a reply to a task's event and a `> link task <n>` all mean "that task's topic" (`compose::compose_reply`'s `topic_of`).
  - **Where a new task's topic comes from** (`view::topic_of_turn`, the one place, read by `wsx task new`): `--thread <reply-id|message-id>` (the reply's thread root, `view::topic_root`) wins; else the owner messages of the lead's running turn (`delivered` ids since its last reply): all in one thread, that thread (a main-chat message roots its own), and a turn that answers messages in several threads refuses until `--thread` names one; else a turn of only events of one task, that task's topic; else (another chat's message, events of several tasks, or the owner's own `new`) the task has no topic yet, and the lead's reply that announces it roots it: when a turn's replies are written the chat host files each task of its chat with no topic under the first reply that names `#<n>`, else the reply that answers an event of it, else, for a task made in that turn, the first reply (`chat::file_tasks`, `chat::announcing`). `TaskRecord::topic` is `None` only in that gap and for a task no chat owns; every reader of a chat (`needs::TaskThread::topic` is not optional) skips the gap.
  - **Migration** (`chat_topics::migrate_topics`, run by `chat_migrate::sweep` when a host or the web server starts, once for a chat's tasks and idempotent): each task of the chat with no topic gets the one its creating turn names by the same rule over the log up to its `created_unix_ms` (several threads: the newest; an owner message written in a task's thread counts for that task's topic; no owner message: the reply that announces it), written to the record; then every log line that named a task's thread (`"thread":"task-<n>"`, a move's `to`, a link's `about`, a read mark's `key`) names its topic, and the original log is kept beside it as `log.jsonl.pre-topics`. A log read before that finds no entry of a task thread: the host and the web server run it first. Delete `chat_topics.rs` once no log holds `task-<n>` as a place.
- Talk: `wsx chat say [--to <name>] --from-chat [--reply] "<text>"` reaches another chat, or the main chat without `--to`; with `-p <other>`, that project's main chat. The receiver logs `from: "chat:<sender>"`, headed `Chat <sender>`; the sender logs `sent{to, text}`. `--reply` answers once and a reply allows none, so no loop. These go after owner messages and before events.
- Show: `wsx chat read` prints the rows every view shows (`chat::read_for`); its JSON has the log entries, the ids shown as `bubbles`, and the chat's `approvals` ids. The ledger lists open `chats` (`home`, `listed`, `last_unix_ms`).
- TUI *Chats*: newest message first. `Enter` opens; `n` is the *New chat* form (name, agent), which says why a name is refused (`chats::name_problem`); `d` closes after `y`; `x` dismisses. The web's Home and chat menu have the same ([web-client-tasks.md](web-client-tasks.md) "Home", "Chats"); the web offers no close for the main chat.
- Dismiss is not close: it takes the row off (`dismissed`, a time; `+N dismissed` counts them) until a newer message arrives: the owner's, a non-quiet reply, another chat's `say` or waking events (`chats_home::listed`).
- Title: the chat's name (the owner's `title` if set), never the bare project name.
- Folder: the owner (only) puts a chat in one Home folder from the web (`POST api/tasks/<project>/chats/<name>/folder {folder}`): file `folder`, 1 to 24 characters (`chats_home::set_folder`/`folder`), shown as `folder` in the ledger's rows. A folder exists while a chat names it. `chats_home::sections` orders them (folders where their first chat is, unfiled last); the TUI only shows them.
- Flat: a chat has one purpose and no sub-chat.
- Private: `--private` (the New chat sheet's and the TUI form's *Private*), see "Private chats".

### Private chats

A private chat's text never reaches a remote model or a Claude agent through wsx. `private` is a field of `chat.json` (`chats::is_private`), set when the chat is opened and never off (a closed chat opened again is private still). A chat whose agent is not local cannot be private: `chats::create` refuses it, and a chat's host does not start when its agent's model stopped being local (the entry changed or went). Local is one definition, `task::local::is_local`: a Pi model whose provider's `baseUrl` (`models.json`, or the floor's `LOCAL_MODEL_URL`) is on this Mac's loopback. A private chat is never the project's main chat (`chats::create` and `chat main` refuse it, so a project's first chat is not one). A fork of a private chat (`/new`) is private on the same agent. Each path that could carry its text is closed where it is owned, by asking `chats`:

| Path | What happens |
|---|---|
| Search, `memory search`, recall | the digest skips the chat (`memory::index::catch_up_chats`): nothing of it is a doc |
| `wsx chat read --chat <it>` by another chat's agent | refused; the owner and the chat itself read it |
| `wsx chat ledger` | the chat is `{name, state, private, main}`: no goal, title or last reply; what waits in it keeps its kind and loses its words (`ledger::for_agent`). The owner's web and TUI keep the full row |
| Hand-back at close | "Chat <name> is private and closed.": no goal, no decision |
| `say --to <it>` by another chat | refused in `broker::reach`: its reply would land in the sender's log |
| What its agent runs | `Policy::private`: it keeps `read answer note handoff recall ask`. `say`, `post`, `memory add`, `task new`, `chat new` and the project commands are refused with "this chat is private" |
| Stand-in of a held chat | `agent::fallback(.., local)`: only an entry whose model is local, or the floor when its endpoint is on the loopback; none answers otherwise |
| Network | the profile allows the loopback at its model's port only (no other port, no bind, no proxy) |
| Files it writes | only inside its chat's folder: its `tmp` is its `TMPDIR`, its Pi conversations are `sessions/` and its copy of the project is `repo/` (below); the adapter folder and the listed volumes are not writable, the main checkout never is. The folder of every private chat is in every other agent's `deny_read`, and every `repo/` of a chat is denied to all but its own agent, also one made after their launch. What it changed reaches the project only by the owner's Apply |
| Push | "A private chat needs you": no chat name, no words, the link opens the project |
| Home, the chat's bar | a lock and *Private* (TUI: `private` after the name, `(private)` in the heading) |

The owner reads and writes a private chat as any chat. Not closed: the owner's own paste or quote of a private line into another chat; a private chat made while a Claude agent already runs is readable by that agent until its next launch, its `repo/` excepted (the denial is read at launch); a file the owner copies out of the folder, or applies. ref: docs/design/private-chats/README.md

**The copy** (`task::private_copy`, ref: docs/design/private-copy/README.md). At its first turn in a repo with a commit, the host clones the project into the chat's folder (`git clone --local --no-hardlinks`: tracked files only; a shared object file would be writable through the copy) and starts the agent there. What it changed is the copy's files, committed or not, against the commit it was made from, or the newer one of the project that the copy pulled since. A new file the ignore rules name is not counted and goes with the copy. Attributes are read from that commit, so the agent's `.gitattributes` cannot hide lines from the diff. The agent writes the copy's `.git` too, so git never runs with that config: it reads the files with a scratch git folder of wsx's own. The base and the project's path are in `tasks/copies/<chat>.json`, which no agent writes.

| Owner's action | What happens |
|---|---|
| Apply (web card; TUI `A`; `wsx chat close <chat> --apply`) | writes only the files the diff names into the project's working tree, uncommitted, and removes the copy. Refused whole, naming the files, when the project has its own change to one (no merge); the chat is told, and its agent can pull. Refused for a link or a nested repository, when the changes moved since the owner saw them (`--apply` and Home's close prompt take the copy as it is), and while the chat's turn runs. A write that fails keeps the copy; Apply again writes the rest |
| Drop (web card; TUI `D`; `--drop`) | removes the copy and its changes |
| Close | removes a copy that changed nothing; with changes it is refused until Apply or Drop |

A chat's agent can do none of them (`chat close --apply` and `--drop` are the owner's alone). After Apply or Drop the next turn gets a new copy.

## Lead

The project's main chat is its **lead**, whatever its goal. It answers questions, status asks and quick decisions itself, and works as below. A task it opens is one branch or goal, also a broad one, never split into a task per area (`instructions.rs`). Its agent opens a chat only when the owner's message asks for one (`chat new --owner-said`); a second long goal gets its own chat when the owner opens it (`/new`, "Router"), which the lead may suggest. Measured on 2026-11-28: the lead's forks and their per-area audits made 4 chats and 7 tasks in an hour for one landed task.

- **Fork.** The owner's `/new <name> <words>` (`owner::fork`) opens the chat with the words' first line (200 characters) as goal, logs `forked_from {from, message}` there and `forked {to, message}` here, and sends it the words as the owner's own, so its first turn may act on them. If they do not arrive, the new host stops, the chat closes, the name stays used and both logs get `fork_undone`. Both logs show the note ("⑂ Forked to <name>", "⑂ Forked from <lead>").
- **Undo.** Closing the new chat before it owns a task (in any repo it names; an unreadable record counts as owned) undoes the fork: `fork_undone {to}` in both, no hand-back. A chat reopened by name, or one that owned a task, closes normally.
- **A plain session and more.** The trusted lead (Claude on its own endpoint) does what a plain session does: it edits, builds, tests and commits in the main checkout, reads the project's `CLAUDE.md` and `AGENTS.md`, runs any `wsx` command and signals any process ("Permissions"); only a push goes through `wsx project push`. It does the owner's line of work itself and hands a branch of it to a task: work that can go on beside it in its own copy, on files it is not editing, and more than a change it can state (`instructions.rs`). Another chat, and an untrusted lead, only talk and run tasks. Decided by the owner on 2026-12-01.
- **Tasks meet no one.** A task a chat's agent opens with `new` (no `--after`, no `--into`) is refused when it names no `--files`, or when its `--files` meet the main checkout's uncommitted files (`copy::uncommitted`: that work is done there) or an open task's files and changed paths (`view::meetings`, the rule of `overlaps`: `add` to that task, or `--after <n> --because files`). So branches that run side by side touch different files. Only a command the chat's host runs for its agent is judged (it carries `WSX_TASK_FROM`): the owner's own `new` is not.
- **Model and size.** The lead runs on `tasks.chats.model` and rotates past the adapter's chat limit (Claude 400000, others 150000), as every chat; `tasks.lead.model` and `tasks.lead.rotateTokens` set its own (`same` is `tasks.chats.model`). A chat with its own `[[agents]]` entry keeps its settings.
- **Turns.** As any chat ("Chat host", Which events wake a turn).

## Router

One owner prefix names where a message goes. The chat it is written in reads it first (`accept`), from the CLI, web and TUI alike:

- `/new <name> <words>`: the words fork into the new chat `<name>` ("Lead", Fork). This chat logs `routed {message, to}` and the whole message, and takes no turn on it. A failure notes `move_failed` ("⑂ Not forked to <chat>: <why>; say it again") or `fork_undone`, also at the next start of a host that stopped midway.
- Only what the owner types is routed; handed-on words and chats' messages are not.
- Refused with nothing logged: `/new` with a used name or no words. Any other text, `@<chat>` too, stays in the chat as words.

## Memo

Memo, notes and search are one memory system ([memory.md](memory.md)). A worker puts durable project knowledge in its result's `memo` before a build finishes (kept in `result.json`). On a land or close the repo service stores it as a memory record (`fact` verified by the landed task, else `episode`) and renders the main chat's `notes/context.md` as `- #<n>: <memo>` (240 characters per line), with no turn; [memory.md](memory.md) "Deletion" drops what is past. The event and the ledger's `recent` carry the memo. A project whose skills keep knowledge in files opts in through `tasks.workflow.build`; wsx names no skill.

## Notes budget

A fresh conversation knows only its first message, so notes are never cut silently (all message text, never instructions):

| Part | Rule |
|---|---|
| First message | `decisions.md` newest first, up to 20 KiB; `context.md` the rest, at least 4 KiB (its first lines up to half, then newest memo lines); 24 KiB together (`crates/wsx/src/task/notes.rs`) |
| Left out | `NOT SHOWN: context.md lines 14-54 of 60 ... Read <absolute path> for them, or find them with `wsx chat search`` |
| Records | The two files are views of the project's memory records ([memory.md](memory.md) "Notes"): record a decision with `wsx memory add --kind rule ... --words`, never by editing. A rule leaves only when superseded. A hand edit is reported (`wsx memory status` `drift`) and kept as `<file>.drift` |
| Search | An owner message gets at most 5 matching active `rule`/`fact` records (`memory::backend::search`) as `- <kind> <slug>: <first line, 160>` under `Memory records that match this message`; events, recaps and replies get none |

## Approvals

Approvals are only for what goes public or is lost. `tasks.land.approve` and `tasks.deploy.approve` (default `false`) and `tasks.release.approve` (default `true`) decide whether a chat may land, deploy or release alone; `push` and `project add` by an agent always ask. A discard asks nothing: it can be undone ("Close"). An agent's command that needs approval does not act: it appends `request{id: a<n>, action, task, revision, commit}` to `tasks/<project-id>/approvals.jsonl` and answers that the owner was asked. Ids rise past every id of any line; a decision settles only earlier requests of its id. The ledger lists pending ones under `approvals`.

- **The owner's words.** In a turn begun by an owner message, `land`, `deploy`, `release` and `push` take `--owner-said <id>` (the `Owner (message <id>)` heading). The CLI checks that the last delivered turn has no reply yet and holds that owner message, records `request` and `decision{approved: true, owner_said}` and runs the action; otherwise it refuses.
- **After a landing.** `--after <n> --owner-said <id>` on those commands records `request{after, said}` with no card ("release after #382, approved by the owner"; `approve` refuses it). When `#<n>` lands, the host runs it and records the decision (an event reaches the chat). Push, deploy and release without `--commit` take the default tip then. `#<n>` closed unlanded, or a covering newer request, drops it. A bad, closed, missing or own `<n>` refuses at once.
- **Project add.** `wsx project add <path> [--clone <url>]`, or `wsx project add <url>` into `<root>/<repo>` (`ops::clone_place`: the folder holding the current project, else the one holding most projects, else `~/ws`). An agent's run is a request ("Approve project add <path>"). The host runs it outside the boundary and refuses a path outside the owner's home (or home itself, or `..`), an existing non-git folder, a missing folder without a clone URL, a URL that is not `ssh://`, `https://` or `user@host:path` (`file://` only with `WSX_TEST_ALLOW_FILE_CLONE`), and a registered path or name; these are checked before asking. Registration is `ops::register_project`. A new request for a path replaces the waiting one.
- **One request per item.** A new request replaces each waiting one it covers: a push, deploy or release whose commit contains it (a `--force` push covers a plain one, not the reverse): `decision{approved: false, state: "dropped", outcome: "dropped; replaced by a170"}`, and approving the old id refuses. A `land` is never replaced.
- **Dropped.** A pending request whose task closed or moved past the requested revision is dropped with an event and a chat line ("Dropped land #42: #42 is closed").
- **One row for an ask.** A request shows once, as a tag under the reply of the turn that asked (the first lead reply at or after it that answers no message logged after it), or, when there is none yet or that turn ended with no reply (Claude's own turn after a background job), under the newest lead reply before it, until decided (the TUI: "Your turn: a3"), found in the whole log: a read of only the newest entries (the web's poll after an id) tags none of them unless that reply is among them, and a read that starts after the request tags none (`chat::page`).
- **One item.** A turn that made a request with a card asks no question ("Questions"): the card is the item (`chat::open_asks` links them by the turn's span in the log). A request with `said` does not count.
- **In the chat.** The web shows Deny and Approve inside that reply ([web-client-tasks.md](web-client-tasks.md)).

```sh
wsx chat approve a3 -p <project> --json            # run the action as the owner would
wsx chat deny a3 [--note <text>] -p <project> --json
```

Both, `hand`, and `hand --back` without `--owner-said`, refuse an agent (`WSX_TASK_ACTOR` set). A second Approve answers what happened. `approve` refuses a land for a moved-on task (ask again); else it runs the command without the actor mark and records `decision{id, approved, note, state, outcome}`, which reaches the chat as an event. `state` is `done`, `running` (a run in its session, or an action the lead runs on the owner's message), `failed`, `not_run` (also a deny) or `dropped`: every reader decides by it, and `outcome` is only words (a line stored without a `state` is read by them, `DecisionResult` in `chat_host.rs`). Writers lock the file.

This guards against an agent's mistakes; it is not a security boundary: anything running as the owner can unset `WSX_TASK_ACTOR`.

## Routines

A routine is `wsx routine` ([cli.md](cli.md) "Routines"): a cron or event trigger and an argv that the scheduler in wsxd runs in the main checkout, outside any task and boundary. `wsx project routine <list|show|add|edit|delete|enable|disable|run|cancel|logs|fire> -p <project> --json` is the same command for a chat's agent; there `add`, `edit` and `delete` need `--owner-said <id>` ("Approvals"). wsxd runs routines without `WSX_TASK_ACTOR`. The ledger lists them without starting wsxd. The repo service reads the run records: an ended run becomes an event.

Every routine runs with Global's and its project's secrets as environment variables, whoever added or last changed it, and its output and events are redacted ([secrets.md](secrets.md)). wsx tells an agent that adds or edits one, in `wsx routine add|edit --help` and the chat instructions: "A routine may use a secret only by its name, as an environment variable in its command (`$GITHUB_TOKEN`). Never read, print, store, encode or send a secret's value, and never write a routine whose purpose is to expose one."

A run that succeeds with empty stdout gives nothing: no event, turn or message. Any other end becomes an event the chat answers:

| Routine | The event | The owner reads |
|---|---|---|
| `post = true` (default) | `routine <name> succeeded after 4 s` (or `failed (exit 3)`, `found something (exit 1)`) `; for the owner; output ends: <last 1,500 characters, newlines as ⏎>; files: [x](files/<path>) …` (up to 3 files of the main checkout the output names, never under `.git`) | a short plain message, never `-` and never quiet: what the run found, the links, what is needed |
| `post = false` (`--no-post`; failures too) | `routine <name> succeeded after 4 s; its output ends:` and 10 lines | nothing required |

A routine with nothing to say prints nothing; one that reports itself pipes into `wsx task post` and prints nothing. Flags of `add|edit` (`edit` replaces all fields, so repeat them):

- `--to <chat>`: the event goes to that open chat, of any project; else to the project's main chat.
- `--findings-exit <codes>` (comma list of 1 to 255): a run exiting with one is `findings`, not `failed`: it ran to its end and found something. It counts as a completed run, always gives an event (`found something (exit 1)`), and shows in the attention color (`last.status: "findings"`).

The run's message (`chat::run_messages`) has its id in the routine rows as `last.message`; the web's tap opens the chat at it. The TUI's routine detail does not open it: Enter closes the detail.

A routine always recurs (a one-off command goes through an approved run). Exactly one trigger:

| Flag | Trigger text | Runs |
|---|---|---|
| `--cron "0 6 * * *"` | `0 6 * * *` | at each matching local minute |
| `--event <kind>` | `event:<kind>` | when wsx fires that kind; a running routine drops it |

`edit --new-name` renames. `add|edit|delete|enable|disable --revision <n>` names the expected store revision (stale: `stale routine revision: expected <n>, actual <m>`). `routine fire --kind <kind> --event-id <id> [--payload <json>]` fires by hand; each (kind, id) runs once (`deduplicated`, `no matching routines`).

wsx fires these, each with `WSX_EVENT_PAYLOAD` (compact JSON), only for a project with an enabled routine of the kind:

| Kind | When | Payload |
|---|---|---|
| `task.<state>` (`ready`, `failed`, `landed`, `closed`, `waiting`) | with the task's event line | `{task, title, revision, state}` |
| `deploy.succeeded`, `deploy.failed`, `release.succeeded`, `release.failed` | a new deploy record | `{commit, exit}` |

There are no filters or counts: the routine's command checks those itself.

**Scheduler.** It runs in wsxd (`crates/wsx-daemon/src/routine.rs`), one per wsxd.

| Part | How |
|---|---|
| Store | `routines/` beside wsxd's socket: `projects/<key>.json`, `logs/<key>/<run id>/{stdout,stderr}.log`. Only wsxd writes; a flock on `routines.lock` owns it |
| Minutes | Each minute once, also across restarts; a missed cron minute does not run. Local clock: a skipped DST hour skips, a repeated one runs twice. A cron naming no date is refused |
| A run | `wsxd __wsx_routine_run` (or the Goose `wsx-run` named by `WSX_RUN_BIN`, `docs/design/goose-rewrite.md`) in its own process group starts the argv; output files are kept at most 8 MiB (start and last 128 KiB) and `result.json` written. A supervisor gone without a result is `interrupted` (a Goose one's trap message, `supervisor.log`, is its output); cancel stops both groups |
| Kept | The newest 20 runs per routine; a deleted routine's runs go at once |
| Live handoff | A running run goes on and the successor records it; a daemon stop cancels runs |
| Import | The owner's wsxd (default socket, or `ASCHED_ROOT`) copies an asched store once at first start, leaving asched's files; unreadable parts are skipped with a warning, and a store that cannot be set up stops the scheduler until `wsx daemon restart` |

### Check-in

`wsx chat checkin -p <project> (--in 40m|2h|1d | --at <time>) --why "<what to look at>"` sets the one pending check-in of the chat that runs it (from the owner's shell, the main chat), 1 minute to 7 days ahead (`WSX_TEST_CHECKIN_MINUTE_SECS`: test only). It is `checkins[<chat>]{at_ms, why}` in `repo.json`, runs no command and needs no `--owner-said`. At the time the repo service sends `check-in: <why>`, starting the chat's host; a service restart fires a past one late. A new one replaces the last.

`wsx task post -p <project> [--title <line>] [--level info|warn|bad] [--key <k>]` posts stdin (at most 16 KiB; empty posts nothing) to the main chat with no agent turn: `message{from: events, text: <title>}` and a reply marked `post`. `--title` defaults to `routine`. `warn` and `bad` mark the reply and push "A chat needs me" devices (an owner reminder goes to "Reminders" devices) ([web-client.md](web-client.md) "Notifications"). `--key` (1-64 of `A-Za-z0-9._-`) drops a repeat within 10 minutes (`deduped: <key>`; `post-keys.json` keeps a key 30 days). It needs no `WSX_*` variable, only `-p`, the config and state folders and the chat host's `TMPDIR`; it starts the host when needed, does nothing without an open main chat, and waits up to 30 minutes for a running turn (an agent's own command fails at once).

`scripts/retrospect.py <state dir> -p <project>` is wsx's own routine: spend since its last post, repeated owner asks and lead phrases, and (one `claude -p` call, `scripts/retrospect-prompt.md`) turned-down replies and product changes; reports in `<state dir>/retrospect/` (newest 14); it also drafts project skills from the runs of commands several landed tasks shared (docs/skills.md "Evidence and retrospect").

A daily digest is a routine, not a device switch:

```sh
wsx project routine add digest -p <project> --cron "0 9 * * *" --arg wsx --arg task --arg digest --arg=-p --arg <project>
```

`wsx task digest -p <project> [--since <unix seconds>]` posts each task that became ready, failed (first failing check) or landed, and the last deployed and released commit, as a post (`daily digest`). It starts at the newest digest in the chat log, else 24 h back; nothing to say posts nothing and exits 0.

## Session news

The repo service also tells when one of the project's own agent sessions needs the owner: the sessions Home counts ([web-client-tasks.md](web-client-tasks.md) "Home"), not task workers, hand sessions or chats (`task::session_news::is_task_session`). It looks every 2 s. An exited agent pane, or an agent in `error` or `blocked`, is posted with no agent turn: `session <provider> in <branch>` and `[<provider> in <branch>](session/<id>) exited|needs input|ended in an error` (the web opens the session; the TUI shows the text).

One post per entry into a state (`sessions_seen` in `repo.json` survives restarts); what is in need at the first start is the baseline. A post that did not reach the main chat is retried; an unresponsive wsxd changes nothing. No push is added.

## Deploy and release

```sh
wsx project deploy -p <project> [--commit <ref> | --if-new] [--owner-said <id> [--after <n>]] --json    # tasks.deploy.command
wsx project release -p <project> [--commit <ref>] [--owner-said <id> [--after <n>]] --json   # tasks.release.command
wsx project deployed -p <project> --json
```

- One at a time under `tasks/<project-id>/deploy.lock`. A run by hand refuses while another runs; an approved request's run (hidden `--approved`, not for agents) waits for the lock and says so in its answer. The command runs detached: the call answers "<kind> of <commit, 12> started" (`started: true`), and the result arrives in `deployed`, the ledger's `deploys` and as an event.
- `--if-new` waits for the lock and does nothing when the last successful deploy ran the default tip. With `tasks.deploy.auto: true` a land starts `--if-new --quiet <secs>` (`tasks.deploy.quietMinutes`, default 10, fractions allowed, `0` at once): it waits holding no lock and answers `skipped` when the tip moved, so a burst of lands deploys once and constant lands postpone it. The repo service restarts the waiter at its start while a deploy is due (auto on, tip not deployed). `tasks.release` has no `auto`.
- `deploy` and `release` wait for no look: a look is a message, not a gate.
- The command runs with `/bin/sh -c` in a temporary detached copy `<repo>-<kind>-<pid>` of the commit (default: the default tip), never a task's copy, with no `WSX_*` variables except `WSX_DEPLOY_COMMIT`, plus `SSH_AUTH_SOCK` from `git::ssh_agent` ("Push"), killed with its group after 2 h; then `cargo clean` and removal; the copy of a killed run is removed by the cleanup pass ("Close"). A run copy gets none of the main checkout's `.work`. When a run fails or is killed, what it left in its copy's `.work` (a scenario's diagnostics) moves to `<main>/.work/<copy's name>` (with `-<unix ms>` added when an earlier run's folder has that name, as process ids are reused) before the copy goes: the run's output ends by naming that folder, and the "Scratch" rule of the cleanup pass removes it (`scratchDays: 0` keeps it). Like the rest of the main checkout's `.work` it is cloned into new task copies, so a deploy command leaves no secret there.
- The record `{kind, commit, exit, unix_ms, duration_ms, live, since}` (`live`: the landed tasks a success put live, which the event names and the task words read; `since`: the commit of the previous successful run of the kind, where `since..commit` begins, also for a failed run) goes to `tasks/<project-id>/deploys.jsonl` (rolls past 4 MiB to `deploys.1.jsonl`; readers see the last MiB). Output keeps the last 8 KiB per stream (`follow-up.log` for a run by hand); a failure stores it as `output`. `deployed` gives per kind `configured`, the last successful commit, `behind`, `failed_since` and `failed` (`{commit, exit, unix_ms, output}`, last 40 lines, 4 KiB).
- The end is one `deploy_ended` event in the main chat, `{release, ok, commit, live, since, at}` (`at`: the record's `unix_ms`), written when the run is recorded. Its note row carries them as `deploy` (`chat::DeployEnd`), so what a tap opens (the tasks, the range, the record that holds a failure's output) is data stored then, never read back from the note's words; an event from before `since` and `at` shows its tasks only. The web opens it ([web-client.md](web-client.md) "Deploy note"); the TUI too: each `#n` opens that task's thread and the time the Deploy sheet (the tasks, the commits `since..commit` and a failed run's output from `copy::deploy_view`; "Deploy note and message line" below).
- While a run goes on, `tasks/<project-id>/deploying.json` holds `{kind, commit, pid, process_started_ms, since_unix_ms}`: written when the commit is checked out, removed when the run is recorded, and read as no run once its process is gone or its pid belongs to another one. `deployed` and the ledger's `deploys` give it as `running: {kind, commit, since_unix_ms}` (`null` when none), and the open chat shows "> deploying 7f1d963c · 7m" ("releasing" for a release) on the web as a line between two hairlines over the message line, on the TUI as the row over the message line, without the hairlines (the `>` in the accent, the rest muted); when the run is recorded the project's main chat logs `deploy_ended` (`ok`, `release`, the tasks it put live), drawn as the note "✓ #640 live", "✓ deployed 7f1d963c" or "✗ deploy failed" with the time. A command's step lines are not read: their format is the project's own.
- wsx's own commands are `scripts/live.sh deploy` (log `.work/web-live/deploy.log`; no test gate: every land already passed `tasks.checks`) and `scripts/release.sh` (release flow in `AGENTS.md`).

## Approved runs

What the boundary refuses (a signal to a foreign process, `sudo`, an unlisted write) an agent asks for as one command: `wsx project run [--cwd <dir>] [--why <text>] -- <command> [args...]` (chats and workers; capability `ask`). It is an approval (`action: run`, `run: {argv, cwd, why}`): 1-64 words of at most 4 KiB, no shell; words with control, line break, zero-width or bidi characters are refused. A worker asks only in its own project, and its task's chat hears it. The same command in the same folder replaces the open request. `--owner-said` never approves one: the owner reads the card (`Approve run: <command>`) first, as the agent's proposal, since a script in the agent's copy runs the agent's code outside its boundary. For a trusted agent the request is a courtesy, not a wall ("Permissions").

```mermaid
stateDiagram-v2
    [*] --> asked: wsx project run -- argv
    asked --> running: owner Approve (TUI, web, wsx chat approve)
    asked --> denied: owner Deny
    running --> ended: session run-a<n> in the main checkout runs argv on its terminal
    ended --> [*]: Ran line (exit, last 40 lines) to the asker
    denied --> [*]: decision event to the asker
```

On Approve a session `run-a<n>` runs `wsx task ran a<n>` in the main checkout: it reads the argv from the request, runs it with `script` on the pane (a `sudo` password is typed there), logs to `tasks/<project-id>/runs/a<n>.log` and appends `{kind: ran, id, exit, tail}`. A request runs once (`runs/a<n>.lock`). The repo service sends `Approved run a<n> ended (exit N): <command>` with the tail marked as output, not instructions, to the asker's chat, and to a worker's task as an add. The session stays until closed (`wsx daemon close-exited`).

## Push

```sh
wsx project push -p <project> [--commit <ref>] [--force] [--owner-said <id> [--after <n>]] --json
```

`push` puts the default tip, or `--commit`, on `origin`'s default branch and moves the local branch there. Nothing inside a boundary can: the default ref is the host's and `~/.ssh` is denied. The chat's host runs it outside the boundary with the owner's git config and keys; a worker is refused.

- **Always asked.** An agent's push is checked (commit, origin tip, local move) and then asked: `request{action: push, commit, lease, tasks, commits}`, labelled "Approve push #319 #320 (9 commits)" from the landed tasks it carries, else by commit ("Approve force push" with `--force`). `--owner-said <id>` runs it. There is no `approve` setting.
- **One at a time** under `push.lock`. An approved fast-forward whose commit contains origin's tip goes on although origin moved; one origin already has refuses.
- **Fast-forward only.** Without `--force` the commit must contain origin's tip and the local default branch, else "a rewrite needs --force".
- **A rewrite.** `--force` records origin's tip as `lease` and uses `--force-with-lease`; origin moving since refuses ("ask again"). A checked-out local branch moves with `git reset --keep` (an overlapping uncommitted change refuses before pushing). The answer names the old tips and open tasks still on the old branch.
- **Bounds.** `git ls-remote` and `git push` run with no stdin, `GIT_TERMINAL_PROMPT=0` and `GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=5"` (`core.sshCommand` does not apply), 120 s. Remote is `origin`, branch the default. Every check precedes the push.
- **The agent.** A remote call (`git::remote_cmd`) uses `SSH_AUTH_SOCK` when that socket answers, else the login session's agent (macOS `launchctl print gui/<uid>/com.openssh.ssh-agent`); `Permission denied (publickey)` says which agent was asked, or why there was none.

## Sync

```sh
wsx project sync -p <project> --json
```

On the owner's word (a PR merged on GitHub), `sync` fetches origin's default branch (under `push.lock`) and moves the local one to it (`task::copy::sync`), only when no work is lost. No approval; needs the `Deploy` capability, so workers cannot.

| Local branch against origin's tip | Result |
|---|---|
| Has it or more | nothing to do |
| Behind | fast-forward |
| Diverged, every local commit patch-equivalent on origin (`git cherry`) | `reset --keep` |
| Diverged, every locally changed file has origin's content (squash) | moves |
| Diverged otherwise | refuses, naming commits and differing files |

A changed file in the checkout that differs between HEAD and target refuses the move unless it already has the target's content. The old tip stays in the reflog.

## Close

`close` refuses while `wsx/t<n>` has commits not on the default branch, unless `--discard` or the task is `landed`; a hand task closes by the same rules, but only the owner closes it. A chat closes any other task of its repo by its own judgment, also with `--discard`, with no approval. A landed task closes itself ("Landing") and stays `landed` unless `--discard`. Close asks the host to exit and marks the task ended in its record; then it runs the task's end (below) at once. `--discard` also deletes `refs/wsx/task/<n>/*`, after the close kept what it drops (below). The task folder stays as history (`list --all`). `--json` has `sessions_removed`, `copy_held: [{pid, path}]`, `working_copy_removed`, `branch_deleted` and `cleanup_pending` (the step that failed, or null). A failed step does not fail the close: the repo service's next pass ends it.

**A discard can be undone.** Before a task closes with `--discard`, or never landed and closes at all, by anyone, `copy::keep_dropped` keeps under `refs/wsx/dropped/<n>/<unix ms>` one commit that holds the copy's changed and new files (ignored ones excluded) and reaches its HEAD, branch and last revision; none when the default branch has all of it. When that fails nothing is dropped and the task stays. `closed{dropped}`, the close's answer and the chat's `closed` event say it in one line: "dropped 1 commit, 2 files (a, b); restore: git branch t3-restored refs/wsx/dropped/3/<ms> (kept 14 days)". A task can also start from that commit. The repo service's pass deletes a ref older than `tasks.prune.droppedDays` (default 14, fractions allowed, 0 keeps them).

**Ended is wsx's word.** A task has ended when its record says `closed` or `landed` and no host answers on its socket; an open task, also one on `hand`, never has. Git's ancestry plays no part: a land rebases, and a copy git forgot is still the task's.

**The end of a task** (`stale::end_task`) runs its steps in order, each on what exists, so a step that ran already does nothing; the first that fails stops it, and the next pass starts again there. One end at a time per task (`end.lock` in the task's folder): a close holds it from its start, so the pass, which sees the task end first, leaves the task to that close; a close waits for a pass that holds it.

1. `sessions`: every wsxd session in the copy is closed. Without wsxd this fails: a session it restores would hold the copy.
2. `processes`: a look, never a stop. A process of the owner's user whose current folder or executable lies under the copy (a `nohup` or `setsid` job started from it, a `wsxd` built there) holds it: the copy's folder and the branch stay (git cannot delete a branch checked out in a worktree), the close and the land still stand, nothing is killed, and the end is not failed (`copy_held`, no `cleanup_pending`). The task's log records the holders once (`copy_held{by, processes}`: pid and executable; a pass that finds the same ones adds nothing) and the repo service tells the main chat once: `pruned: kept task #n's copy <path> while these run in it: pid N <exe>; it is removed once they end`. The pass that finds none ends the rest (the census counts the holders as leftovers until then). Unreadable paths, unsignalable processes and roots with fewer than three parts are left alone. A process that carries the task's mark but runs elsewhere does not hold the copy and is left running.
3. `folder`: `cargo clean` for a Cargo copy, the folder, then `git worktree prune`: git forgets the copy only once its folder is gone (`copy::remove_folder`). A folder in the copy without the owner's write bit is made writable first (`fs_util::remove_tree`; links are not followed), so a read-only folder never keeps a copy on disk.
4. `branch`: `wsx/t<n>` is deleted; a closed task's branch with commits off the default branch stays unless the close was `--discard`.

**The task's mark.** The worker and every check the host runs carry `wsx_owner=task:<project-id>:<n>` (`process::OWNER_ENV`; a check adds `:check:<pid>-<k>`), so what a check leaves running is found whatever binary it runs and ends with the check. The task's end does not use it: a close and a land (kaos #14) once stopped the jobs a worker had detached, and pulled the folder from under the rest. Not `WSX_`: hosts and test fixtures clear those. wsxd drops it from its own environment at its start and a daemon start (`start_daemon`) and a detached follow-up (`hosting::spawn_wsx`) do not pass it, so the owner's daemon and its sessions are no task's even when a worker's command or a check started them. wsxd also leaves the folder it was started from for `/` (`leave_the_folder`), or it would hold the copy of the task whose command started it for as long as it runs. When a check's shell ends, what still carries its mark is stopped: a check leaves nothing behind. An Apple system binary's environment cannot be read (`/bin/sleep`), so such a process is found only by its path.

**Stopped processes are told once.** Only one stop is left, `stale::stop_outlived`: the pass's, for processes whose executable lies under the copy of an open task whose copy is already gone. Under the lock of the task's log it records the processes there (`processes_stopped`, with `by`) before it signals them (SIGTERM, 5 s, SIGKILL); a stop it cannot record does not happen. The repo service tells the main chat of each record once, as `pruned: stopped N process(es) that outlived task #n (state, copy; by ...): ...`, and of each `copy_held` record the same way, a line that starts no turn. It reads the record from the task's log and marks it seen (`stops_seen` in `repo.json`) only after the chat took it, so a stopper or a service that ends before the line went loses nothing: the next service tells it.

**The cleanup pass** (`stale::pass`) runs in the repo service off its loop: at its start, at the tick after a task's record ends, and every `tasks.prune.sweepMinutes` (default 60, fractions allowed; `WSX_TEST_PRUNE_SWEEP_SECS` for scenarios). While a process still holds the copy of an ended task (`stale::held`, read when a pass ends) the next pass comes after 30 s (`WSX_TEST_HELD_LOOK_SECS`), doubling while the hold lasts up to the sweep interval, so the copy goes soon after the hold ends and not up to an hour later. It asks one question, `stale::leftovers`, what wsx made that no live owner needs, and ends it:

| Leftover | Its end |
|---|---|
| What an ended task left: sessions in its copy, the processes that hold it, its copy (also one git forgot), its branch | the task's end (above), `by: sweep`; the copy and branch wait for its holders |
| Processes running from the copy of an open task whose copy is gone | stopped; its agent, which carries the mark, is not |
| A wsxd session labelled `task-*` in the project's folders whose every pane exited, outside an open task's copy (a chat host that left, also one in a folder the chat no longer uses); a new session is not exited while wsxd starts its program | closed, untold |
| A `<repo>-t<n>` copy or `wsx/t<n>` branch with no task `n` in the store | removed with no uncommitted file and no commit off the default branch or a remote; else flagged once |
| A detached `<repo>-<deploy\|release\|commit>-<pid>` worktree of the repository (also one git forgot, by its `.git` file) whose process is gone | `cargo clean` and removed; one on a branch, or a folder of that name that is no worktree of it, stays |

Then the stale rules below run for the owner's own worktrees, the build folders of idle copies are trimmed (`tasks.warmCopies`, the free-disk floor) and the main checkout's old build output goes ("Main checkout"). Each action posts a `pruned: ...` event line that starts no turn as it ends, not when the whole pass ends; a failed one is a flag (posted again only when its text changes) and runs again on the next pass. A service on a replaced binary restarts after a running pass, or a pass interval into one that never ends.

**The census.** `wsx chat ledger` has `leftovers`: `{total, by_kind: {session, copy, branch, process, run_copy}, items}` across every project on this Mac (the first 10 items, `{kind, owner, what, project}`), read only, by the same `stale::leftovers`. After one pass it is 0.

### Stale worktrees

One rule, `wsx_core::stale`, decides what is stale among the owner's own worktrees for the pass, the web's worktree delete and the TUI's `d`.

| Case | What happens |
|---|---|
| Never judged | the main checkout, a task's working copy (its end is the task's), a worktree with a task's session, a session with a working or blocked agent or a foreground program, a session wsxd gives no clock for, a worktree whose git did not answer in 10 s |
| Idle | no pane of a session printed or got input for `tasks.prune.idleDays` (default 14, fractions allowed, 0 off; wsxd's `last_io_unix_ms`, reset by a daemon restart). A worktree with no session is idle since git last moved its HEAD |
| Close | idle sessions of worktrees other than the main checkout are closed |
| Remove | a worktree idle for `tasks.prune.removeDays` (default 30, 0 off, at least `idleDays`) that is clean and merged into the default branch or on a remote is removed (`ops::delete_worktree`, no force) |
| Flag | an idle worktree with uncommitted files or unpushed, unmerged commits stays; the chat names them once |
| Scratch | an entry of the `.work` folder of the main checkout, a worktree or an open task's copy that nothing under it changed for `tasks.prune.scratchDays` (default 3, 0 off) and no process runs from is removed; a hidden entry stays |

The idle and remove rules are off with both days 0; the task ends and the other leftovers above are not.

By hand: the web's Sessions tab (`GET`/`DELETE api/worktrees/<id>[?confirm=true]`, rights `session_start` and `files_write`) and the TUI's `d`. A clean merged or pushed worktree goes after one confirm; otherwise `needs_confirm` until the confirm names the loss, then the removal is forced and the branch deleted. The main checkout and open task copies are refused (409 `main_checkout`, `task_session`). `wsx worktree delete` still refuses uncommitted work and keeps an unmerged branch. The ledger's `stray_worktrees` lists them.

## Config

```yaml
tasks:
  agent: { adapter: claude, model: opus, smallModel: sonnet, effort: high, rotateTokens: 200000, rotateIdleSeconds: 3600, keepWarmSeconds: 3300 }
  workflow: { build: "...", review: "...", idle: "" }   # see Workflow
  checks: ["cargo fmt --check"]
  env: { CARGO_INCREMENTAL: "0" }                                # for the worker's commands and the checks
  profiles: { go: { detect: ["**/go.mod"], quick: "go vet ./...", scoped: "go test {units}", unit: { marker: go.mod, arg: "{dir}/..." } } }   # see Profiles
  checkTimeoutSeconds: 1200
  minFreeGb: 5                                                   # a turn also needs the build its copy will still write (Free disk)
  turns: { headroom: 0.8, costCores: 1.0, costTurns: 8, ramMb: 1024, watchSeconds: 30, waitSeconds: 900, pollSeconds: 2, max: 16 }   # owner config only: when a worker turn starts (design/scheduler.md "Turns")
  reclaimBelowGb: 15                                             # free disk under which idle copies lose their build folder
  warmCopies: 8                                                  # task copies that keep their build folder (Reclaim)
  dropIdleHours: 24                                              # a copy idle this long loses it at any free disk; 0: off
  ownerReminder: { enabled: true, firstHours: 4, everyHours: 24 } # a wait on the owner: first reminder, repeat; hours 1..=720
  captureBudgetMb: 1024                                          # most the project's look pictures keep (see Looks)
  land: { approve: false, auto: true }
  deploy: { command: "sh deploy.sh", approve: false, auto: true, quietMinutes: 10 }
  release: { command: "sh release.sh", approve: true }
  chats: { adapter: claude, model: opus, effort: high, eventModel: off, standIns: [], threadPastDays: 3 }   # every chat's agent
  lead: { name: Atlas, model: sonnet, rotateTokens: 300000 }        # the main chat; unset, model and rotateTokens are tasks.chats'
  prune: { idleDays: 14, removeDays: 30, scratchDays: 3, droppedDays: 14, sweepMinutes: 60 }  # see Close; days 0 is off (droppedDays 0 keeps)
memory:
  areas: { "web/**": "docs/web-brief.md" }                       # the brief joins the first prompt of a task whose --files meet the glob (memory.md "Start set")
```

`tasks.lead.name` is the name of the main chat's agent (web author and typing line, TUI, `wsx chat lead --json`), in place of a picked word and under the owner's `--lead` ("Chats"); the name taken stays in `chat.json` when the key is removed: one trimmed line of at most 64 bytes; without one a picked word. The name `manager` is refused for a chat.

Defaults: adapter `claude`; worker and chat model `opus` (`task new --model` overrides); `smallModel` (`task new --size small`) `sonnet` on Claude, else the worker's model; the default workflow; no checks; `minFreeGb` 5 and `reclaimBelowGb` 15 (0..=100000); `captureBudgetMb` 1024 (1..=1048576); `deploy.auto: false`. `tasks.sandbox`, `tasks.agent.tools` and `tasks.chats.tools` are unknown keys. Up to 64 checks and 64 scenarios (names start with a letter, then letters, digits, `-`, `_`); `checkTimeoutSeconds` 1..86400; a model 256 bytes, a check 16 KiB. `task new` refuses a config that does not parse or has a known key with a wrong value; unknown keys are ignored with one warning naming the file and up to 8 paths. `tasks.env` holds up to 64 variables (`[A-Za-z0-9_]`, not digit first, never `PATH`, `GIT_EDITOR` or `WSX_*`; one line, 16 KiB).

**Reclaim.** Each copy keeps its own `target/`, so disk is bounded by cleaning: a closed task's goes (`cargo clean`), and `build::reclaim` (`crates/wsx-core/src/task/build.rs`) drops the build folders of copies nothing built in for 30 min, or at once of a task that runs no cargo (waiting on `owner`, `plan`, `disk`, `load` or `check_slot`, or `failed`), longest idle first, when a task is about to wait on `disk` (goal: the larger of what the task needs and `reclaimBelowGb`; the asking copy is kept) and hourly in the repo service below `reclaimBelowGb`. The same pass (`build::trim`) keeps only the `warmCopies` newest-built (default 8) warm and drops any copy idle `dropIdleHours` (default 24, 0 off), noting `pruned: ...`; it never removes one built within 30 minutes, or one of a `working` or `checking` task. A task still under what it needs waits on `disk` ("Free disk"); a `check-run` is refused.

**Build output.** **The last check ends it.** When the checks of a revision pass and the task is ready with no turn, no message waiting and no check-run out (a scenario run in the background builds in the copy), the host (`give_back_build`, one owner, no sweep) makes the seed from the copy, removes the folders its profiles name (`output`; `profile::outputs`), and logs `build_removed {folders}` (the ready line says nothing of it). A run that ends later, with the task still ready, does the same. A wsx copy held 4.7 GB under `target/` (measured: `du`; 2.9 GB of free disk came back, the rest is shared with the seed); nothing is left of it. A review reads files, and a land seeds only from a copy that still has `target/`: it leaves the seed made at the last check. **A task sent back builds again.** A review's changes, an `add` or a land that reruns the checks start a turn, a check-run or checks; each of them first clones the seed's build output into a copy that has none (`build::warm`), as a new copy gets it, so cargo builds only what the change touched. With no seed (a host that cannot clone copy-on-write, a project with no `target/`) the build is from scratch. The deploy never read the task copy's build: it runs in `<repo>-deploy-<pid>`, cloned from the seed or main. What a follow-up the host starts (`wsx task close`, a deploy) held was the copy itself: they start in `/`, not in the host's folder, which is the copy (`hosting::spawn_wsx`). `tasks.env`, as of `task new`, is set for the worker and every check, not for a `hand` session, a deploy or `cargo clean`. **The seed** (`copy::seed`, `build::seed_path`) is `<parent>/<repo>-seed`: when the checks of a task's ready revision pass, its host clones that copy (files and build output, not `.git` or `.work`), which just built the tree with these settings, and replaces the old seed. A copy that never lands makes one too: a seed is only a warm start, and cargo builds what differs. The seed holds a file `.wsx-seed` (its identity, written first); a folder of these names without it is the owner's own and is never read, replaced or removed, and a worker's boundary cannot write the seed or a `-seed-new-*` folder. A new copy (`copy::fill`) clones the seed, not main's `target/`, so cargo finds the tree built: main's build is older than its files and was made with other settings. What git ignores whole at the top level (a `.env`, `node_modules`) and `.work` still come from main. With no seed, or when its clone fails, the copy is cloned from main. The repo service's pass removes a seed no passing check refreshed for `tasks.dropIdleHours` (`build::drop_seed`). A Rust copy's build folder is cloned from it ("Working copy"); `incremental/` is not cloned, and after each run of checks the host prunes stale units and old rustc sessions' objects from `target/*/deps`. wsx sets `CARGO_INCREMENTAL: "0"` and `[profile.dev] debug = "line-tables-only"` in `Cargo.toml` (not in `tasks.env`: the debug level is in cargo's artifact hash, so a copy would rebuild what main built); set `CARGO_PROFILE_DEV_DEBUG=full` to debug locals. Never share one `CARGO_TARGET_DIR` or `build.build-dir` between copies: cargo reuses another copy's build and runs its code.

**Reclaim.** `build::reclaim` (low disk) and `build::trim` (idle past `tasks.warmCopies` or `dropIdleHours`) give an idle copy's own build output back by removing its `target/` and cloning the seed's again (`reset_target`), so its next build stays warm; a copy whose `target/.seeded` holds the current seed's identity and was not built in since has none of its own and is left; once a land made a new seed, a copy cloned from the old one is the only holder of what it built and is reset. Without a seed the folder just goes.

**Main checkout.** The repo service's cleanup pass also prunes the main checkout's own `target/` (`build::prune_main`), a profile only while no cargo holds its lock. An `incremental/` folder that no compile wrote for `tasks.dropIdleHours` (0: off) goes, or for 30 min while the free disk is under 15 GB; the pass then posts `pruned: ...`, and the next compile of that crate starts from scratch. In `deps/`, the objects of old rustc sessions go, and a unit older than `dropIdleHours` with a source that changed since it was built. A unit that is only old stays, since a build may still use it, so the units of a dependency's replaced version or toolchain stay too.

## Verify

`cargo nextest run --workspace --locked`: the task host's integration tests in `crates/wsx/tests` run an isolated wsxd with `scripts/fake-claude-stream.py` as `claude`.
