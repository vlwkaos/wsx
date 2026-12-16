# Daemon live upgrade

A newer `wsx` replaces the running `wsxd` through a live handoff. The successor receives the PTY descriptors, the singleton lock and bounded terminal state, so shells and agents keep running. This file states what an open TUI does during that handoff.

## Protocol rule

`PROTOCOL_VERSION` changes only when an older client can no longer talk to the new daemon. Everything else is additive and leaves the number alone:

- A new request, field or event is announced by a `Capabilities` flag or by the daemon revision. A client checks that before it relies on the addition.
- A new field decodes with a default. A client ignores a field it does not know.
- A request the daemon does not know is answered with an error (`invalid_json`) on a matching and on a mismatched connection. The connection is not dropped.
- `DaemonPhase` and `ReplacementBlocker` decode an unknown value as `Unknown`, so a client can read the lifecycle of a newer daemon.

A real protocol change makes every open TUI of the old number leave or re-execute, so it needs a reason that the list above cannot serve.

## Who defers a handoff

Each TUI poll carries `TuiClientPresence.max_protocol`, the newest protocol that TUI can reconnect to, and `follows`, which says that the TUI re-executes into the installed wsx (see below). `handoff_blockers` in `crates/wsx-daemon/src/live_handoff.rs` defers a handoff only for:

- a TUI that sent no presence or `max_protocol` 0 (a release before this contract), and
- a TUI whose `max_protocol` is lower than the target protocol and that does not follow.

Such a TUI cannot talk to the successor, so it must quit first. A TUI at or above the target protocol stays attached. A TUI that follows replaces itself.

The daemon reads every `poll` this way, so a long-lived client that is not a TUI must send presence too. `wsx web serve` sends it with its own protocol and `follows` false (`crates/wsx-web/src/events.rs`): it cannot re-execute itself, and it reconnects by itself at the same protocol, so it does not defer a handoff.

The running daemon applies its own rule. A daemon older than revision 22 still waits for every TUI to quit. A daemon older than revision 25 does not know `follows`.

A deferred handoff stays pending in the daemon. When the last blocking TUI quits, its presence expires after three seconds and the daemon starts the handoff by itself. The notice in the waiting TUI and the output of `wsx daemon restart` say which window to quit and that sessions keep running.

## A starting TUI waits for the upgrade

A starting TUI asks once, before its first frame, whether a live upgrade is pending (`pending_upgrade` in `crates/wsx-core/src/runtime/client.rs`). A start that needs no upgrade opens as before. A daemon without live handoff also opens as before, because its upgrade restarts sessions.

When an upgrade is pending, the TUI shows the upgrade screen (`crates/wsx/src/ui/upgrade.rs`) and not the workspace: the old and new version and daemon revision, the number of running terminals, and the step.

| Step | What happens | Keys |
| --- | --- | --- |
| Upgrading wsxd | A worker runs the live handoff. The TUI then opens on the new daemon with the upgrade notice. | `q` quit |
| Waiting | A window blocks the handoff. The screen says which window to quit. The TUI asks again every second and opens when the daemon has upgraded. | `Enter` open on the old daemon now, `q` quit |

A handoff that fails rolls back in the source daemon. The client reads the rollback from the lifecycle (ready phase, no target, old revision) and stops waiting. The TUI then opens on the running daemon with a notice. It reads that daemon without requesting the handoff again.

CLI commands show no screen. They keep the one-line notice.

Before it hands off, the source takes the successor's executable only when it is a regular file owned by the same user or root, not group or world writable, and the build it was asked for (`validate_handoff_executable` in `live_handoff.rs`). The check does not depend on the version the source was compiled as.

## The successor is its own responsible process

