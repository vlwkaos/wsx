# Boot without login

Status: design, 2026-12-16 (owner, pizzahouse 2332; lead, wsx 8556, 8559). Not built.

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
has moved into the login (step 2 below) would be hit again, so the system job hands it back
(step 3). Panes started before the handoff keep their dead port until they are restarted.

## What works at boot

| Part | At boot, no login | Why | Fix |
|---|---|---|---|
| wsxd | no | nothing starts it before a client [code] | LaunchDaemon `dev.wsx.wsxd` runs `wsx daemon adopt` (step 1) |
| Sessions, PTYs, routines | yes, once wsxd runs | `openpty` needs no launchd service [probe]; routines run in wsxd [code] | none |
| `getpwuid`, DNS, logging | yes | system LaunchDaemons [probe: `ls`]; a broken port breaks them [probe] | none |
| Chats and task workers on Claude | yes | sign-in read from `~/.claude/.credentials.json` with no Keychain reachable [probe] | question below |
| Pi, codex | yes | `~/.pi/agent/auth.json`, `~/.codex/auth.json` are files [probe: `ls`] | none |
| `sandbox-exec` | likely yes | Seatbelt is the kernel's; the probe was refused by the task's own sandbox, not by the context [reboot] | none |
| Metal / MPS training (kaos) | device yes; shader compile unproven | the device opens without services; compiling needs `MTLCompilerService` over XPC [probe] [reboot] | none, or run training after login |
| Secrets (`secret_keychain.rs`) | no | the login keychain is unlocked by the login password at loginwindow [reboot] | step 4: "locked until login" |
| `pbcopy`, `open`, Keychain prompts in panes | no, by design | per-login agents (`pboard`, `lsd`) [probe] | after login: step 2 |
| Web client | no | pm2 starts from the per-user LaunchAgent `pm2.root` | LaunchDaemon `dev.wsx.web` (step 5) |
| `/Volumes/ORICO` (kaos, modelstore) | unproven | exFAT through FSKit (`mount`); external disks mount before a login only with `AutomountDisksWithoutUserLogin`, which is unset here (`defaults read …/autodiskmount` → does not exist) | the owner's one-time step sets it [reboot] |
| Full Disk Access for wsxd | likely yes | FDA is the system TCC database (`tccd.system`); Removable Volumes is per-user `tccd` [reboot] | grant FDA, not Removable Volumes |
| TUI after login | yes | same `default_socket_path`; the TUI attaches to the running wsxd [code] | none |

## Design

The rule: **launchd only runs a short command; it never owns wsxd.** `wsx daemon adopt` makes sure a
wsxd runs (the existing `ensure_background_available`: bootstrap lock, crash budget,
`spawn_detached`). If the running wsxd is in a worse context than the caller, it then hands wsxd off
to a successor **the caller starts**. Ranking: `aqua` (bootstrap ok, graphic access) > `system`
(bootstrap ok) > `broken` (a lookup of `com.apple.system.notification_center` fails).

```mermaid
stateDiagram-v2
    [*] --> system: boot, dev.wsx.wsxd runs adopt (RunAtLoad)
    system --> aqua: login, dev.wsx.login runs adopt, handoff to a successor it started
    aqua --> broken: login bootstrap dies (logout, 17:00 case)
    broken --> system: dev.wsx.wsxd adopt every 60 s, handoff to a system successor
    aqua --> system: wsxd gone, adopt cold-starts it (existing crash recovery)
```

The successor **can** be started by the login job and import the old wsxd's state. The import is a
Unix socket with `SCM_RIGHTS` (`send_fds`/`receive_fds`), and peer checks use the kernel audit
token's euid (`validate_peer_owner`). Neither depends on the bootstrap port or the audit session: pty
fds crossed from a dead-bootstrap process to this login [probe: `fdpass.py`]. The successor and every
pane it starts later inherit the caller's bootstrap. Panes from before keep theirs until
`wsx session restart` or a new pane.

Launchd and the locks: wsxd comes from `spawn_detached`, which is setsid. launchd kills only the
job's process group when the job ends [man: `AbandonProcessGroup`], and a setsid child outlived its
parent [probe]. launchd never sees wsxd exit, so a handoff never makes launchd start a second wsxd.
The singleton lock, the bootstrap lock, crash recovery and live handoff stay the only owners. A crash
is recovered by the next `adopt` (60 s) or by a TUI, as today.

### Steps (build on Sonnet or Opus)

1. **Context report.** wsxd reports `context` (`aqua`/`system`/`broken`) in daemon status: an
   additive field with a default, a capability `caller_started_handoff`, and a `DAEMON_REVISION`
   bump. Files: `crates/wsx-core/src/runtime/protocol.rs`, the daemon's status handler.
