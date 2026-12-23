# Changelog

Releases before 0.43.0 are on [GitHub Releases](https://github.com/vlwkaos/wsx/releases) and in git history.

## [Unreleased]

## [0.44.0] - 2026-12-23

wsx 0.44.0 replaces the chat and task model with unified workstreams. Read **Removed** before you update: commands, a TUI screen and a store change.

### Added

- Workstreams (`docs/design/unified-workstreams.md`): each project has one **Front**, the conversation that answers you, routes work and keeps the project's memory. Work you ask for becomes a **work chat**, a durable workstream with its own model, context, branch and worktree. An **epic** is a conversation you open beside the Front, with its own goal, notes, model and queue of the work chats it owns. Related queued items run as one batch in a work chat; a batch ends in a **proposal** (summary, checks, evidence, files) that you land on the default branch or record as a pull request you opened, or retry. A landed proposal writes its knowledge (facts, rules, episodes) to the project's memory.
- Web: the Front answers while work chats run, each turn in its own host process. `settings.lanes` (default 2, 1 to 8) is how many work chats run at once; lowering it stops no running batch. The Front's header sheet sets the lanes and the model the next new chat starts on.
- Web: the Front's header, a work chat's and an epic's name the chat in its own color and show project, state, model and context; tapping the title opens an info sheet. Home lists a project only when it holds a conversation, and its **+** opens New chat.
- Web: a model switch or a stop ends the turn it concerns and leaves an alert line ("Model switched from A to B: stopped the answer in progress"); the message is answered by the new model, a batch runs again from its handoff. Switching to the same model keeps its cached conversation; any other switch warns about the cache and hands over from a bounded checkpoint (`wsx workstream switch-model`).
- Web: when a model waits on its account (usage limit, failed sign-in, daily budget), the chat shows a wait line over the composer with when it resumes and **Use another model** or **Sign in**, not a typing bubble. A work chat that is blocked posts one question to you and waits for your next message.
- Web: Settings > Models keeps your favorite models (the global `[[agents]]` entries, with `effort`, `tags` and a `level` of 1 to 5) and shows each harness's sign-in; every model picker offers the favorites first, and OpenCode signs in there. A work chat started on a lower level waits for review before its work lands.
- Config: `[roles]` (`front`, `planner`, `worker`, `advisor`, `stand_in`) names a favorite for each job, also set in Settings > Models. A **planner** plans each batch from the code and the project's memory before the worker. An **advisor** answers a stuck worker in its own session, 3 times a batch at most. A **stand-in** answers you while a Front's or epic's model waits on its account. The Front may name a favorite for new work and mark small work `direct`, which skips the planner.
- Web: chats exchange messages. `@` in the composer picks the Front or another chat; the message arrives as an exchange card ("From" or "To" the other chat, in its color), and a message to a work chat queues as its work.
- Web: Settings > Usage sums what the agents spent per day, subscription, harness and model from each project's bounded usage ledger (40 days, 8 MiB), with Claude's limit windows.
- Web: push notifications for workstreams: a Front, epic or work chat answers, a proposal waits or fails, or a routine run fails, when that chat is not open. Settings > Notifications sets how long until a reminder (`tasks.ownerReminder`) and whether a push is *With sound* or *Silent*.
- Web: **Find in chat** is in every chat; the `/` list offers your skills and the project's by name and inserts `/<name>`; a model list marks a harness with no sign-in found.
- Web: a session's chat shows its harness, model and context fill in its top row, answers a multi-select question (its options show boxes, a tap toggles one, and **Submit** moves to the dialog's Submit row), and a message after a cold restart starts a new exchange on the live runtime.
- OpenCode: a native `opencode` adapter runs your installed OpenCode CLI with your subscription login and resumes its session across turns, so its prompt cache is kept. Model presets: `opencode-go/deepseek-v4.1-flash` (DeepSeek V4.1 Flash 1214) and `opencode-go/muse-ember-1.1` (Muse Ember 1.1).
- Routines: `wsx routine add --agent [--workstream <id>] [--agent-adapter A --agent-model M]` runs a routine as a prompt posted to the project's Front or a work chat, with wsx's own model, fallback and cache rules, instead of an argv command.
- Deploy: with `tasks.deploy.auto`, a proposal landed on the default branch starts `wsx project deploy --if-new` outside the caller's process tree, so a deploy that restarts the web server still records itself. `scripts/live.sh` refuses to install a commit that does not contain the live wsx's commit.
- CLI: `wsx workstream status|say|switch-model|dispatch|run|lead|maintain|epic|complete|land|review` drives the same state machine headlessly (`--json`); `wsx workstream plan` and `cutover` migrate old data (see Removed).
- CLI: `wsx project add <git url>` clones and registers a project without a folder named: into the current project's folder, else the folder that holds the most projects, else `~/ws`. `wsx project push|sync|commit|deploy|release|deployed|stop|workflow|routine` is the code side of a project, and `wsx project stop` stops every Front turn and running batch until your next message.
- CLI: `wsx web` opens the web client in the browser (`open [<site>] [--pair] [--print]`); `wsx web pair --passkey` pairs a device's passkey; `wsx secret list|set|remove|sessions` keeps secrets as environment for project commands, and a value goes in and never comes out (`docs/secrets.md`); `wsx skill` lists a project's own skills (`docs/skills.md`); `wsx local-model` checks this device's local-model fallback (`docs/local-model.md`); `wsx daemon close-exited|adopt` and `wsx daemon restart --if-needed [--close-exited]`.
- `WSX_HOME` holds all of wsx's own folders (config, web sites, plugins, state, cache) for a second wsx on one machine; `scripts/dev.sh` sets only it.
- Memory: `memory.engine = "ir"` ranks `wsx memory search|recall` with the `ir` command; without `ir` the built-in answers with a notice.
- Web: Add project lists the git repositories under the host's home and says what a folder is before Add.

