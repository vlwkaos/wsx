# Boot without login

Status: built 2026-12-17 (owner, pizzahouse 2332; lead, wsx 8556, 8559). Installed by the owner once
("What the owner runs once"); the last section lists what only that install and a reboot prove.

Goal: this Mac is a server. After a reboot, with FileVault unlocked over SSH and nobody logged in at
the desktop, `wsxd` (sessions, routines, chats, task workers) and the web client run. When the owner
logs in later, the owner's terminals get the desktop's services again (`pbcopy`, `open`, Keychain
prompts) and no session is lost.

Proof marks: **[probe]** a run on this Mac (commands below, sources in
[boot-without-login/](boot-without-login/)), **[man]** `man launchd.plist`, **[code]** this
repository, **[reboot]** only the owner's install and a reboot can prove it.

## Facts the design rests on

- Nothing of the owner's runs before a login. `fdesetup status` → `FileVault is On`;
  `sysadminctl -autologin status` → `Automatic login is disabled because FileVault is enabled`
  [probe]. Only jobs in the system domain (`/Library/LaunchDaemons`) start. `UserName` applies only
  there; `LimitLoadToSessionType` applies only to agents [man].
- Today `wsxd` starts only from a client (`start_daemon`, `crates/wsx-core/src/runtime/client.rs:1598`)
  or from a handoff (`spawn_import`, `crates/wsx-daemon/src/handoff.rs:111`). Both go through
  `spawn_detached` (own session, responsibility disclaim) [code].
- A process inherits its launchd bootstrap port. The services wsx needs at boot are system
  LaunchDaemons: `opendirectoryd`, `logd`, `sysmond`, `notifyd`, `securityd`, `mDNSResponder`,
  `tccd.system` are in `/System/Library/LaunchDaemons`. The desktop ones are per-login agents:
  `pboard`, `lsd`, `tccd` are in `/System/Library/LaunchAgents` [probe: `ls`].
- The task boundary refuses `launchctl bootstrap` and `launchctl submit` (`Bootstrap failed: 5`), so
  no throwaway `gui/501` or `user/501` job could run from a task. Two contexts were probed instead:
  this Aqua login (a wsxd pane) and `launchctl bsexec <pid>`, which gives a process a **dead**
  bootstrap port [probe].

| Probe (`probe.m`, `probe.sh`) | Aqua (a wsxd pane today) | dead bootstrap port (`bsexec`) |
|---|---|---|
| `bootstrap_look_up` opendirectoryd, logd, sysmond, notifyd, SecurityServer, windowserver, launchservicesd | ok | `(ipc/send) invalid destination port` |
| `getpwuid(501)` | ok | FAILED |
| `openpty` | ok | ok |
| Metal device | Apple M4 | Apple M4 |
| Metal shader compile and run | ok, 21 → 42 | `Unable to reach MTLCompilerService … Connection init failed at lookup` |
| login keychain (`SecKeychainGetStatus`) | unlocked | `-50`, no SecurityServer |
| `pbcopy` → `pbpaste` | (boundary refuses pasteboard) | FAILED |
| `claude auth status` | loggedIn | **loggedIn** (`~/.claude/.credentials.json`, 0600) |
| setsid child after the parent exits | n/a | survived |
| two pty fds sent over a Unix socket (`fdpass.py`), dead-bootstrap sender → Aqua receiver | n/a | received, `write`/`read` `hello` |

### The 17:00 failure

The note `after-reboot-1216.md` lists what failed: sysmond, opendirectoryd, logd, notifyd,
MTLCompilerService and `getpwuid`, in wsxd panes and in a pm2 (Aqua) child. The dead-bootstrap probe
gives **the same set**, while PTYs and the Metal device keep working. So the evidence fits every
process of the login holding a dead login bootstrap port. Assuming that cause (unproven: nothing in
the system domain was checked at 17:00), a wsxd in the system domain would have kept working, and so
would every pane it started: the system bootstrap port dies only with launchd itself. A wsxd that
has moved into the login would be hit again, so the boot job hands it back within 60 s. Panes started before the handoff keep their dead port until they are restarted.

## What works at boot