2. **Caller-started handoff.** A request `handoff_offer` makes the old wsxd bind the handoff socket
   and token (`handoff::socket_path`, `bind`) and return both. The caller runs
   `spawn_detached(wsxd, [HANDOFF_IMPORT_ARG, socket, token])`. `accept_and_send` accepts a
   same-owner peer that presents the token and watches the peer's pid instead of a `Detached` child
   (`wait_owned`, `cleanup_child`). Executable checks stay as they are. The rest of the protocol
   (manifest, lock fd, pane fds, publish, ready, commit, owned) is unchanged, and a failure before
   commit resumes the old wsxd, as today. CLI `wsx daemon adopt`. Files: `handoff.rs`, the daemon's
   restart path, `client.rs`, `crates/wsx/src/cli.rs`, `cli/args.rs`, `docs/daemon-live-upgrade.md`.
3. **Launchd files.** `scripts/launchd/dev.wsx.wsxd.plist` (system: `UserName`, `RunAtLoad`,
   `StartInterval` 60, `AbandonProcessGroup`, `ProcessType Interactive` so training is not throttled
   [man], `HOME`, `PATH`) and `dev.wsx.login.plist` (agent, `LimitLoadToSessionType Aqua`,
   `RunAtLoad`). `scripts/live.sh` installs the login agent (no sudo).
4. **Secrets before login.** `secret_keychain.rs` maps a locked or unreachable keychain to a typed
   `locked until login` error that the secrets view and CLI show. No unlock password on disk. Files:
   `secret_keychain.rs`, the secrets view, `docs/secrets.md`.
5. **Web at boot.** `scripts/launchd/dev.wsx.web.plist` (system: `UserName`, `KeepAlive`,
   `ThrottleInterval` 10, `<live>/wsx web serve --site ~/.config/wsx/web/wsx.toml`). It binds
   loopback and `tailscale serve` proxies it, so there is no ordering with `tailscaled`. In
   `scripts/live.sh`, `pm2 restart wsx-web` becomes `pkill -TERM -U "$(id -u)" -f "^$live/wsx web serve"`
   and launchd restarts it on the new binary (a same-user signal, no sudo). pm2 is not needed. Its
   own job instead of wsxd running it: web stays up through a wsxd handoff, launchd restarts it, and
   wsxd gets no new supervisor code. Files: `scripts/live.sh`, `docs/web-deploy.md`.

Tests, at each owner: a `wsx-daemon` fixture test where a client-started successor takes the handoff
and the sessions keep their PTYs; a raw-JSON test that an older status without `context` decodes; a
locked scratch keychain (`WSX_SECRET_KEYCHAIN`) returns the typed error.

## What the owner runs once

First `pm2 delete wsx-web && pm2 save`, and a deploy that carries steps 1–5. Then, once, with sudo:

```sh
sudo sh -c 'set -e
  for p in dev.wsx.wsxd dev.wsx.web; do
    install -m 644 -o root -g wheel /Users/vlwkaos/ws/wsx/scripts/launchd/$p.plist /Library/LaunchDaemons/
    launchctl bootstrap system /Library/LaunchDaemons/$p.plist
  done
  defaults write /Library/Preferences/SystemConfiguration/autodiskmount AutomountDisksWithoutUserLogin -bool true'
```

While the owner is logged in, `adopt` sees an `aqua` wsxd and leaves it alone. The jobs drop to the
owner's user before they exec, so a user-writable binary gains nothing as root [man: `UserName`].
Then reboot, unlock over SSH, and check before logging in: `wsx daemon status --json` (`context:
system`), `wsx session list`, the web site through the tailnet, a kaos MPS run, a file on
`/Volumes/ORICO`, a secret read (expect `locked until login`). Then log in: `context: aqua`, and
`pbcopy` works in a new pane.

## Risks

- `/Volumes/ORICO` is exFAT through FSKit. Whether an FSKit mount happens before a login, even with
  the setting, is unproven. kaos and modelstore write there [reboot].
- `MTLCompilerService` in the system domain is unproven. PyTorch MPS compiles shaders at run time
  [reboot].
- What launchd does to an Aqua wsxd at logout is unproven. If it kills it, the next `adopt`
  cold-starts wsxd and sessions restart from their recipes (existing recovery). If it leaves it
  `broken`, the handoff back keeps them.
- Claude keeps its sign-in in a file today. If a later Claude refreshes the token only in the
  Keychain, the file goes stale and workers fail before login.

## Open question (owner)

Claude workers at boot: rely on the `~/.claude/.credentials.json` that Claude already uses (proven to
work without the Keychain), or make a `claude setup-token` token that wsxd gives to workers, and if
so, where is it kept?