### Changed

- The web's Home, Activity, Threads, For you, To check and the task pages are replaced by the Front, work chats, epics and proposals. Home shows one two-line row per project that holds a conversation. Back from a work chat returns to the Front.
- Web: a session's chat draws messages as the Front's bubbles and uses its composer.
- Web: a Front poll sends the newest 200 messages and answers `unchanged` while nothing changed; expired proposals keep only the end of their check output. The web server parses the global config again only when its file changes, which was about 40% of its idle CPU.
- The workstream folder of an owner made group-readable by an earlier build is tightened to 0700 and no longer refused, so its work chats start again. A failed host restarts at the next change, not at every scan.
- Output in a pane no longer makes `wsx web serve` fetch a workspace snapshot per PTY read: wsxd announces a burst of output at most every 4 ms. With the web server running, 200 MB through one pane costs 55% less CPU; the raw and frame streams cost 15 to 18% less (`docs/design/hot-paths`).
- macOS: every agent under wsxd can use the file grants (Removable Volumes, Full Disk Access) given to wsxd. wsxd starts as its own responsible process, also in a live handoff.
- Release: the shipped `wsx` and `wsxd` are stripped of symbols (about 14% smaller), GitHub's source archives carry only what builds wsx (crates, vendored sources, Cargo files, README, CHANGELOG and licenses), and the published `wsx-core` carries only its sources and agent integrations.
- `scripts/release.sh` refuses a version whose CHANGELOG.md section is over 20000 bytes, because it becomes the GitHub release body.

### Removed

