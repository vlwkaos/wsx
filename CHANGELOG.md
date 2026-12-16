# Changelog

Releases before 0.43.0 are on [GitHub Releases](https://github.com/vlwkaos/wsx/releases) and in git history.

## [Unreleased]

### Changed

- A task's turn needs the free disk of `tasks.minFreeGb` plus the build its copy will still write (the median `target/` a built copy of the project holds, less what this copy holds), so several new copies no longer fill the disk before one is refused; the wait names the numbers. New setting `tasks.reclaimBelowGb` (default 15) replaces the fixed 15 GB under which idle copies lose their build folder.
- A chat's goal is one line of what the chat is about now. New chat (web and TUI) asks only for a name; the chat's first message becomes its goal, and its own agent rewrites it with `wsx chat goal` (no `--owner-said` for its own chat). Home's second line shows the goal before the last reply. A goal no longer takes the lead role from the main chat. `POST api/tasks/<project>/chats` no longer takes `goal`.
- To check is gone. A task shows how something looks as a plain message in its thread, with the pictures inline, in words that fit the moment ("it will change like this", "it's changed, check it"); a worker's result has `look: {say, pictures}` in place of `human_verify`. It is your turn while the newest message of the thread is such a look and you have not written since; you answer in words. No Pass, Skip or Fail, `wsx project check` and `checks.jsonl` are removed, and a look holds no land, deploy or release (`tasks.deploy.public` is read and ignored).
- Home (web and TUI): the For you entry is gone and the list starts with the chats; each chat's row still shows its count. In the TUI, `Tab` goes Home, Activity, Routines. `GET api/tasks/for-you` is removed.

### Fixed

- An agent no longer outlives its task host when wsxd closes the host's pane (`wsx daemon stop --force`, a closed session): a small `wsx task agent-guard` process per agent stops its tree once the host is gone, so a turn in progress no longer goes on writing in the task's copy or keeps it on disk.
- Web chat composer: attach is a round key as large as Send, on one line with it and as far from the card's left edge as Send is from the right.
- Web: a chat's header on a phone no longer breaks into ragged lines. The name, the Private lock and the count of unapplied changes share the first line; the lead and the typing dot or model are the second.
- Output in a pane no longer makes `wsx web serve` fetch a workspace snapshot per PTY read: wsxd announces a burst of output at most every 4 ms. With the web server running, 200 MB through one pane costs 55% less CPU (wsxd and web server together); the raw and frame streams cost 15–18% less. Benchmark and numbers: docs/design/hot-paths/README.md.
- macOS: every agent under wsxd can use the file grants (Removable Volumes, Full Disk Access) given to wsxd. wsxd starts as its own responsible process, also in a live handoff, so an SSH login that once started it is no longer charged; `scripts/live.sh` signs wsx and wsxd with a fixed identifier and requirement, so the grant survives a deploy. One-time step and one `wsx daemon restart`: docs/web-deploy.md "Privacy grants for wsxd".
- Threads: each task row is two lines: `#<n> <title>`, then where it stands. On your turn that is the ask's words or the look's; otherwise the newest message (web and TUI).
- Threads: a task's row with no line in the chat shows the task's title, not only `#<n>` (web and TUI).
- New chat (web and TUI) lists the built-in local model `local-model` with no `[[agents]]` entry, so the Private switch shows and a private chat can be made on it.

## [0.44.0] - 2026-12-11

The new thread screens (one Threads list, Activity, approvals in place) are not yet checked by hand on every device.

### Added

- Threads: you answer where you were asked (web and TUI). An approval has *Deny* and *Approve* under the reply that asked, and every press leaves a line in its place (`Approved run: … · 16:30`, `Landed #1`, `Dismissed`).
- Threads: each is active, quiet or past; a past one (no message for `tasks.chats.threadPastDays`, default 3) is behind *Past threads* and `wsx chat search`.
- *Activity* on Home (web and TUI) says what was last said in each chat and thread; an answer the lead put in a thread is a card in the main chat, and so is a main-chat answer about a thread.
- Threads: a chat's list is one list from every way in, and each row says what happened last in its thread; while the lead answers in a thread, the main chat ends in `<lead> is replying in <thread>`, which opens it (web and TUI).
- Web: the lead's answer to your message pushes when its chat or thread is not open.
- Deploy: while `wsx project deploy` or `release` runs, the open chat's second line says `deploying <commit> · <n>m` (web and TUI), and `wsx project deployed` and the ledger give it as `running`.
- Private chats: in a repo, a private chat edits its own copy of the project. You see its changes on the web and in the terminal and press *Apply* (only those files, uncommitted; refused if you changed one too) or *Drop* (`wsx chat close <chat> --apply|--drop`). A chat with changes closes only after one of them.
- Chats: a project's main chat can be renamed like any chat (web ⋯ *Rename chat and lead*, TUI `R`, `wsx chat rename`); with no name it reads as its project.
- Web: Settings > Notifications has a *Reminders* switch, and a switch that is on is *With sound* or *Silent* (an iPhone is told where iOS sets the sound). A task's next reminder replaces its last on the phone.
- Tasks: `tasks.ownerReminder` (`enabled`, `firstHours`, `everyHours`) sets when you are reminded of a task that waits on you; Settings shows it.
- Tasks: a worker whose deliverable belongs outside the repository lists it in `artifacts` and makes no commit; the task ends by itself as "Delivered".
- `wsx project add <git url>` clones and registers a project without a folder named: into the current project's folder, else the folder that holds the most projects, else `~/ws`.
- `WSX_HOME` holds all of wsx's own folders (config, web sites, plugins, state, cache) for a second wsx on one machine; `scripts/dev.sh` sets only it.
- Memory: `memory.engine = "ir"` ranks `wsx memory search|recall`, `wsx chat search` and the records an owner message gets with the `ir` command; without `ir` the built-in answers with a notice.
- Tasks: an owner message that starts with `/new <name>` forks into a new chat.
- Tasks: `wsx project stop` stops every chat turn and running task of a project in one call, with no model turn; no chat takes a turn and no agent opens, adds to or lands a task until the owner's next message.
- Tasks: `tasks.contracts` names the files of decided behavior; a land that changes one of their lines needs the owner, and one that only adds lines lands with a note.
- Tasks: `tasks.land.mode: pr` lands a task by pushing its branch and opening its pull request with `gh`.
- Tasks: the hourly prune removes an entry of a checkout's `.work` that nothing changed for `tasks.prune.scratchDays` (default 3, 0 off), such as mock images and old run folders, and posts a `pruned:` line.
- TUI: from 130 columns the chat has a rail of chats (`^g` gives it the keys); a `#N` in a message opens that task beside the chat; `⌥Enter` starts a new line; a mermaid block is drawn as a Unicode diagram when it fits.
- Web: a chat's `⋯` renames the chat and its lead, and the main chat's its lead, in a sheet from the bottom.
- TUI: `-` in the chat folds the items under it to one line of counts (`▸ 2 ask you · 12 to check  (-) show`) and shows them again; each chat keeps its fold until `wsx chat` ends.

### Changed

- A task is one thread with where it stands on top. The web's Tasks list, task page and To check sheet are gone, and the TUI's `t` tasks popup: `T` lists the threads.
- Web: no push for a chat or thread that is open on the device; a thread you do not have open now pushes also while its project's chat is open.
- Chats: each answer the lead gives shows where your message was written, in its thread or the main chat. A message answered elsewhere says where, with a link. A Reply quotes the one bubble you picked, and shows it over the composer; typing in a thread quotes nothing (To check items close by Reply, `p` or `f`). A message with no quote answers only a question in its own place.
- Chats: every reply of the lead that says something is a bubble, also a short one after events, and marks its thread unread; from a turn of only events it pushes only when it asks you something.
- Chats: existing logs are rewritten once to store each message's place and quote; the originals stay as `log.jsonl.pre-places`.
- Chats: an unanswered message of yours says `Waiting` or `Read` (web and TUI), the typing dots show in every thread and chat the running turn answers, a thread reads `Lead working` until each of your messages in it is answered, and the web Threads pill and Home rows count every open thread, in colour only on your turn.
- Chats: Reply on a message (web double tap, terminal `r` on a question or To check item) opens that message's thread with the message line in it; what you write there and the lead's answer stay in it, and the chat's own message line writes new messages only. The session chat keeps its quote Reply.
- Tasks (web and TUI): a task reads *Your turn*, *In progress*, *Stopped* or *Live* (deployed where the project has a deploy command, else landed), and a thread *Your turn*, *Lead working* or *Done*. For you counts one row for each thread that waits on you, and an approval of a task is in that task's thread.
- Tasks: a task that cannot go on (blocked, failed, a plan, an interrupted turn, any later stop) goes to its chat first; you see it once the chat has tried, with *Try again* and *Close it*. A usage limit is no longer your turn, a question of a task that waits for another reaches its chat, and a *Fail* with no note starts a turn of its chat.
- Chat (web and TUI): a skill of yours stands out in a message and in the message line, and reads `/<name>` where it was written `owner:<name>`; `wsx project workflow show` prints it so, and `workflow step` takes `/<name>`.
- Tasks: every worker and chat has all of the owner's skills with no config, as names in its instructions whose `SKILL.md` it reads itself; `tasks.skills`, `tasks.skillsOnly` and `task new --skills` are removed.
- Tasks: a chat's `wsx task close --discard` needs no approval. What a close drops (commits, uncommitted files) is first kept under `refs/wsx/dropped/` for `tasks.prune.droppedDays` (default 14), and the answer says how to restore it. A chat never closes a task on `hand`.
- Tasks: the trusted lead works as a plain session does: it edits, builds, tests and commits in the main checkout, reads the project's `CLAUDE.md` and `AGENTS.md`, runs any `wsx` command (`wsx session delete`, ...) and stops any process by its pid; only a push still goes through `wsx project push`. It does the owner's line of work itself and hands a branch of it to a task. Other chats are unchanged.
- Tasks: a chat's `wsx task new` is refused when it names no `--files`, or when its `--files` meet the main checkout's uncommitted files or an open task's files; the refusal names them and says to `add` to that task or wait for it with `--after`. The owner's own `new` is not judged.
- Home (web and TUI) lists chats newest message first; a need no longer lifts a row. The For you row on top and each row's count still show the needs.
- Web: a session's chat draws its messages as the project chat's bubbles: yours on the right, the agent's in a box on the left, the time under each run. Themes style `.bubble` (was `.message`).
- Web: a session's chat shows a compaction summary closed to its label; a tap opens it.
- Web: a session's chat has the project chat's composer: the same card, drawn by one component (`ComposerBox`).
- Web: talk with another lead or chat is a card edged in that chat's color, with its newest message's first line, instead of a grey `Talked to` line folded among the event lines. A session's model shows as the project chat's tag.
- Names: the main chat's agent is the **lead** on every screen, help line and doc. This includes "Lead chat" on `m` and the notification switch "A chat needs me". The `--to manager` alias and the `task manager-host` argv keep their names.
- CLI: `wsx task` splits by what a command acts on. `wsx chat` talks and decides, `wsx task` keeps one task's life, `wsx project` holds the code side. An old form such as `wsx task say` is refused with its new one.
- Config: `tasks.manager` is split into `tasks.chats` and `tasks.lead`; a project that still has `tasks.manager` is refused with the new keys named.
- Tasks: wsx no longer makes a chat named after each repo; a repo gets a chat only when one is asked for (`wsx chat new`, the web's New chat, `/new`). The main chat (`wsx chat main <chat>`) hears routine results and tasks no open chat owns.
- Tasks: a project's lead runs one task per goal and opens no chat on its own; closing a chat the owner's `/new` opened before it owns a task undoes the fork. Chats no longer split a goal into a task per area.
- Tasks: wsx's Claude agents start no subagents (`Agent` is a disallowed tool); on 2026-11-28 subagents were 80% of the workers' tokens.
- Tasks: a task or chat keeps its own agent for life; a usage limit or failed sign-in is waited out on it. A failed sign-in pushes once, not on each retry. `tasks.agent.fallback` and `tasks.agent.maxWaitMinutes` are refused; `tasks.chats.standIns` names the stand-in agents.
- Tasks: every chat has the same capabilities, from one table that the broker and the agents' instructions are built from.
- Tasks: a task's events reach the chat at once without starting a turn. A worker that is blocked or asks on a chat's task wakes that chat, which answers or asks you; from the third stop you decide. A plan waits under *For you*, pushes and reminds after 4 h. A run the worker's boundary refuses is no reason to block: it uses `check-run` or names what is unproved.
- Tasks: a worker that needs its own `check-run`'s answer returns `waits_on` (was `paused`); a wait whose run is gone is logged as an `orphan` and waits on you. The "Paused" status is gone; a task that was paused reads as waiting for your answer.
- Tasks: a ready task under auto land with checks gets a review job (a fresh read-only agent) instead of the lead's review; after 2 rounds of changes, or with no verdict, the owner lands it. A task with no checks, or with `land.auto: false`, waits for the owner, also one the lead created.
- Tasks: a chat's fresh conversation after a rotation gets the owner's answers to its questions (newest 30, within 8 KiB).
- Tasks: one scheduler (`docs/design/scheduler.md`) starts heavy runs and worker turns by load, RAM, disk and PTYs, with up to 3 scenario rounds at once.
- Tasks: a task whose checks wait in a queue shows as *Waiting* (`queued 12 min`).
- Tasks: the build folders of idle task copies are removed (`tasks.warmCopies`, `tasks.dropIdleHours`, and when disk is low); a check failure shared by tasks reaches the main chat.
- Tasks: a revision's report lists the `assert` lines it removed or changed.
- Release: `scripts/release.sh` refuses a version whose CHANGELOG.md section is over 20000 bytes.
- Web: on a phone the chat's top row is back, the name and ⋯, which holds Find in chat, Panels and Shell.
- Web: screens are built from one set of components and one button system (36 px drawn, 44 px hit box); the lead reads "<project> lead"; the `@` list shows each chat's goal.
- Web: Add project lists the git repositories under the host's home and says what a folder is before Add.
- Web: a click outside a chat's folder sheet closes it.
- Search: `wsx chat search` and `wsx memory search` answer with one hit type and rank with one routine; an owner message gets the top 5 `rule` and `fact` records of the project's memory. `chat search --json` hits also carry `slug`, `scope`, `path`, `status` and `excerpt`, and `memory search` transcript hits `line`.
- Tasks: a worker that needs its own `check-run`'s answer returns `waits_on` (was `paused`): the task waits on the run, which is no need of yours, and the answer, pass or failure, is the worker's next turn. A `waits_on` with no run out, or a wait whose run is gone, is logged as an `orphan` and waits on you (the web task log shows "Waiting for you" with the reason); the chat that owns the task hears it first. The "Paused" status is gone; an older task that was paused reads as waiting for your answer.
- Desk: a worker that is blocked or asks a question on a chat's task wakes that chat, which answers it with `wsx task add` or asks you; from a task's third stop you decide. A run the worker's boundary refuses (a nested sandbox, `ps`) is no reason to block: it runs a declared scenario through `wsx task check-run`, or names what is left unproved.
- Names: the main chat's agent is the **lead** on every screen, help line and doc ("Lead chat" on `m`, "A chat needs me" for the notification switch, "Chats" in usage); text about any chat says "its chat". The `--to manager` alias, stored log fields and `task manager-host` keep their names.
- CLI: `wsx task` splits by what a command acts on. `wsx chat` talks and decides (`say`, `read`, `new`, `list`, `close`, `main`, `goal`, `rename`, `search`, `approve`, `deny`, `dismiss`, `checkin`, `lead`, `ledger`); `wsx task` keeps one task's life (`new` to `land` or `close`); `wsx project` holds the code side (`add`, `push`, `sync`, `commit`, `deploy`, `release`, `deployed`, `check`, `run`, `routine`). An old form such as `wsx task say` is refused with its new one. Agents run all three through their host.
- Config: `tasks.manager` is split into `tasks.chats` (`adapter`, `model`, `eventModel`, `effort`, `rotateTokens`, `recapMinutes`, and `fallback` as `standIns`) and `tasks.lead` (`name`, and `leadModel` and `leadRotateTokens` as `model` and `rotateTokens`). A project that still has `tasks.manager` is refused with the new keys named; rename the block.
- Memory: `memory.engine = "ir"` in the global config ranks `wsx memory search|recall` and the records an owner message gets with the `ir` command (BM25, Korean through the owner's `ko` preprocessor), over a corpus wsx writes from the records and transcripts and an index in wsx's own state; without `ir` the built-in answers with a notice. `wsx task search` ranks with it too.
- Tasks: a task or chat keeps its own agent for life. A usage limit or a failed sign-in is waited out on it and its conversation resumes; no fallback takes over a running conversation, and a new task starts on its own agent. A task waiting on a failed sign-in now pushes once per failure (not on each 5-minute retry), since only the owner can fix it; a chat whose sign-in works again gets the held messages in full. `tasks.agent.fallback` and `tasks.agent.maxWaitMinutes` are refused with the reason; `tasks.chats.standIns` names the stand-in agents only. A task or chat an earlier wsx left on a fallback is not moved back: a task runs on the agent in its record, a chat on its configured agent.
- Tasks: a chat's fresh conversation after a rotation gets the owner's answers to that chat's questions (the newest 30, within 8 KiB), not only the last 8 exchanges, so an answer given early in a long job survives; a rule the owner states without being asked still needs the chat to note it.
- Tasks: `tasks.lead.model` and `tasks.lead.rotateTokens` set the lead's own model and size limit (unset, the chats'); chats with a goal keep the manager's model and limit, and the web and TUI show the model the lead runs on.
- `WSX_HOME` holds all of wsx's own folders (config, web sites, plugins, state, cache) for a second wsx on one machine. `scripts/dev.sh` sets only it and leaves `HOME` alone, so the dev instance's agents keep their own sign-in (a dev lead said "Not logged in").
- Web: on a phone the chat's top row is back, the name and ⋯; Find in chat, Panels and Shell are items of ⋯.
- Web: screens built from components (the Screens boards): one segmented control for the rail's screens, Settings sections and usage and panel tabs; rounded list rows on Home; one list box for the composer's lists, Add project and the list over the composer; the model as a tag; the rail on the surface.
- Web: the lead reads "<project> lead" on its Home row and in its chat's top row, as its replies already did.
- Web: Add project lists the git repositories found under the host's home, newest first, and a typed path's folders, in the composer's list (the TUI's `p` list, now one copy in wsx-core). Before Add it says what the folder is (branch, worktrees) and where it will show, or why it cannot be added. From New chat it goes back with the new project chosen.
- Web: one button system: every button, icon button, tab, segment and filter draws 36 px (28 px for `.button-sm` row actions) inside a 44 px hit box, with a 10 px radius (8 px small), smaller padding and type and its focus ring on the drawn shape (`size-key-sm`, `radius-key-sm`, `space-key-sm`, `size-icon-sm`). The fill now covers only the drawn shape: it covered the whole 44 px box. Variants: secondary, primary, quiet, danger. For you rows keep the title on one line, the actions in one column whose last buttons line up, and the refusing action quiet; the composer's pills end on the send button's bottom line, and a reply's quote sits inside the composer box. The `@` list shows each chat's goal.
- Tasks: `tasks.router.model` (off by default) lets a small model add the `@<chat>` or `/new <name>` prefix to an owner message that has none; when unsure it leaves the message where it was written.
- Tasks: `tasks.roles` names the areas of a large repo; `wsx task chat new <name> --role <role>` opens a chat that owns the role's paths and runs on its agent.
- Tasks: `tasks.contracts` names the files of decided behavior; a land that changes one of their lines needs the owner, and one that only adds lines lands with a note.
- Tasks: `wsx task say --uses <dependency>` sends one message to the lead of every registered project whose lockfile or manifest names that dependency.
- Tasks: `tasks.land.mode: pr` lands a task by pushing its branch and opening its pull request with `gh`, instead of moving the default branch.
- Tasks: the repo service keeps the build folder of the 8 newest task copies (`tasks.warmCopies`) and removes it from a copy idle 24 hours (`tasks.dropIdleHours`), at any free disk.
- Tasks: an owner message that starts with `/new <name>` forks into a new chat, and one that starts with `@<chat>` goes to that open chat, of any project; the chat it was written in takes no turn on it and notes where it went.
- Tasks: a check failure shared by tasks reaches the main chat as an event that starts no turn; adds dropped at a land go to the chat that owns the task.
- Web: a click outside a chat's folder sheet closes it with no change, as Escape does.
- Tasks: a project's main chat with no goal is its lead. It forks every message that asks for work into a new chat with `wsx task chat new <name> --brief --owner-said <id>`: the new chat starts on the owner's own message, its goal the message's first line, and both chats show the fork. Closing the new chat before it owns a task undoes the fork, with no hand-back.
- TUI: from 130 columns the chat has a rail of chats on its left (the manager, the open chats with their counts, For you). `^g` gives it the keys; `Enter` opens a chat. With a task open, `tab` goes chat, task, rail.
- TUI: `⌥Enter` in the chat's message line starts a new line; the line grows to 5 rows.
- TUI: a `#N` in a chat message is a link. `Enter` opens that task beside the chat (from 120 columns; narrower, it fills the pane) with its detail and actions; `tab` moves the keys between the chat and the task, and `Esc` closes it.
- TUI: a mermaid block in the chat is drawn as a Unicode diagram, coloured by part, by Pi's renderer (`lovely-mermaid`); a left-to-right flowchart too wide for it is drawn top to bottom. One that does not fit or does not fully parse is, in the chat, one link, `▸ diagram not drawn`, which says why (`Enter` shows its source).
- Tasks: a ready task under auto land with checks gets a review job instead of the manager's review. Its host starts one fresh agent of the manager's settings (role `reviewer`, read-only on the working copy) with `wsx task review`'s text and `report.md`; it answers `land`, and the host lands, or `changes` with at most 10 findings, which go to the worker as a turn. After 2 rounds of changes, or with no verdict, the owner lands it. The log has `review{revision, round, verdict, findings, agent, usage}` (its spend counts as the task's `review` part), and the status reads "Ready, under review". A task without checks, or with `land.auto: false`, waits for the owner, also one the manager created. See docs/tasks.md "Review".
- Tasks: a task's events start no manager turn. They reach the chat at once and its agent with its next turn. A plan and a paused task are the owner's: they show under *For you*, push, and remind after 4 h ("Plan ready, waiting for you", "Paused, waiting for you").
- Tasks: a revision's report lists the `assert` lines it removed or changed ("Edited test checks", at most 10), so a change that passes by editing its tests shows at review.
- Release: `scripts/release.sh` refuses a version whose CHANGELOG.md section, which becomes the GitHub release body, is over 20000 bytes. 0.43.0's was 122,669. CHANGELOG.md keeps a summary of 0.43.0, and releases 0.40.4 and older moved to `docs/changelog-archive.md` without their commit links, nearly all of which no longer resolve.
- Tasks: wsx no longer makes a chat named after each repo. A repo gets a chat only from `wsx task chat new` or the web New chat; registering it, starting its service or an event makes or opens none. The old home chats stay as plain chats. The repo's main chat is the owner's choice (`wsx task chat main <chat>`; `chat new` sets it for the first chat of a repo): it hears routine results, tasks no open chat owns and a hand-back. With none, those wake nobody and the tasks still show in the ledger. Every chat, the main one too, can be closed.
- Search: `wsx task search` and `wsx memory search` answer with one hit type and rank with one routine. An owner message no longer gets note lines from a second ranker (`notes::matching`); it gets the top 5 records of kinds `rule` and `fact` of the project's memory, found by the same search as `wsx memory search`. `task search` JSON hits also carry `slug`, `scope`, `path`, `status` and `excerpt`; `memory search` transcript hits carry `line`. The first 10 refs of 30 fixed queries are unchanged; no reindex is needed.
- Tasks: one scheduler (`wsx_core::task::schedule`, `docs/design/scheduler.md`) decides when a heavy run starts on this Mac. The scenarios lane runs up to 3 scenario rounds at once while the load per core, free RAM and free disk allow it; waiting runs go by urgency (a land's checks, a task another task waits for, the owner's tasks, the rest). A run also waits while the Mac has fewer free PTYs than a run needs (`waiting for PTYs: <free> free, a run needs ~<n>`). A worker turn starts through the same rule (status `load`: it waits while the load per core is over the start limit, one turn a minute, in order of urgency).
- Tasks: when free disk is under `tasks.minFreeGb` the host first removes the build folder of the project's task copies that nothing built in for 30 minutes (longest idle first) before it makes a task wait, and the repo service does the same each hour below 15 GB free. A cleaned copy builds again in its next check.
- Tasks: stopping an agent also stops the processes descended from it, found by parent pid before the first signal. On macOS 26 the system gives no environment for Apple system binaries (`/bin/zsh`, `/bin/sleep`), so the `WSX_AGENT_TREE` mark missed a tool shell that Claude started in a session of its own.
- Tasks: every chat has the manager's capabilities. What a role runs in another project (`-p <other>`, `say --from-chat`) is one table in `wsx_core::task::policy`; the broker, `wsx task new` and the instructions an agent reads are built from it, so a prompt no longer promises what wsx refuses. A chat's `wsx memory add --source msg:<id>` now reads that chat's own log, not the first chat's.
- Tasks: a task whose checks wait in a queue (the machine's check slot) is in *Waiting*, held by `queue` (`status.waits_on`), and its row says `queued 12 min`; *Moving* means an agent turn or a check that runs now.

### Removed

- Web: *Usage* and *Files* in a chat's ⋯ menu, with the one-project Usage sheet. Settings > Usage shows every project; file links, panel cards and Projects still open Files.
- The project overview: the web's *Overview* sheet, the TUI's `o`, the lead's `overview.md` and its size check. `wsx project deployed` still gives the last deploy and release, and a failed one's output.
- Pi: the lean runner gets `PYGMALION_POLICY` and `PYGMALION_POLICY_SHA256` and its `pygmalion` refusals reach the task's log; Projp's Goal Run support is gone, and with it exchange receipts, which no bundled integration sends: `wsx agent exchange-receipt`, `agent report --exchange-receipts`, `delivery_sha256` and `exchange_input_binding`; a saved `completed` or `request_bound` exchange loads as `done_observed` or `pane_lifecycle`. Run `wsx agent install pi` to update the Pi integration (version 22).
- Tasks: `wsx task preview` and `tasks.preview`, with the web's *Try* and the TUI's `T`; a config that still sets `tasks.preview` loads with an "unknown keys ignored" warning. A preview is designed again in `docs/design/orchestration.md`.
- Scripts nothing ran (no CI job, config, release or scenario script called them): `bench-manager.py`, `test-agent-context.py`, `test-ui-state.py` with its `rendered_output_probe` and `terminal_owner_probe` helpers, `web-real-agent-check.py`, `test-pi-native.py`, `pi-native-fixture.mjs`, `test-agent-reporter.py`, `test-agent-reporter.mjs`, `test-pi-agent-status.mjs`, `runner-proof.py`, `local-model-proof.py`, `local-model.sh` and `render-ansi.mjs` (with its capture calls in `runtime-smoke.py`).
- Tasks: `wsx task preview` and `tasks.preview` (a tailnet link to try a task, unused in 30 days), with the web's *Try* and the TUI's `T` in a task's detail. A config that still sets `tasks.preview` loads with an "unknown keys ignored" warning. A preview is designed again for the orchestration's workbenches (`docs/design/orchestration.md`).
- Tasks: the hidden `wsx task handback <n>`; run `wsx task hand <n> --back`.
- Tasks: `tasks.manager.reviewMinutes` and the "waits on the manager" stall.
- Tasks: `wsx task widths` and the lane width that check-run records carried (both unreleased); old log lines with `width` still load.
- Tasks: `tasks.manager.reviewMinutes` and the "waits on the manager" stall, which the review job replaces. A config that still sets it loads with an "unknown keys ignored" warning.
- Web terminal: the 2.4 MB ttf fallback of the symbols font; the page loads only the woff2.
- Tasks: `wsx task check-run --part` and the hidden `wsx task slot`, `wsx task reap` and `wsx task touched-scenarios`; their only callers were the removed scenarios and deploy scripts. A scenario never goes to GitHub Actions: with the disk low it is refused like a check.

### Fixed

- Web: on iPhone, Safari's back (swipe and button) does what the page's Back does: it closes an open dialog, image, sheet or thread first, then goes to the screen Back leads to; in Files it leaves one folder at a time. A link or notification opened in a window with an earlier page needs one tap first.
- Web: scrolling a thread or a chat no longer judders or catches when the page updates during a flick or a bounce.
- Chats: your Reply on a To check item is shown as you typed it, without `To check <id> replied:` ahead of it; existing logs are rewritten once.
- Tasks: a stopped task stays stopped when its host restarts.
- Web: *Jump to latest* and *N new* tapped while the chat still scrolls (a finger drag, or the momentum of a flick) take you to the newest message and keep you there; the button no longer comes back.
- Tasks: a Claude token that expires no longer fails a task or chat turn. Inside the agent boundary the new token cannot be saved to the keychain, so the host refreshes it outside and sends the turn again; you are asked to sign in only when that does not help.
- Web: a task that waited for you after you answered it showed twice in its chat, in place of the line that said it got the answer.
- Web: after you answered a task and it waited for you again, its chat showed it twice, and the line saying it got the answer was gone.
- Tasks: when a chat asked another chat something for the owner, its reply passing the answer on was a muted line. It is now a bubble: the answer is logged with `for_owner`, the owner messages of the turn that asked, and `wsx chat read --json` lists the `bubbles`.
- Tasks: a chat host that had just started could be closed by the cleanup pass of a repo service starting beside it, so the owner's message waited with no answer. wsxd listed a new session as exited until its program ran.
- Deploys: when a deploy or release fails or is killed, what it left in its copy's `.work` (a test's diagnostics) is kept at `<main checkout>/.work/<copy's name>` (with `-<unix ms>` added when that name is taken), named at the end of its output, instead of going with the copy. A run copy no longer gets the main checkout's `.work`.
- Tasks: a command a chat's agent runs at once with `--owner-said` is no longer refused with "no chat turn runs": the turn's messages are logged as delivered before the agent gets them.
- Web: a text file a message carries (a `.patch`, `.md`, `.rs`, ...) opens in a reader over the chat, markdown rendered and code colored, instead of a download link that left the iPhone home-screen app with no way back. The files page reads code colored too, with Edit for the editor.
- Web: Send now was refused with "Claude's input line is not empty" when the line showed only Claude's grey suggestion, or text a person typed. Now the suggestion counts as empty, and typed text is stashed with Ctrl+S and comes back after the message is sent.
- Tasks: the prune posts each `pruned:` line when its action ends, not when the whole sweep ends, so a later step that stalls no longer holds back what was already done; a wsx update restarts the service only after a running sweep.
- Tasks: a land or close no longer kills a process running from the task's copy or removes the folder under it (kaos #14's detached jobs died so). The folder and branch stay until those processes end, then the repo service's pass removes them; the task's log records `copy_held` once and the main chat hears of it once, also when the repo service ends before the line went. `task close --json` has `copy_held` in place of `processes_stopped`. A process that outlived an open task's already removed copy is still recorded before it is stopped.
- Web: a session chat shows a skill's slash command (`/develop`) as typed; Claude Code 2.1.331 saves its tags in the other order, which the chat did not read as a command.
- Web: a session chat's message to an idle Claude no longer waits and fails with "editor_unavailable" after a wsx update: wsxd keeps the terminal title through a live handoff, and finds Claude's editor under its footer rows when there is no title.
- Web: Back right after a task link (a notification) opened its sheet could put the sheet back over the chat; it now closes it.
- Web: a new line in a chat's composer no longer moves the conversation. At the end of the chat with the keyboard up, the last message stays its normal gap above the composer.
- Web: a long quoted line over the composer ends in an ellipsis inside the card; its × stays inside the border.
- Tasks: a chat's reply that answered several messages showed a raw `> message <id>` line for each answer after the first; each is now that message's quote line.
- Web: a quiet reply that came while the page was open showed as a message carrying another reply's Needs you tags; a pending approval now tags only the reply that asked it.
- Tasks: starts of a chat's host or a repo's service that come at once start one host. Before, each extra one lost the socket, exited, and stayed as a dead `task-repo-<id>-N` session that no cleanup found (39 in one repo).
- Tasks: a task host that restarted while its task waited for disk or load left the task stuck; it is now an orphan the owning chat hears.
- Tasks: `wsx task hand` during a step with checks of an earlier result still running no longer lets them end the hand.
- A chat's `wsx memory add --source msg:<id>` reads that chat's own log, not the first chat's.
- Landing: two tasks that land at once no longer leave one stopped with "Not possible to fast-forward".
- Context rotation: a worker conversation rotates only between turns, so a fresh conversation never gets an earlier rotation's notes as current.
- Web chat: the reader's place holds when rows leave the top of a long chat or when a row changes before the scroll event.
- Tasks: stopping an agent also stops its descendant processes.
- Tasks: `wsx task -p <project> host ...` from an agent is refused like `wsx task host ...`.
- Web terminal: the symbols font's woff2 has its 4-byte padding; without it CoreText, Apple's font reader, refused the file. The 2.4 MB ttf fallback is gone. The repository's vendored Ghostty and `portable-pty` trees keep only what the build reads.
- Web terminal: the symbols font's woff2 has its 4-byte padding; without it CoreText, Apple's font reader, refused the file.
- Tasks: a task host that restarted while its task waited for disk space or the load kept the wait with nothing to end it, so the task never moved again. It is now an orphan: the chat that owns it hears it, then it waits on you.
- Tasks: `wsx task hand` during a step that started while an earlier result's checks still ran: those checks could end the owner's hand by making the task ready or failed. A hand now ends every source of work as a stop does, and `--back` runs the checks again.
- Landing: two tasks that land at once no longer leave one stopped with "Not possible to fast-forward". A task whose fast-forward fails because another task landed first rebases onto the new tip and checks again, as docs/tasks.md "Landing" step 3 says.
- Context rotation: a worker conversation past `rotateTokens` rotates only between turns, and the notes a fresh conversation gets are from that rotation or none. A handoff request sent into a running turn raced the turn's end: the turn's own result could be taken as the notes, and with no new notes the fresh conversation got an earlier rotation's notes as current, which were also stored in memory again.
- Web chat: a reader at the end of a chat longer than 60 rows stays at the end when a reply comes. The oldest shown rows that left the top moved the log up by their height when the rows that came in had the same height.
- Web chat: a reader who scrolls up while a row changes, before the scroll event comes, keeps the place; the hold at the end no longer pulls them back (one test of who moved the log, `readerMoved` in lib.js).
- Tasks: an agent's `wsx task -p <project> host ...` (a flag before the hidden host command) is refused like `wsx task host ...`.
- Web: a tap on a notification about a chat or a thread opens it, not Home.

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
