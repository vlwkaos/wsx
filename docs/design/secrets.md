# Secrets

Status: proposal for the owner's review; nothing is built.

The owner (2026-12-04): "a properly secure gated way on wsx to store secrets that can be silently read (that is not used and shown on transcription but just as env on device wise) and a web client that shows and hides secret for copying."

1. wsx stores secrets on this device.
2. A process wsx starts gets them as environment variables. No agent transcript, chat or task log, event, memory record, check log, panel output or web page shows a value unless the owner asks.
3. The web client lists secrets with each value hidden. It shows one on request and copies it.

## Today

- There is no store and no redaction. `plain_text` (panel.rs) strips only ANSI codes ([client-plugins.md](client-plugins.md) "Secrets"). `secrets` in `crates/wsx-core/src/task/policy.rs:403-413` is a list of denied paths, not output.
- `tasks.env` is the repo's `wsx.config.yml`. It is set for the worker and every check ([tasks.md](../tasks.md) "Build output"), so it can never hold a secret.
- An agent's environment is an allow list: `HOME … ANTHROPIC_API_KEY`, proxy variables, `tasks.env` ([tasks.md](../tasks.md) "Claude adapter", "Pi adapter").
- `host::clean_env` (`crates/wsx/src/task/host.rs:4925`) drops `WSX_*` for checks (`host.rs:4949`) and deploys (`cmd/deploy.rs:458`).
- Routines (`crates/wsx-daemon/src/routine.rs:788`) and panels ([panels.md](../panels.md) "Run") run in wsxd, outside every boundary. An owner session gets its environment through `TerminalRuntime::spawn` (`crates/wsx-terminal/src/lib.rs:237`).
- Seatbelt:
  - `~/.ssh`, `~/.aws` and `~/.gnupg` are unreadable to every agent. `~/Library/Keychains` is read-denied only to strict agents (`boundary.rs:160,185`).
  - A strict agent reaches only its broker socket and egress proxy.
  - A trusted agent reaches wsxd's socket, and wsxd "starts any command outside this boundary for whoever speaks its socket" (`boundary.rs:435`).
- Web: capability bits per site file ([web-client.md](../web-client.md) "Site file"). A paired device holds a hashed 256-bit cookie ("Security"). There is no passkey.

## Rule

A value lives in one store. It goes only into the process of a command the owner bound it to, never into an agent's process. A value in an agent's environment can be printed by that agent, and no output filter catches a base64 or a hash of it (keep-my-secret, "Runtime secret management for agents"). So injection is the gate and redaction is only the second line.

## Threat model