- **Breaking: the `wsx task` and `wsx chat` commands.** Everything under `wsx task` is gone, with no alias: `new`, `list`, `show`, `why`, `review`, `add`, `steer`, `stop`, `land`, `after`, `hold`, `trial`, `close`, `hand`, `dismiss`, `check`, `check-run`, `preview`, `ledger`, `digest`, `checkin`, `post`, `manager`, `say`, `chat`, `search`, `approve`, `deny`, and the task-scoped `deploy`, `release`, `push`, `commit`, `deployed`, `routine`, `project`. Use the web Front and work chats to ask for work, and `wsx workstream ...` from a script. The code-side commands moved to `wsx project ...` (`add`, `push`, `sync`, `commit`, `deploy`, `release`, `deployed`, `stop`, `workflow`, `routine`); search is `wsx memory search|recall`.
- **Breaking: the TUI chat mode.** The chat screen, the task list, New chat, the chat rail and the TUI's Home, Activity and Routines tabs are gone. Chats and work live in the web client (`wsx web`); the workspace, sessions and terminals in the TUI are unchanged.
- **Breaking: the store cutover.** The first open of the new store migrates the old `tasks/` and `tasks/chats/` folders: tasks become parked workstreams and proposals (task numbers are kept as proposal numbers), chat logs become Front messages, and the old folder is archived beside it as `tasks.migrated-<timestamp>`. Run `wsx workstream plan` first (read-only, writes nothing), then `wsx workstream cutover --apply` to quiesce old hidden orchestration sessions and migrate. After it, an older wsx cannot read these folders, and migrated queue items stay visible for handling and do not start by themselves (`wsx workstream run --skip-migrated`).
- **Breaking: the `api/tasks/...` web routes** (including `api/tasks/for-you` and `POST api/tasks/<project>/chats`) are replaced by `api/workstreams/...`. A web page cached from an earlier build must reload.
- Config: the `tasks:` keys of the old model (`minFreeGb`, `reclaimBelowGb`, `warmCopies`, `dropIdleHours`, `prune.*`, `chats.*`, `lead.*`, `contracts`, `land.approve`, `land.auto`, `land.mode`, `deploy.approve`) still load but have no effect. `tasks.checks`, `tasks.turns`, `tasks.workflow.steps`, `tasks.deploy`, `tasks.release` and `tasks.ownerReminder` are read.
- CLI: `wsx runtime status` (use `wsx daemon status`), `wsx session send-keys` (use `send-text`), and the hidden `wsx agent exchange-receipt`, `agent report --exchange-receipts` and the `delivery_sha256` and `exchange_input_binding` fields; a saved `completed` or `request_bound` exchange loads as `done_observed` or `pane_lifecycle`. Run `wsx agent install pi` to update the Pi integration.
- Web: the Overview sheet and the one-project Usage and Files items of a chat's menu; Settings > Usage shows every project.
- Scripts nothing ran, and the 2.4 MB ttf fallback of the web terminal's symbols font.

### Fixed

- Web: on iPhone, Safari's back closes an open dialog, image or sheet first, then goes to the screen Back leads to; in Files it leaves one folder at a time.
- Web: scrolling a chat no longer judders when the page updates during a flick; **Jump to latest** keeps you at the newest message; a text file a message carries opens in a reader over the chat instead of a download link.
- Web: a session chat shows a skill's slash command (`/develop`) as typed, and a message to an idle Claude no longer fails with `editor_unavailable` after a wsx update.
- Web: a Front reply that fails shows the error and keeps a Retry; the typing bubble no longer waits forever on a missing provider key or a failed adapter.
- A Front on Claude answers again: a Front the owner did not let write ran in the strict boundary, where Claude reads no login and reaches no provider, so every turn said "Not logged in" and the message stayed queued. It now runs in its adapter's boundary, as a worker does, with the main checkout closed to writes; a stand-in the same. A failure that repeats at each retry is one line in the chat, not one per retry.
- An agent no longer outlives a host that was killed (a closed pane, a SIGKILL): the guard each host starts beside its agent (`wsx workstream agent-guard`) stops the agent's tree once the host is gone.
- Workstreams: a planner or advisor that writes files is undone and its answer dropped; a private chat uses only local helpers; a limited helper is skipped; two proposals that land at once no longer leave one stopped on a fast-forward.

## [0.43.0] - 2026-11-16

