# CLI and runtime

Every command, and the details of sessions, worktrees, the daemon and the runtime rules. Agent exchanges: [agent-orchestration.md](agent-orchestration.md). Tasks and the lead: [tasks.md](tasks.md). Memory: [memory.md](memory.md).

## All commands

```text
wsx status [--json]
wsx worktree list|delete
wsx worktree create <branch> [--from <ref>] [--json] [-p <project>]
wsx session create|current|delete|restart|list|send-text|prompt|peek|rename
wsx group ls|create|rename|add|remove
wsx routine list|show|add|edit|delete|enable|disable|run|cancel|logs|fire
wsx memory search|recall|add|update|supersede|get|reindex|status|list [--scope <id>] [--json]
wsx agent install <target>
wsx agent detach
wsx agent report <pane> --provider <name> --state <state> [--session-id <id>|--session-path <path>]
wsx agent context [session|pane|label] [--metadata-only] --json [-p <project>] [-w <worktree>]
wsx agent start <branch> -p <project> (<prompt>|-|--prompt-file <path>) [--key <text>] [--json]
wsx agent request|inspect|wait|continue|cancel|exchanges
wsx plugin list|reload
wsx daemon status|restart|close-exited|adopt [--json]
wsx daemon stop [--force] [--json]
wsx daemon recover
wsx web [open [<site>] [--pair] [--print]]
wsx web serve|pair|devices [<site>]
wsx web pair [<site>] --passkey
wsx secret list [-p <project>|--global] [--json] [--log]
wsx secret set [<NAME>] (-p <project>|--global)
wsx secret remove <NAME> (-p <project>|--global)
wsx secret sessions on|off -p <project>
wsx web vapid
wsx task new|list|show|why|review|add|stop|land|move|after|hold|close|hand [-p <project>] [--json]
wsx chat say|read|new|list|close|main|goal|rename|search|approve|deny|dismiss|checkin|lead|ledger
wsx project add|push|sync|commit|deploy|release|deployed|check|run|routine
```

Hidden from `--help`, still run: `wsx task check-run` (a worker's), `digest` and `post` (the routines'), and `wsx memory capture|start` (the task host's). A `wsx task` command that moved to `wsx chat` or `wsx project` is refused with its new form.

Chats ([tasks.md](tasks.md) "Chats"): `wsx chat new <name> [--goal <file>|-] [--agent <entry>]`, `chat close <name>`, `chat main <name>`, `chat goal <name>` and `chat move <id>... --to <thread key|main>` (messages and replies to another place, stored as one event) are the owner's, or a chat's agent's on the owner's message of its turn. `wsx chat read [--chat <name>] [--after <id>|--around <id>]` reads a chat. `wsx chat say [--to <name>] "<text>"` writes to a chat (the main chat when `--to` is missing). `wsx task move <n>... --chat <name>` hands tasks to another open chat of the repo: their events, waits and looks go there. A chat's agent adds `--from-chat [--reply]` to write to another chat of its project (`--to`), or with `-p <project>` to that project's main chat.

`wsx project workflow show [--global]` and `wsx project workflow step <name> <prompt>|-|--prompt-file <file> [--global]` show and change the worker's workflow steps; `step` is the owner's, or a chat's on the owner's message of its turn ([tasks.md](tasks.md) "Workflow").

The lead passes `--after <n>` with `--owner-said <id>` to `wsx task land` and `wsx project deploy|release|push`: the owner's go is checked now and the action runs when #n lands ([tasks.md](tasks.md) "Approvals").

## Worktrees and sessions

`wsx worktree create` starts a new branch from the project's default branch, or from `--from <ref>`. A branch that already exists is checked out as it is, and `--from` is then refused. When git fails, wsx prints git's own error. `--json` prints `worktree`, `branch`, `project`, `session_id` and `pane_id`; the two IDs are `null` when no initial session was created.

`wsx session current --json` reports the managed pane that runs the command, read from `WSX_PANE_ID`: `pane_id`, `session_id`, `label`, `project`, `worktree`, `branch`, `agent` and `agent_status`. It never starts wsxd and fails outside a managed pane. Commands called with `--json` print no runtime notice on stderr; other commands print it on one line.

Create a session directly in the current worktree, the only known worktree, or an explicit target:

```text
wsx session create [--name <label>] [--command <shell-input>] [--json]
                   [-p <project>] [-w <branch|alias|path>]
wsx session delete <session|pane|label> [--json]
                   [-p <project>] [-w <branch|alias|path>]
wsx session restart <session|pane|label> [--json]
                   [-p <project>] [-w <branch|alias|path>]
```

Session input, prompt, peek, rename, and restart commands accept the same optional `-p` and `-w` scope. Exact session or pane IDs remain globally addressable. Scoped unique labels avoid a preliminary list; ambiguous targets fail with an actionable error. `--command` is text entered into the new shell after startup, not a direct argv execution.

A pane whose process exits, for example after Ctrl+C or an agent crash, stays listed with its saved command. `wsx session restart` restarts that exact exited pane using the saved command or the persisted native agent session so the session is usable again with a new runtime generation. It refuses a pane that is still running, a stale revision, a daemon that is stopping or replacing its runtime owner, a daemon that is still restoring saved sessions, and a worktree that is gone; a failed start leaves the pane exited and unchanged. Exiting detaches retained agent identity immediately, so Workspace no longer presents it as a live provider.

## Agent commands

The contract is [agent-orchestration.md](agent-orchestration.md): context selection, `agent start`, exchanges, evidence labels, write claims and receipts. `agent context` and `agent start` never scrape the screen for completion, CLI exchanges never take a live Terminal lease, and `agent request` and `continue` take `--stash-draft` for an idle or done Claude that holds a draft.

## Routines

A routine runs on `--cron <expr>`, on `--event <kind>` (`task.landed`, `deploy.failed`, ...); a routine always recurs, and a one-time command goes through its approved action, not a routine. Each routine `--arg` is one direct argv item. wsx never invokes a shell for routine argv. Inspect untrusted routines with `wsx routine show <name>` before enabling or running them. In the TUI, `u` creates one: choose a documented one-shot agent template or Custom. A template replaces the command argv shown in the next form. The argv remains editable; Custom starts empty. On a routine row `r` runs it now (`wsx routine run`) and Space turns it on or off (`wsx routine enable|disable`: the stored routine edited with `enabled` flipped, at the revision the row was read at); `Enter` shows its runs. The shipped `wsxd` binary runs the routines; at its first start it takes over the routines and run history of an earlier asched scheduler. The lead's use of routines and check-ins: [tasks.md](tasks.md) "Routines".

## Secrets

`wsx secret` keeps values that project commands get as environment variables: Global, and one list per project whose names override Global's ([secrets.md](secrets.md)). `set <NAME>` reads the value from stdin, or from a prompt that does not echo; `set` without a name reads `NAME=value` lines (`wsx secret set -p wsx < .env`). No command prints a value; Settings > Secrets of a web site shows one behind the device's passkey (`wsx web pair --passkey` gives its setup code).

## Web client

`wsx web serve [<site>]` hosts one web site for one or more granted projects on a loopback port: chat through the agent exchange broker and the agent's own saved conversation, file upload and download, and optional files and live terminal (xterm.js on the pane's own byte stream) panels. The home screen is an inbox of sessions by what they need. Agent messages are rendered as markdown with tables, code and Mermaid diagrams, and a blocked agent's dialog can be answered from the chat (`chat_answer`). A site file sets the public origin, theme, panels, capability bits, media limits and push keys. Themes are token-based: `default` is built in, and a deployer can supply a theme directory ([themes](web-themes.md)). `wsx web pair` prints a one-time code that pairs one device (a paired device on a site with `terminal_input` can also show the next code in Settings); `wsx web devices` lists and revokes devices; `wsx web` opens the site that serves now in the browser, asking which when several serve ([Open](web-client.md#open)). Without `<site>` the commands use the only site file in `~/.config/wsx/web/`; with several, name one by its id or file name (`wsx web pair wsx`). The page is an installable PWA with an offline shell and opt-in Web Push for "needs input", "finished" and "error". The default deployment is one Tailscale Service hostname per site; an alt-port root and a sub-path such as `/app/wsx/` work from the same build. wsx does not run Tailscale for you: see [Hosted web client](web-client.md) and [Deploying on a tailnet](web-deploy.md).

