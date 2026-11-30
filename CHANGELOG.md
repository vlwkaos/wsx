# Changelog

Releases before 0.43.0 are on [GitHub Releases](https://github.com/vlwkaos/wsx/releases) and in git history.

## [Unreleased]

### Added

- `wsx project add <git url>` clones and registers a project without a folder named: into the current project's folder, else the folder that holds the most projects, else `~/ws`.
- `WSX_HOME` holds all of wsx's own folders (config, web sites, plugins, state, cache) for a second wsx on one machine; `scripts/dev.sh` sets only it.
- Memory: `memory.engine = "ir"` ranks `wsx memory search|recall`, `wsx chat search` and the records an owner message gets with the `ir` command; without `ir` the built-in answers with a notice.
- Tasks: an owner message that starts with `/new <name>` forks into a new chat.
- Tasks: `wsx project stop` stops every chat turn and running task of a project in one call, with no model turn; no chat takes a turn and no agent opens, adds to or lands a task until the owner's next message.
- Tasks: `tasks.contracts` names the files of decided behavior; a land that changes one of their lines needs the owner, and one that only adds lines lands with a note.
- Tasks: `tasks.land.mode: pr` lands a task by pushing its branch and opening its pull request with `gh`.
- Tasks: the hourly prune removes an entry of a checkout's `.work` that nothing changed for `tasks.prune.scratchDays` (default 3, 0 off), such as mock images and old run folders, and posts a `pruned:` line.
- TUI: from 130 columns the chat has a rail of chats (`^g` gives it the keys); a `#N` in a message opens that task beside the chat; `⌥Enter` starts a new line; a mermaid block is drawn as a Unicode diagram when it fits.

### Changed

- Home (web and TUI) lists chats newest message first; a need no longer lifts a row. The For you row on top and each row's count still show the needs.
- Web: a session's chat draws its messages as the project chat's bubbles: yours on the right, the agent's in a box on the left, the time under each run. Themes style `.bubble` (was `.message`).
- Web: a session's chat has the project chat's composer: the same card, drawn by one component (`ComposerBox`).
- Web: talk with another lead or chat is a card edged in that chat's color, with its newest message's first line, instead of a grey `Talked to` line folded among the event lines. A session's model shows as the project chat's tag.
- Names: the main chat's agent is the **lead** on every screen, help line and doc. This includes "Lead chat" on `m` and the notification switch "A chat needs me". The `--to manager` alias and the `task manager-host` argv keep their names.
- CLI: `wsx task` splits by what a command acts on. `wsx chat` talks and decides, `wsx task` keeps one task's life, `wsx project` holds the code side. An old form such as `wsx task say` is refused with its new one.
- Config: `tasks.manager` is split into `tasks.chats` and `tasks.lead`; a project that still has `tasks.manager` is refused with the new keys named.
- Tasks: wsx no longer makes a chat named after each repo; a repo gets a chat only when one is asked for (`wsx chat new`, the web's New chat, `/new`). The main chat (`wsx chat main <chat>`) hears routine results and tasks no open chat owns.
- Tasks: a project's lead runs one task per goal and opens no chat on its own; closing a chat the owner's `/new` opened before it owns a task undoes the fork. Chats no longer split a goal into a task per area.
- Tasks: wsx's Claude agents start no subagents (`Agent` is a disallowed tool); on 2026-11-28 subagents were 80% of the workers' tokens.
- Tasks: the lead runs on `tasks.lead.model` (default `sonnet` on Claude) and rotates past `tasks.lead.rotateTokens`.
- Tasks: a task or chat keeps its own agent for life; a usage limit or failed sign-in is waited out on it, and one already on a fallback returns to its own agent. A failed sign-in pushes once, not on each retry. `tasks.agent.fallback` and `tasks.agent.maxWaitMinutes` are refused; `tasks.chats.standIns` names the stand-in agents.
- Tasks: every chat has the same capabilities, from one table that the broker and the agents' instructions are built from.
- Tasks: a task's events reach the chat at once without starting a turn. A worker that is blocked or asks on a chat's task wakes that chat, which answers or asks you; from the third stop you decide. A plan waits under *For you*, pushes and reminds after 4 h. A run the worker's boundary refuses is no reason to block: it uses `check-run` or names what is unproved.
- Tasks: a worker that needs its own `check-run`'s answer returns `waits_on` (was `paused`); a wait whose run is gone is logged as an `orphan` and waits on you. The "Paused" status is gone; a task that was paused reads as waiting for your answer.
- Tasks: a ready task under auto land with checks gets a review job (a fresh read-only agent) instead of the lead's review; after 2 rounds of changes, or with no verdict, the owner lands it. A task with no checks, or with `land.auto: false`, waits for the owner, also one the lead created.
- Tasks: a chat's fresh conversation after a rotation gets the owner's answers to its questions (newest 30, within 8 KiB).
- Tasks: one scheduler (`docs/design/scheduler.md`) starts heavy runs and worker turns by load, RAM, disk and PTYs, with up to 3 scenario rounds at once. Scenarios run on this machine, and go to GitHub Actions only when it cannot run them or an urgent run would wait longer than a CI round. `wsx task slot <command>` replaces `scripts/check-slot.py`.
- Tasks: a task whose checks wait in a queue shows as *Waiting* (`queued 12 min`).
- Tasks: the build folders of idle task copies are removed (`tasks.warmCopies`, `tasks.dropIdleHours`, and when disk is low); a check failure shared by tasks reaches the main chat.
- Tasks: a revision's report lists the `assert` lines it removed or changed.
- Deploy: wsx's deploy gate also runs the scenarios that the change since the last good deploy touches.
- Release: `scripts/release.sh` refuses a version whose CHANGELOG.md section is over 20000 bytes.
- CI: the `web` scenario's `chat` part runs on Ubuntu, its `tasks` part on macOS.
- Web: on a phone the chat's top row is back, the name and ⋯, which holds Find in chat, Overview, Panels and Shell.
- Web: screens are built from one set of components and one button system (36 px drawn, 44 px hit box); the lead reads "<project> lead"; the `@` list shows each chat's goal.
- Web: Add project lists the git repositories under the host's home and says what a folder is before Add.
- Web: a click outside a chat's folder sheet closes it.
- Search: `wsx chat search` and `wsx memory search` answer with one hit type and rank with one routine; an owner message gets the top 5 `rule` and `fact` records of the project's memory. `chat search --json` hits also carry `slug`, `scope`, `path`, `status` and `excerpt`, and `memory search` transcript hits `line`.

### Removed

- Tasks: `wsx task preview` and `tasks.preview`, with the web's *Try* and the TUI's `T`; a config that still sets `tasks.preview` loads with an "unknown keys ignored" warning. A preview is designed again in `docs/design/orchestration.md`.
- Scripts nothing ran (no CI job, config, release or scenario script called them): `bench-manager.py`, `test-agent-context.py`, `test-ui-state.py` with its `rendered_output_probe` and `terminal_owner_probe` helpers, `web-real-agent-check.py`, `test-pi-native.py`, `pi-native-fixture.mjs`, `test-agent-reporter.py`, `test-agent-reporter.mjs`, `test-pi-agent-status.mjs`, `runner-proof.py`, `local-model-proof.py`, `local-model.sh` and `render-ansi.mjs` (with its capture calls in `runtime-smoke.py`).
- Tasks: `wsx task preview` and `tasks.preview` (a tailnet link to try a task, unused in 30 days), with the web's *Try* and the TUI's `T` in a task's detail. A config that still sets `tasks.preview` loads with an "unknown keys ignored" warning. A preview is designed again for the orchestration's workbenches (`docs/design/orchestration.md`).
- Tasks: the hidden `wsx task handback <n>`; run `wsx task hand <n> --back`.
- Tasks: `tasks.manager.reviewMinutes` and the "waits on the manager" stall.
- Tasks: `wsx task widths` and the lane width that check-run records carried (both unreleased); old log lines with `width` still load.
- Tasks: `tasks.manager.reviewMinutes` and the "waits on the manager" stall, which the review job replaces. A config that still sets it loads with an "unknown keys ignored" warning.
- Web terminal: the 2.4 MB ttf fallback of the symbols font; the page loads only the woff2.

### Fixed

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