A summary. The full notes are the [v0.43.0 release](https://github.com/vlwkaos/wsx/releases/tag/v0.43.0).

### Added

- Memory: `wsx memory search|add|update|supersede|reindex|status|list` keeps rules, facts and episodes per project or named scope. A landed task's memo becomes a `fact`, and a worker's first prompt holds the memory's start block.
- Tasks across projects: a manager works in another registered project with `-p <other>`, adds one with `wsx task project add <path> [--clone <git url>]`, and finds earlier messages, decisions and results with `wsx task search`.
- Tasks order: `wsx task after <n> <m>` and `wsx task new --after <m> --because <kind>` park a task until another lands. The owner's go on an action that waits for a land is kept with `--after <n> --owner-said <id>`.
- Agents: a Pi adapter, an `[[agents]]` registry with fallback agents, daily budgets and a stand-in for answers during a limit. An agent that is not Anthropic's own runs under a strict boundary. Every launch sets an explicit effort.
- Tasks: `wsx task push` after the owner's approval, `wsx task post --level warn|bad`, a check slot with `checks` and `scenarios` lanes, keep-warm pings, `tasks.skillsOnly` and `--skills`, and a sweep of old worktrees and sessions (`tasks.prune.*`).
- Panels: `panels:` in `wsx.config.yml`, `format: json` output (gauge, stat, table, list, cards and links), `scope: machine`, and the built-in `this-mac` panel.
- Web: a Media archive, find in a chat, pairing a new device from a paired one, adding and removing projects on Home, Delete on a worktree, `.html` files as pages, pictures and videos in messages, long pastes as files, compact copies of PDF and video uploads, Usage filters and a per-day chart.
- TUI: a routine's last run in its preview and detail, the Media archive (`m`) and one shell per project (`S`).
- Routines: `--findings-exit <codes>` names exit codes that mean the run found something.

### Changed

- Chats: a project has several chats. Each is a manager with a name and a goal, and all share the project's tasks, files, rules and memory.
- Routines recur only; `--at` is gone. wsxd runs the routine scheduler itself, in place of the vendored asched process. A check-in is a timer of the manager host. The daily digest is a routine per project.
- Tasks: one status function (`task::status`) and one chat classification (`chat_rows`) in wsx-core, so the web, the TUI and the CLI say the same. `wsx task why <n>` and `wsx task review <n>` show a task's state and story.
- Manager: it answers each owner message first and asks each question once. wsx refuses the rules it had to remember. On Claude it rotates its conversation at 400000 tokens. A deploy after lands waits for a quiet window (`tasks.deploy.quietMinutes`).
- Web: Approve and Deny are only in the Needs you list. Pills in the composer row replace the head line. Settings > UI and Settings > Usage are reorganized. A new session is a login shell with the agent command typed in.
- wsxd and TUI: no disk I/O under the state lock. Daemon revision 47 drops the `!` shell round (`exchange_shell`); revision 48 adds the `frames` request for previews. The TUI no longer waits for wsxd, and resizes merge.
- wsx-core API (published): the `panel` limits and `panel::plain_text` are private, and `task::ledger::{trigger_text, parse_trigger, local_minute}` moved to `routine::local`.
- Release: `scripts/release.sh` run again for an unpublished version moves its tag to the new commit.

### Fixed

- Tasks: a stopped agent takes its whole process tree, and no process from a task's copy outlives the close. Lands clear a stale `index.lock`, keep checks that passed on the rebased revision and run the newest deployed wsx. A landed task stays landed. A failed or silent manager turn reaches the owner at once, and each turn has a `turn.json` record.
- Terminal: a pane keeps 10,000 scrollback rows. Ghostty read the limit in bytes, so a pane kept 250 to 1,300 rows.
- TUI: keys on Linux are no longer cut off after 1 KiB, a key on macOS echoes in about 7 ms, and a config warning no longer draws over the screen.
- Web: Back restores the list's scroll place, unread follows each chat, idle pages stop ticking, a compact copy past its time limit stops its processes, and a half-saved config no longer drops the queue.
- `wsx daemon restart` gives one true answer. A socket path over the Unix limit fails at once and says so. A project behind a symlink matches wsxd's paths.
- Security: tokio 1.51.6 (RUSTSEC-2026-0386), rustls 0.23.46, rustls-webpki 0.103.16 and webpki-roots 1.0.10.