## Plugins and review

See [Executable plugins](plugins.md) for the versioned event, Terminal-sidecar, and worktree-review contracts. With a review provider installed, Tab on a worktree opens keyboard-driven file and diff review inside its preview. The [reference Git provider setup](worktree-review.md) does not change the agent terminal.

## Daemon

Plain `wsx`, `wsx --mobile` and a bare `wsx chat` (chat mode, [tasks.md](tasks.md) "TUI") reject nested TUI startup in a wsx-managed terminal. Explicit subcommands remain available. `wsx daemon status`, `restart` and `stop` never start the daemon. Status distinguishes a stopped daemon from one that is running but incompatible, awaiting an upgrade, deferring replacement, or ready, with the daemon version and revision when the daemon reports them. `close-exited` closes the sessions whose panes have all exited.

`wsx daemon adopt` starts wsxd if it is missing and moves it, sessions kept, into the caller's launchd context when that ranks higher (a boot job's or the desktop login's); the launchd jobs of [Boot without login](design/boot-without-login.md) run it. A wsxd update, and `wsx daemon restart`, transfer the live terminals to the new daemon: shells, agents, foreground jobs and listening servers keep running, and open wsx windows follow. `wsx daemon stop` ends the programs in every session, so it refuses while sessions are running and needs `--force`. When it waits, what a starting `wsx` shows and what an older daemon does: [Daemon live upgrade](daemon-live-upgrade.md).

## Runtime and security

- wsxd belongs to the host and Unix user, not one login session. Same-user SSH reconnects reuse live PTYs and buffers.
- Owner-only sockets and peer-UID checks reject cross-user access.
- One writable lease owns each pane. Explicit Terminal entry transfers control to the latest wsx instance; the displaced instance returns to Workspace, and lease generations reject stale input, resize, heartbeat, selection, and release operations. Events invalidate revisions; clients reconcile from authoritative snapshots.
- Messages, frames, agent exchange prompts, deadlines, write claims, retained receipts, commands, plugin manifests, plugin view output, listeners, and resource counts are bounded.
- UI-only wsx releases reuse the compatible daemon ([Daemon live upgrade](daemon-live-upgrade.md)).
- Native resume creates a new process, PTY, and terminal buffer from a validated provider reference. Unsupported references open a clean shell.
- `wsx web serve` is the only remote surface. It listens on loopback, accepts one exact public host and origin, authenticates paired devices with hashed per-device credentials, and limits each device to the projects and the capability bits in its site file. Nothing else in wsx accepts network connections.
- Transient graphics preservation across handoff, marketplace installation, and original-process restoration after an unplanned daemon crash are not supported.