| Part | At boot, no login | Why | Fix |
|---|---|---|---|
| wsxd | no | nothing starts it before a client [code] | LaunchDaemon `dev.wsx.wsxd` runs `wsx daemon adopt` |
| Sessions, PTYs, routines | yes, once wsxd runs | `openpty` needs no launchd service [probe]; routines run in wsxd [code] | none |
| `getpwuid`, DNS, logging | yes | system LaunchDaemons [probe: `ls`]; a broken port breaks them [probe] | none |
| Chats and task workers on Claude | yes | sign-in read from `~/.claude/.credentials.json` with no Keychain reachable [probe] | none; expiry below |
| Pi, codex | yes | `~/.pi/agent/auth.json`, `~/.codex/auth.json` are files [probe: `ls`] | none |
| `sandbox-exec` | likely yes | Seatbelt is the kernel's; the probe was refused by the task's own sandbox, not by the context [reboot] | none |
| Metal / MPS training (kaos) | device yes; shader compile unproven | the device opens without services; compiling needs `MTLCompilerService` over XPC [probe] [reboot] | none, or run training after login |
| Secrets (`secret_keychain.rs`) | no | the login keychain is unlocked by the login password at loginwindow [reboot] | says "locked until the owner logs in" |
| `pbcopy`, `open`, Keychain prompts in panes | no, by design | per-login agents (`pboard`, `lsd`) [probe] | after login: `dev.wsx.login` |
| Web client | no | pm2 starts from the per-user LaunchAgent `pm2.root` | LaunchDaemon `dev.wsx.web` |
| `/Volumes/ORICO` (kaos, modelstore) | unproven | exFAT through FSKit (`mount`); external disks mount before a login only with `AutomountDisksWithoutUserLogin`, which is unset here (`defaults read …/autodiskmount` → does not exist) | the owner's one-time step sets it [reboot] |
| Full Disk Access for wsxd | likely yes | FDA is the system TCC database (`tccd.system`); Removable Volumes is per-user `tccd` [reboot] | grant FDA, not Removable Volumes |
| TUI after login | yes | same `default_socket_path`; the TUI attaches to the running wsxd [code] | none |

## Design

The rule: **launchd only runs a short command; it never owns wsxd.** `wsx daemon adopt` starts wsxd
when none runs (`ensure_available`: bootstrap lock, crash budget, `spawn_detached`), then compares the
daemon's `launch_context` (in `wsx daemon status`) with its own (`wsx_core::process::launch_context`).
When the caller's ranks higher, it hands wsxd off to a successor **the caller starts**, so the new wsxd
and every pane it starts later inherit the caller's launchd bootstrap. Ranks, worst first:
`unknown` (an older wsxd) < `broken` (a lookup of `com.apple.system.notification_center` fails) <
`headless` (any live bootstrap: the boot job, an SSH login) < `aqua` (the audit session has graphic
access, `AU_SESSION_FLAG_HAS_GRAPHIC_ACCESS`).

```mermaid
stateDiagram-v2
    [*] --> headless: boot, dev.wsx.wsxd runs adopt (RunAtLoad)
    headless --> aqua: login, then every 60 s, dev.wsx.login runs adopt, handoff to a successor it started
    aqua --> broken: login bootstrap dies (logout, 17:00 case)
    broken --> headless: dev.wsx.wsxd adopt every 60 s, handoff to a successor it started
    aqua --> headless: wsxd gone, dev.wsx.wsxd adopt cold-starts it (existing crash recovery)
```