`handoff::spawn_import` starts the successor with `wsx_core::process::spawn_detached`, as `wsx` starts a `wsxd`: its own session and, on macOS, `responsibility_spawnattrs_setdisclaim`, so the successor is no longer charged for privacy grants (Removable Volumes, Full Disk Access) to the process that started the old `wsxd`, an SSH login for one. The charge of a process is set when it is spawned: the first handoff after a deploy that adds this is made by the old code, and `wsx daemon restart` once afterwards moves the daemon over. [web-deploy.md](web-deploy.md) "Privacy grants for wsxd".

## A failed handoff

A rolled-back handoff records `last_handoff_error` in the lifecycle status (revision 32 and later): `unix_ms`, the `step` that failed (`validate`, `pause`, `export`, `spawn`, `send`, `publish`, `ready`, `ownership`, `commit` or `owned`) and the `error`. It also goes to the daemon's stderr, which is a log only where something keeps it; a daemon that `wsx` starts sends its stderr nowhere. `wsx daemon status` prints it as "Last handoff failed …", and `wsx daemon restart` names it in its error. An older daemon keeps no reason, so the client says "the running wsxd rolled back the handoff and did not say why".

A successor that exits before it takes the handoff ends the wait at once ("the new wsxd exited before it took the handoff (exit status: 3)") instead of after the 30-second timeout.

## A successor that dies

The commit moves the PTYs to the successor. The source waits for the successor's `owned` as long as the successor runs (up to 30 seconds). When the successor exits first, no other process reads the PTYs, so the source takes them back: it restores its process groups, readers and socket and keeps serving, with `last_handoff_error` step `owned`. A successor that runs but stays silent still counts as the owner, because two PTY readers would be worse. A source before revision 35 leaves after half a second, so a successor that exits later takes every session with it. Only a successor (`__wsx_handoff_import`) reads `WSX_HANDOFF_FAULT=after_commit`: it exits right after the commit.

## A stuck handoff

A rollback ends the handoff in every case (revision 35 and later). It resumes the readers, clears the target and serves again. A marker it cannot rewrite or a socket it cannot bind goes into `last_handoff_error` ("rollback could not …"), and the daemon binds the socket again each second until it can.

A source before revision 35 can fail to leave that state: it answers `daemon_replacing` for ever, with its sessions running inside it and unreadable, until it is stopped.

`wsx daemon stop --force` ends such a daemon. When the graceful stop is refused with `daemon_replacing` and no fresh marker is left, `Client::force_shutdown` in `crates/wsx-core/src/runtime/client.rs` asks the daemon once more on the socket and takes the pid of that connection's peer from the kernel (`LOCAL_PEERPID` on macOS, `SO_PEERCRED` on Linux). It signals that process only when it runs as the same user and its kernel start time matches the `started_unix_ms` the daemon reports in `LifecycleStatus` (at most 60 s before it, 2 s after). A reused pid or another process fails that test and is left alone, and the error says why. The client sends SIGTERM, then SIGKILL after 3 s, checks the process again before each signal, and waits until the socket refuses connections. It then leaves what a normal stop leaves: no socket and the marker `intentional`. The next wsx command starts a new wsxd. A plain stop still refuses, and a stop during a handoff with a fresh marker ends nothing.

A client of this build does not wait on it. When the daemon refuses with `daemon_replacing` and the handoff marker is missing or older than 35 seconds, `explain_stuck_handoff` in `crates/wsx-core/src/runtime/client.rs` replaces the message. The message names the daemon's version, when the handoff started, that its sessions still run inside it, and that `wsx daemon stop --force` ends them and starts a new wsxd. The code stays `daemon_replacing`, so a client that retries reconnects when a daemon serves again. The CLI prints it once. An open TUI shows it without the code as its disconnect notice, which grows to six lines for an error so the next step stays visible, and checks again each second.

## A failed automatic upgrade

A newer `wsx` upgrades the running daemon by itself. When that handoff rolls back and the running daemon speaks the same protocol, the newer `wsx` works with the running daemon (`Availability::UpgradeFailed`) instead of failing every command:

- The TUI and the CLI say "wsxd upgrade failed: <reason>; sessions keep running" and that `wsx daemon restart` tries again. The CLI prints it on one line; `--json` callers get no notice.
- The web server reads the same failure when it connects to `wsxd` and every 30 seconds. The page shows it as a notice that stays until dismissed (`docs/web-client.md` "Notices").
- A feature that needs the newer revision says so where it is used, through the capability and revision checks it already has.
- The failure is recorded in `<socket>.upgrade-failed` (`<epoch>|<target binary id>|<reason>`, owner-only). The client tries that upgrade again only for another daemon epoch or another target build, not on every command.

With a different protocol the client still fails, because it cannot talk to the running daemon.

## A TUI follows the daemon

A TUI records the file it was started from. When the daemon connection changes, and every 30 seconds, `crates/wsx/src/follow.rs` checks two facts:

1. The file at that path is now another file: a package manager replaced the install.
2. The running daemon is the `wsxd` beside that file. The packages ship both binaries together, so the installed `wsx` is the daemon's own release.

When both hold, the TUI saves its cursor, restores the shell's terminal modes and replaces its own process with the installed `wsx` (`exec`). The process ID and the terminal stay the same. The new process restores the selected row from the cache. `--followed-from` and `--follow-pane` carry what the cache lacks: the old version for the notice, and the pane that was open in Terminal mode. A window in chat mode (`wsx chat`) adds `chat` to the arguments, so the new process opens chat mode again, also behind a shell: leaving that shell goes back to the chat screen.

The TUI waits while a form, a prompt, a search, a pending operation or a half-typed prefix is open, and follows when that closes. In chat mode that is a form, a popup, a close waiting for `y` or an unsent message line, on Home or in the chat.

When the installed `wsx` cannot start, the TUI enters its terminal modes again, keeps running the old code and shows a notice. It does not try the same file again.

The start path is the path the shell resolved, for example the Homebrew link in `bin/`. A TUI started through a path that the upgrade deletes cannot follow. It keeps running, which is safe while the protocol number is unchanged.

## Restart and stop

`wsx daemon restart` requests a live handoff into the installed `wsxd`, also when it is the build that is running. `Request::PrepareHandoff.restart` permits the equal build; a request without it still needs a newer target. The command never falls back to a stop:

| Running daemon | Result |
| --- | --- |
| Advertises `Capabilities::daemon_restart` (revision 25 and later) | Handoff. PTYs, shells and agents keep running. |
| Older, installed `wsxd` is the same build | Refused with one sentence. Nothing is stopped. |
| A TUI blocks the handoff | Pending. It continues when that TUI quits. The command answers `deferred` at once. |
| The daemon is still recovering its saved sessions (`HandoffUnavailable` alone, at most 64 panes) | Pending. The command waits for the handoff the daemon starts by itself when recovery ends, up to 35 seconds, then answers `restarted`; after that it answers `deferred`. |

`wsx daemon restart` gives one answer for every caller (CLI, deploy script, release, test): `restarted`, `deferred` (the owner must act, or recovery outlasted the wait; the restart still continues by itself), `unsupported`, `not_running` or an error that names a handoff that rolled back. A caller does not ask again on `deferred`. A handoff can begin under the command, for example the pending one of an earlier `deferred`: it closes the listener, so a call reads EOF, `ECONNRESET`, a missing socket or `daemon_replacing`. `restart_with_binary` then waits for the marker (see "Transition marker") and asks once more, because `PrepareHandoff` for one target is idempotent.