| Reader | Reaches today | Reaches after | Cannot stop |
|---|---|---|---|
| Trusted Claude lead or worker (Seatbelt, trusted profile) | Every file in home but `~/.ssh` `~/.aws` `~/.gnupg`. Keychain reads. wsxd's socket, so any command. `tasks.env`. | Names (`wsx secret list`) and `‹NAME›` in outputs. The store file is read-denied. The Keychain key's access list names only wsxd, so `security find-generic-password` raises a prompt the owner denies. wsxd refuses any value or secret-bearing start from a sandboxed peer. The broker refuses `wsx secret` beyond `list` and `ask`. | Landed code: a bound deploy script changed to print `base64 $TOKEN` leaks on the next deploy. Review, land and the deploy approval are the gate. A value the owner pastes into a chat. |
| Untrusted agent (Pi, Claude on another endpoint) | Strict profile: no Keychain, no wsxd socket, only its provider's key, egress only to its provider | Same as today, plus names through the broker | Same landed-code path. Anything it sees leaves for a remote provider, so it never sees a value. |
| Project command (deploy, release, routine, panel) | The owner's environment; no store | Exactly the names its binding lists. Its stored or shown output is redacted. | The command is the owner's code: it can send the value anywhere, or print it transformed. |
| A task's checks | `tasks.env` | Nothing: checks get no secret | — (a check runs code the worker wrote, so a secret given to checks is given to the worker) |
| The owner's own sessions (TUI, web terminal) | The owner's shell environment | With a project's `sessions` binding (off by default), new sessions of that project get those values | What the owner types (`echo $X`) lands in scrollback, wsxd's terminal state and a web terminal view. An agent the owner starts in such a session inherits them. |
| A paired web device | No secrets | With `secrets_read`: names. A value only after a passkey check on that device for that reveal; every reveal and copy is audited. | The value is on screen while shown. A copy stays in the clipboard and its history (Universal Clipboard, clipboard managers). `terminal_input` is already a shell as the owner. |
| A stolen or shared web session (cookie) | Every capability of the site | Names only: the passkey stays on the owner's device. `wsx web devices --revoke` ends it. | The names. With `terminal_input`, the shell. |
| Another local user | Owner-only modes, peer-UID checks | Store 600 in a 700 folder; Keychain per user; wsxd refuses other UIDs | root or an admin who reads the owner's memory |
| A backup or git push | State and config in Time Machine. The repo holds `tasks.env`. | The store is ciphertext. Its key is a this-device-only Keychain item, not synced. No value goes in config, the repo, logs or the web media store. | A backup restored with the login keychain and its password |
| This Mac's clipboard | Everything the owner copies; agents can run `pbpaste` | Unchanged unless choice 10 denies the pasteboard to agents | `wsx secret copy` and a copy in a browser on this Mac put the value where any unsandboxed process reads it |