The caller-started handoff is today's live handoff with one change: `PrepareHandoff` carries
`successor {socket, token}` (capability `caller_started_handoff`, `DAEMON_REVISION` 58). The daemon
binds that socket (only an `h-<hex>.sock` name beside its own socket or in the short socket folder,
`handoff::caller_socket_path`), the caller starts `wsxd __wsx_handoff_import <socket> <token>`, and
the daemon watches the peer's pid in place of its own child. Manifest, lock fd, pane fds, publish,
ready, commit and rollback are unchanged. A caller-started handoff is now or never: when a TUI or the
pane limit defers it, the daemon keeps no pending target, and `adopt` exits non-zero so launchd
retries. Details: [daemon-live-upgrade.md "Adopt"](../daemon-live-upgrade.md#adopt).

Launchd and the locks: the successor comes from `spawn_detached` (setsid), and the jobs set
`AbandonProcessGroup`, so launchd never sees wsxd exit and never starts a second one. The singleton
lock, the bootstrap lock, crash recovery and live handoff stay the only owners. A crash is recovered
by the next `adopt` (60 s) or by a TUI, as today. While the boot job is loaded, a `wsx daemon stop`
is undone within 60 s.

The jobs (`scripts/launchd/`, rendered by `render.sh` for the owner):

| Job | Domain | Runs | When |
|---|---|---|---|
| `dev.wsx.wsxd` | system LaunchDaemon, `UserName` owner | `<live>/wsx daemon adopt` | `RunAtLoad`, every 60 s |
| `dev.wsx.login` | LaunchAgent, `LimitLoadToSessionType Aqua` | `<live>/wsx daemon adopt` | each login, then every 60 s; again after 30 s when it exits non-zero |
| `dev.wsx.web` | system LaunchDaemon, `UserName` owner | `<live>/wsx web serve --site ~/.config/wsx/web/wsx.toml` | `KeepAlive`, in place of pm2 |

`<live>` is `<main checkout>/.work/web-live`. `scripts/live.sh` renders the login agent into
`~/Library/LaunchAgents` (no sudo) and restarts the web site by ending its process when
`/Library/LaunchDaemons/dev.wsx.web.plist` exists (launchd starts the new binary), with pm2 until then.

Secrets before a login: the login keychain is locked, and no prompt can show, so a read answers
`errSecInteractionNotAllowed`. `secret_keychain.rs` says "the login keychain is locked until the owner
logs in at the desktop", which the secrets view and CLI show as `unavailable`. The store loads at
wsxd's start, and the login's `adopt` starts a new wsxd, which reads it unlocked. No password on disk.

### Claude's sign-in at boot

Workers and chats read `~/.claude/.credentials.json` (no Keychain needed [probe]). Claude writes it
itself: the file's access token lives 8 hours and was last rewritten 2026-12-16 20:37; its refresh
token runs to 2027-01-08 (`claude auth status`: `loginExpiresAt` 2027-01-07). Before then Claude
refreshes the access token whenever it can reach the network. When it cannot, or after 2027-01-07,
the turn fails with Claude's sign-in error, and wsx's existing path takes it (`agent::auth_failed`,
docs/tasks.md "Agents" [code]): the task waits on `limit` ("sign-in expired; tries again at HH:MM"),
the host's own `claude` call outside the boundary tries the refresh (`claude::probe_account`), and
when that fails too the sign-in becomes the owner's: a `turn failed` alert is pushed, the task shows
in web Home and the TUI as needing the owner, and a chat logs "Sign in again (`claude /login`)". The
owner can sign in over SSH (`claude /login` prints a link and asks for the code); every waiting worker
then resumes within 5 minutes.

## What the owner runs once

After a deploy that carries this build, once, with sudo:

```sh
sudo /Users/vlwkaos/ws/wsx/scripts/launchd/install.sh
```

It renders `dev.wsx.wsxd` and `dev.wsx.web` for the owner into `/Library/LaunchDaemons` (root:wheel
644), deletes the pm2 app `wsx-web` (`pm2 delete wsx-web; pm2 save`), loads both jobs, and sets
`AutomountDisksWithoutUserLogin`. `install.sh remove` takes both jobs out again. While the owner is
logged in, `adopt` sees an `aqua` wsxd and leaves it alone. The jobs drop to the owner's user before
they exec, so a user-writable binary gains nothing as root [man: `UserName`].

Proven in this task: `wsx daemon adopt` from this login hands a `broken` wsxd (started under
`launchctl bsexec`) to an `aqua` successor, and keeps it in every other order
([adopt-proof.sh](boot-without-login/adopt-proof.sh)); the fixture test
`a_caller_started_successor_takes_the_sessions_as_its_own_child` keeps a shell's pid across a
caller-started handoff; `a_locked_keychain_reads_as_locked_until_login` maps a locked scratch keychain.

## Only the install and a reboot prove

Reboot, unlock over SSH, and before logging in check:

1. `wsx daemon status`: `Launch context: headless`; `wsx session list` shows the sessions.
2. The web site answers through the tailnet; `sudo launchctl print system/dev.wsx.web` is running.
3. A file on `/Volumes/ORICO` (exFAT through FSKit: mounting before a login is unproven).
4. A kaos MPS run: `MTLCompilerService` in the system domain is unproven; PyTorch compiles shaders at
   run time.
5. A secret read says "locked until the owner logs in".
6. A Claude worker or chat runs a turn, and the access token refresh lands in
   `~/.claude/.credentials.json` with the login keychain locked (Claude's Keychain write could fail
   there and turn into the sign-in wait above).
7. Full Disk Access for wsxd holds (system TCC); grant FDA, not Removable Volumes.

Then log in: within 30 s `Launch context: aqua`, sessions kept, and `pbcopy` works in a new pane.
Also unproven: what launchd does to an `aqua` wsxd at logout. If it kills it, the next `adopt`
cold-starts wsxd and sessions restart from their recipes; if it leaves it `broken`, the boot job's
handoff keeps them.