`wsx daemon restart --if-needed` is the question "is the live wsxd the installed build?". It compares the `binary_id` of the lifecycle status with the installed `wsxd`. A match answers `current` and asks nothing. Otherwise it restarts as above, waits up to 60 seconds when only another TUI blocks, and exits non-zero with the reason on any other `deferred`, on `unsupported` and on a rolled back handoff. A refusal for too many panes names the counts: a handoff carries at most 64 running panes. `--close-exited` answers that refusal once: it closes the sessions whose panes have all exited (`wsx daemon close-exited`, `SessionClose` for each; a session with a live pane stays) and asks again. Exited panes do not count (see "Exited panes"); a wsxd from before that rule counts them, which is what `--close-exited` is for. `scripts/live.sh deploy` runs it last with `--close-exited`, and logs the closed count, the pid and the ptmx fds before and after, because `wsx web serve` never replaces wsxd and a client replaces it only for a newer daemon revision, not for a newer build of the same revision.

`wsx daemon stop` ends every program in every session. It refuses while a session has a running terminal, prints the number, and names `wsx daemon restart`. `--force` stops anyway. A daemon that cannot report its sessions also needs `--force`.

## Adopt

`wsx daemon adopt` moves wsxd into the caller's launchd context (docs/design/boot-without-login.md). It starts wsxd when none runs, then compares the daemon's `launch_context` (lifecycle status; `unknown` < `broken` < `headless` < `aqua`) with its own. When the caller's ranks higher, it sends `PrepareHandoff` with `restart` and `successor {socket, token}`: the daemon binds that socket, which must be an `h-<hex>.sock` beside its own socket or in the short socket folder, and the caller itself starts `wsxd __wsx_handoff_import <socket> <token>` with `spawn_detached`. The successor inherits the caller's bootstrap, and the daemon watches it by the pid the kernel names for the connection. The rest of the handoff is unchanged. A daemon without `Capabilities::caller_started_handoff` is first restarted the usual way.

A caller-started handoff is now or never: when a blocker defers it, the daemon restores the target it had before and keeps none for the caller (a blocker that comes after the `Stopping` answer ends the target too), and `adopt` exits non-zero, so the launchd job that ran it tries again. While a caller's successor is pending, any other `PrepareHandoff` is deferred with `pending_target`. After a restart `adopt` reads the daemon's `launch_context` again and exits 0 only when wsxd ends in a context at least as good as the caller's. The launchd jobs `dev.wsx.wsxd` (boot, every 60 s) and `dev.wsx.login` (each desktop login, then every 60 s) run it; launchd never owns wsxd.

## Who may stop or replace wsxd

wsxd decides this itself, from the kernel's peer of the connection (`peer::Peer`: `LOCAL_PEERPID`, then `sandbox_check`), so a caller cannot drop it as it drops `WSX_TASK_ACTOR`.

An agent under a wsx task boundary gets `sandboxed_peer` for **every** request: a command wsxd starts runs outside the caller's sandbox, and an agent's `wsx` commands go to its host.