Claude and Pi write their own transcripts (`~/.claude/projects`, Pi's session folder), which wsx cannot rewrite. A value reaches one only through a "Cannot stop" path, because agents never hold values and check, deploy and run output is redacted before an agent reads it.

## Storage

| | Keychain key + encrypted file | One Keychain item per secret | File with a passphrase |
|---|---|---|---|
| At rest | AES-256-GCM file `<wsx state>/secrets/store`, one file rewritten atomically | Keychain | AES-GCM file |
| Who opens it | wsxd: the key item's access list names `wsxd` | wsxd per item | whoever types the passphrase |
| After a rebuild (ad-hoc signed, new code hash) | one prompt for the one key item | one prompt per item | none, but a passphrase prompt at each wsxd start |
| Agents | file read-denied in every profile; Keychain read prompts the owner | Keychain read prompts the owner | file read-denied; passphrase lives in wsxd's memory |
| Listing names | wsxd, from memory | item attributes, no prompt | after unlock |

**Recommended: a Keychain key plus an encrypted file.** One item means one prompt per rebuild, and the file is one path the Seatbelt profiles deny. `aes-gcm`, `zeroize` and `rand` are already in `Cargo.lock`. The key item is `kSecAttrSynchronizable = false` and accessible only when the device is unlocked. A separate wsx (`scripts/dev.sh`, its own `WSX_HOME`) has its own item and file.

Linux: the key goes in Secret Service (libsecret over D-Bus) when present, else in a 600 file in the wsx config folder. No agent runs on Linux (no Seatbelt), so the threats there are other users and backups, and the file fallback says so in `wsx secret list`.

Lifecycle: the store is one file. A write goes to a temporary file in the same folder, then a rename; the temporary file is removed on every exit path. A missing key with a present store is an error that names `wsx secret reset` (start empty); wsx never makes a new key over an old store.

Never in: config files, the repo, `tasks.env`, logs, events, the web server's media store or its state.

## Scope

- Per device, never synced.
- A secret belongs to one project (default) or to all projects (`--global`). Names match `[A-Z][A-Z0-9_]{0,63}` and are unique per scope; a project's name hides a global one of the same name.

## Who gets a value

A binding lives on the project entry of the owner's `config-v2.toml`. Agents cannot write it (config folders are write-denied to every role); the repo's `wsx.config.yml` can be changed by a worker, so it holds no binding.

```toml
[[projects]]
name = "wsx"
path = "/Users/me/ws/wsx"
secrets = { deploy = ["CLOUDFLARE_API_TOKEN"], release = ["CARGO_REGISTRY_TOKEN"], routines = { nightly = ["GITHUB_TOKEN"] } }
```

| Use | Default | Runs | Note |
|---|---|---|---|
| `deploy`, `release` | none | the default tip, landed code | the land and deploy approvals guard what runs with it |
| `routines.<name>`, `panels.<name>` | none | the main checkout, in wsxd | |
| `sessions` | none | new owner sessions of the project | an agent typed into the session inherits it; the broker refuses `session create`, `send-text` and `peek` on such a project for every agent actor |
| checks | never | worker code | not a binding: refused by the config check |
| an approved run | none | `wsx project run --secret NAME -- <argv>`, one approval per run | the card names the secret; its output is redacted before the agent reads it |
| an agent's own process | never | | |

One injection point: `clean_env` becomes `command_env(process, project, use)`. It drops `WSX_*` as today and adds the bound values, which it gets from wsxd. Checks, deploys, routines, panels, sessions and approved runs all call it, so there is no second path. wsxd hands values only to a same-UID peer that is not sandboxed (`LOCAL_PEERPID`, then `sandbox_check`): the task host, the web server and the owner's CLI. Every hand-out is an audit line.

Assuming: `sandbox_check(pid, NULL, 0)` reports a Seatbelt-sandboxed peer reliably. The build proves it first, with a peer under `sandbox-exec` as a check.

## Redaction

Defence in depth, not the gate. `secrets::Redactor` replaces each current value of 8 bytes or more, byte-exact, with `‹NAME›`. One writer applies it where wsx stores or shows output of a process that had values, and where agents' text is stored:

- the check log and the `check-run` answer
- deploy and release output (`deploys.jsonl`, `follow-up.log`)
- routine stdout, stderr and the event text
- panel results, an approved run's output
- task and chat log entries, memory records (`add`, `update`)

A stream keeps its last *longest value − 1* bytes until the next read, so a value split across two reads is still caught.

Limits: a transformed copy (base64, hex, URL-encoded, hashed), a partial print, a value shorter than 8 bytes (`add` warns), and the live terminal (Ghostty state, scrollback, raw stream), which stays byte-exact. This replaces the "Secrets" row of [client-plugins.md](client-plugins.md): known values, not a pattern scrubber, and no promise beyond these places.

## Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Stored: add (CLI stdin or masked prompt, web sheet + passkey)
    Stored --> Stored: add again replaces the value
    Stored --> Injected: a bound command starts (command_env)
    Injected --> Stored: the command ends, output redacted
    Stored --> Shown: web Show or Copy + passkey
    Shown --> Stored: Hide, hide_after, page hidden, route change
    Stored --> [*]: remove (+ passkey on the web)
```

## Web

Two capabilities, both off by default: `secrets_read` (list, show, copy) and `secrets_write` (add, remove). The screen is Settings > Secrets (`#/settings/secrets`); the server enforces both bits.

- **Passkey, once per device.** Settings > Secrets on a device without a passkey shows *Set up passkey*. It needs a one-time code from the Mac (`wsx web pair --passkey`, as pairing does), then a WebAuthn registration with user verification. The credential's id and public key go beside the device in `devices.json`; revoking the device drops them.
- **Each reveal.** Show and Copy each run: a one-use, short-lived challenge, `navigator.credentials.get` with user verification (Face ID, Touch ID), then `POST api/secrets/<scope>/<name>/reveal {assertion, for: "show"|"copy"}`. The server checks the signature (ES256, `p256` already in `Cargo.lock`), the challenge, the origin, the UV flag and the counter, then asks wsxd. The answer is `{value, hide_after_ms}` with `Cache-Control: no-store`.
- **Hidden by default.** A row shows the name, its uses and `••••`. Show reveals that row only, its line saying *hides in m:ss*. Hide, the site's `hide_after`, the page going hidden and a route change all drop the value. Copy writes it with `navigator.clipboard.writeText` and toasts "Copied NAME"; Copy on a shown row needs no second check.
- **Nowhere kept.** The value lives only in that row's component state. It never goes in `localStorage`, `sessionStorage`, IndexedDB, the URL, the server log or a push. The service worker never answers API requests (`sw.js:23`).
- **Add and remove.** A sheet has Name, Value (`type=password`, `autocomplete=off`), project or all projects, and switches for Deploy, Release and My sessions (routines and panels by CLI). It needs `secrets_write` and a passkey check; remove asks first, then the passkey.
- **Audit.** wsxd appends `{unix_ms, action: add|remove|show|copy|env, scope, name, by}` to `<wsx state>/secrets/audit.jsonl`, never a value. `by` is `web:<site>/<device id> <device name>`, `cli` or `<use>` (`deploy`). It rolls past 1 MiB to `audit.1.jsonl`. Settings > Secrets shows the last three lines under *Recent*; `wsx secret log` shows all of them.

```mermaid
sequenceDiagram
    participant P as Page
    participant S as wsx web serve
    participant D as wsxd
    P->>S: POST challenge (cookie, secrets_read)
    S-->>P: challenge, one use
    P->>P: navigator.credentials.get, user verified
    P->>S: POST reveal {assertion, for}
    S->>S: check signature, challenge, origin, UV, counter
    S->>D: secret_value (unsandboxed peer)
    D->>D: audit line, no value
    D-->>S: value
    S-->>P: value, no-store
    P->>P: show or copy, drop after hide_after
```

| | 390 px | 1280 px |
|---|---|---|
| List, hidden | ![](secrets/list-390-dark.png) ![](secrets/list-390-light.png) | ![](secrets/list-1280-dark.png) ![](secrets/list-1280-light.png) |
| One shown | ![](secrets/shown-390-dark.png) ![](secrets/shown-390-light.png) | ![](secrets/shown-1280-dark.png) ![](secrets/shown-1280-light.png) |
| Copied | ![](secrets/copied-390-dark.png) ![](secrets/copied-390-light.png) | ![](secrets/copied-1280-dark.png) ![](secrets/copied-1280-light.png) |
| Add sheet (from an agent's ask) | ![](secrets/add-390-dark.png) ![](secrets/add-390-light.png) | ![](secrets/add-1280-dark.png) ![](secrets/add-1280-light.png) |
| Reveal gate | ![](secrets/gate-390-dark.png) ![](secrets/gate-390-light.png) | ![](secrets/gate-1280-dark.png) ![](secrets/gate-1280-light.png) |

`node docs/design/secrets/render.mjs` draws them with the client's `app.css`, theme tokens and components (`Notices`, `toast`), lints each with `scripts/design-lint.js` and checks that the mermaid blocks render. `mock.css` holds the only new rules.

## CLI

```sh
wsx secret list   [-p <project>] [--json]          # names, scope, uses; never a value
wsx secret add    <NAME> [-p <project> | --global] [--for deploy,release,sessions,routine:<n>,panel:<n>]
wsx secret remove <NAME> [-p <project> | --global]
wsx secret copy   <NAME> [-p <project>]            # to this Mac's clipboard; prints nothing
wsx secret log    [--json]
wsx secret ask    <NAME> --why <text> -p <project> # an agent's request to the owner
wsx secret reset                                   # a store whose key is gone: start empty
```

- `add` reads the value from stdin when stdin is not a terminal, else from a prompt with echo off. No flag takes a value. `--for` edits the binding in `config-v2.toml`.
- Under the broker, `list` (capability `read`) and `ask` (capability `ask`) run; every other `wsx secret` command exits 2 for every actor, the trusted lead included. wsxd refuses values to a sandboxed peer either way.

## Agents

- `wsx secret list` gives names and uses (`GITHUB_TOKEN  deploy`), so an agent can say "set GITHUB_TOKEN".
- `wsx secret ask GITHUB_TOKEN --why "deploy needs it" -p wsx` is an approval (`action: secret`), with one request per name ([tasks.md](../tasks.md) "Approvals"). On the web, Approve opens the add sheet with the name, project and use filled in; the add is the decision. The TUI card names `wsx secret add GITHUB_TOKEN -p wsx --for deploy`.
- A one-off command that needs a token is `wsx project run --secret NAME -- <argv>` ("Who gets a value").
- The rules gain one line: "A secret's value is never yours: name it, ask for it, or use a bound command."

## Open choices

1. **Storage.** Keychain key + encrypted file, one Keychain item per secret, or a passphrase file. *Recommend the Keychain key + file*: one prompt per rebuild and one path to deny.
2. **Default scope.** Per project or global. *Recommend per project*, with `--global` opt-in.
3. **Checks.** *Recommend never*: a check runs worker code. A scenario that needs a token runs as a bound routine or an approved run.
4. **Owner sessions.** *Recommend off by default*, opt-in per project with `sessions`, and the broker refuses session commands on such a project for agent actors.
5. **An agent's process.** *Recommend never*; a token-needing command goes through an approved run with `--secret`.
6. **Reveal gate.** A passkey per reveal, a code from the Mac per reveal, or a PIN. *Recommend the passkey*: a stolen cookie alone reveals nothing, and the Mac is not needed after setup.
7. **Capabilities.** `secrets_read` + `secrets_write`, or one `secrets`. *Recommend two*: a phone can add a token without being able to read one.
8. **Where `hide_after` lives.** In the site file `[secrets] hide_after_seconds` (the owner's file; a lead changes it by an approved run) or a per-device setting. *Recommend the site file*: one value per site, which no page can raise.
9. **Where the screen lives.** Settings > Secrets or its own tab. *Recommend Settings*: the tab bar holds at most 4, and secrets are rare.
10. **The pasteboard.** Deny `com.apple.pasteboard.1` to every agent profile. *Recommend yes*, after a check that headless Chrome runs without it.
11. **Reveal notices.** Audit file only, or also a line in the main chat. *Recommend the audit file and Recent*, with no chat line: one place, no noise.

## Proof

| What | How | Passes if |
|---|---|---|
| No value in anything stored | Integration test in `crates/wsx/tests`: a temporary `WSX_HOME` with the file key (the Linux backend); a deploy, a routine and an approved run that print the value whole and split across writes | No file under the wsx state, `.work` or the copy holds the value's bytes; `‹NAME›` stands in each output |
| Checks get nothing | Same test: a check binding in `config-v2.toml` | The config is refused; a check's `env` has no stored name |
| A sandboxed peer gets nothing | A check (`wsx task check-run`, Seatbelt does not nest) asks wsxd from under `sandbox-exec` | Refused, with an audit line |
| The broker refuses | A worker runs `wsx secret copy` and `wsx session send-text` on a `sessions` project | exit 2 |
| Keychain on macOS | A macOS-only test with a throwaway keychain (`security create-keychain`) | The store opens only with that keychain's item |
| Reveal is gated | `test-web-client.py --part chat`: a software ES256 authenticator in the fixture (Node `crypto`, as `web-push-fixture.mjs`) | 403 without `secrets_read`; 401 `confirm_required` without an assertion; 401 for a reused challenge; 200 + `no-store` with one; the server log and `<state>/web/` hold no value; the audit line names device and secret, no value |
| Web journey | `--browser`: CDP `WebAuthn.addVirtualAuthenticator`, clipboard permission granted | Hidden list → Show → value visible → hidden after `hide_after` → Copy → "Copied NAME" and the clipboard holds the value; `localStorage`, `sessionStorage` and `caches` hold none |