- Every agent profile (`task/boundary.rs`) denies the Mach lookup of `AGENT_MARK` (`wsx.agent-boundary`), which nothing serves. wsxd asks `sandbox_check` whether the peer is denied it, and not denied every name (someone else's deny-by-default sandbox).
- This does not depend on the socket's path. A path rule in the profile would not hold: macOS hard-links a Unix socket, and Seatbelt matches paths.
- A peer that is already gone when wsxd asks counts as an agent: one can send its hello and leave the connection to a child.

Any other Seatbelt-sandboxed peer gets `sandboxed_peer` for:

| Request | A sandboxed peer |
| --- | --- |
| `Shutdown`, `PrepareHandoff`, also from a build of another protocol | Refused. |
| `SessionClose`, `PaneClose` | Only panes its own sandbox started; for a session, all of its panes. |

- Every other request answers it as any peer (secrets: [secrets.md](secrets.md)), so it can start a terminal that runs outside its sandbox.
- Its own sandbox is every process under the first confined one (that process's pid and start time). wsxd keeps who started a pane in memory only: after a restart or handoff a sandboxed peer closes none.
- A client whose automatic upgrade is refused works with the running wsxd and shows the reason as a failed upgrade.
- A wsxd that is itself sandboxed (a test inside a task's boundary) treats every peer as the owner.
- The trusted lead still signals any process, wsxd included ([tasks.md](tasks.md) "Permissions").

## Transition marker

When the handoff starts, the source daemon writes `handoff:<unix_ms>` to the lifecycle marker beside the socket, before it tells any client. The successor writes `ready` when it publishes the socket. A rollback also writes `ready`.

`wait_for_handoff` in `crates/wsx-core/src/runtime/client.rs` reads that marker. While it is fresh (35 seconds), a client waits. It does not report a disconnect and does not start another daemon. A stale marker means the source died inside the handoff, and normal recovery applies.

The marker cannot prove that a connection was lost to a handoff. The handoff wakes each poll, the poll connects again, and it waits unaccepted until the source closes its listener: on Linux it reads `ECONNRESET`, on macOS an EOF. The successor can write `ready` before that client thread reads the marker. So the TUI event monitor polls once more per outage before it reports a disconnect. A successor answers it; a daemon that died fails it, and the disconnect and the recovery follow at once.

## Single requests

`Client::call` repeats a request once when it was certainly not applied, whether or not it saw the marker (see "Transition marker"): the daemon refused it (`daemon_replacing`, `daemon_unavailable`) or the socket was absent. A connection lost in the middle of a request repeats only for reads (`Snapshot`, `View`, `LifecycleStatus`) and for `AgentExchangeWait`, which changes nothing, because a mutation may already have been applied. The repeated wait keeps only the time it had left, so `wsx agent wait --timeout` still holds. A single request waits at most five seconds for the handoff.

The TUI event monitor does not use the repeating call. Its reconnect is the signal that tells the TUI to take a new snapshot.

## Terminal streams

Opening a stream while wsxd hands off waits for the successor once, as a single request does, and goes on. Before the Ack the only state is a lease for the same `client_id`, so a refusal (`daemon_replacing`, `daemon_unavailable`), an absent socket or a lost connection repeats; `terminal_busy` and a daemon that died do not wait. A stream attached during the handoff receives the error `daemon_handoff`. The TUI keeps Terminal mode, waits for the marker, takes a new snapshot, and reattaches only if the same `PaneId` and `TerminalId` are live. It then starts from a new full frame. Keys typed in that interval are dropped, as they are during terminal entry.

A stream that ends without notice (`stream_disconnected`) reattaches the same way once. A second loss within five seconds is reported as a failure.

## Restored screen

The keyboard-state dump from libghostty also contains the visible screen. `TerminalRuntime::from_handoff_fd` applies it first, erases the text, and then writes the bounded history, so the screen is not doubled.

The window title (OSC 2) goes with it and is set again after the history. An idle program does not set its title again, and Claude's idle `✳` is only there: without it, a chat message to an idle Claude was refused (`editor_unavailable`) until its next turn.

## Exited panes

A pane whose program exited keeps its runtime: its last screen and its exit. It has no PTY reader and no process group. The source sends it (one that has exited, or that exits while the readers pause) in the manifest's `exited_panes`: its handoff state without a PTY descriptor. It takes no part in the pause, the ownership transfer or the rollback. The successor rebuilds it with `TerminalRuntime::exited_from_handoff`: the same screen and history, no process, still exited. A successor that does not know `exited_panes` ignores the field and keeps the pane's record, which already says it exited, without a screen.

Only live panes count against the 64-pane limit (`MAX_HANDOFF_PANES`): a daemon with hundreds of exited panes still hands off, bounded by the manifest size.

A source daemon before revision 32 cannot send an exited pane, so its upgrade fails while it holds one. Before upgrading such a daemon, restart or close the exited panes.

## Verification

- `crates/wsx-daemon/tests/live_handoff.rs`: a handoff under live monitors and an open terminal stream, a restart into the same build, exited panes, and a target that exits at once.
