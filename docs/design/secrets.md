# Secrets

Status: proposal for the owner's review; nothing is built.

The owner (2026-12-04): "a properly secure gated way on wsx to store secrets that can be silently read (that is not used and shown on transcription but just as env on device wise) and a web client that shows and hides secret for copying."

1. wsx stores secrets on this device.
2. A process wsx starts gets them as environment variables. No agent transcript, chat or task log, event, memory record, check log, panel output or web page shows a value unless the owner asks.
3. The web client lists secrets with each value hidden. It shows one on request and copies it.

The owner (wsx 6401): "세팅은 ui통해 안전하게 할 수 있도록한다": setup is done safely through the UI. The web client is the main place to add, replace and remove a secret and to wire it to the commands and sessions that get it. No config file is edited by hand; the CLI does the same with the value on stdin.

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

A value lives in one store. It goes only into the process of a command the owner wired it to, never into an agent's process. A value in an agent's environment can be printed by that agent, and no output filter catches a base64 or a hash of it (keep-my-secret, "Runtime secret management for agents"). So injection is the gate and redaction is only the second line.

## Threat model

| Reader | Reaches today | Reaches after | Cannot stop |
|---|---|---|---|
| Trusted Claude lead or worker (Seatbelt, trusted profile) | Every file in home but `~/.ssh` `~/.aws` `~/.gnupg`. Keychain reads. wsxd's socket, so any command. `tasks.env`. | Names (`wsx secret list`) and `‹NAME›` in outputs. The store file, values and wiring alike, is read- and write-denied. The Keychain key's access list names only wsxd, so `security find-generic-password` raises a prompt the owner denies. wsxd refuses any value or secret-bearing start from a sandboxed peer. The broker refuses `wsx secret` beyond `list` and `ask`. | Code behind a wired command: a script the command calls (`scripts/deploy.sh`) changed to print `base64 $TOKEN` leaks on its next run. The wiring pins the command text, not the files it runs; review, land and the deploy approval are the gate. A value the owner pastes into a chat. |
| Untrusted agent (Pi, Claude on another endpoint) | Strict profile: no Keychain, no wsxd socket, only its provider's key, egress only to its provider | Same as today, plus names through the broker | Same landed-code path. Anything it sees leaves for a remote provider, so it never sees a value. |
| Project command (deploy, release, routine, panel) | The owner's environment; no store | Exactly the names wired to it, while its command text is the one wired. A changed command (an agent's `routine edit`, a landed `tasks.deploy.command`) is paused until the owner confirms it in the UI. Its stored or shown output is redacted. | The command is the owner's code: it can send the value anywhere, or print it transformed. |
| A task's checks | `tasks.env` | Nothing: checks get no secret | — (a check runs code the worker wrote, so a secret given to checks is given to the worker) |
| The owner's own sessions (TUI, web terminal) | The owner's shell environment | With a secret wired to the project's sessions (off by default), new sessions of that project get those values | What the owner types (`echo $X`) lands in scrollback, wsxd's terminal state and a web terminal view. An agent the owner starts in such a session inherits them. |
| A paired web device | No secrets | With `secrets_read`: names. A value only after a passkey check on that device for that reveal; every reveal and copy is audited. | The value is on screen while shown. A copy stays in the clipboard and its history (Universal Clipboard, clipboard managers). `terminal_input` is already a shell as the owner. |
| The UI setup path (a device with `secrets_write`) | Nothing | Add, replace, remove and rewire, each after a passkey check on that device. The value goes once, in a masked field, in one POST body over the paired HTTPS connection, straight to wsxd's store; the answer never echoes it. An audit line per change. | An unlocked phone with its owner's face can rewire a token to any listed command. A keyboard or screen recorder on the device sees the typed value; a pasted `.env` stays in that device's clipboard. A browser without `-webkit-text-security` (choice 15). |
| A stolen or shared web session (cookie) | Every capability of the site | Names only, no write: the passkey stays on the owner's device. `wsx web devices --revoke` ends it. | The names. With `terminal_input`, the shell. |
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

The wiring (which uses get a secret) lives with the secret, in the store: one record `{name, scope, value, uses: [{use, command}]}`. The owner sets it in the web UI or with `wsx secret wire`; no config file names a secret. Agents can neither read nor write the store, and the repo's `wsx.config.yml`, which a worker can change, holds nothing about secrets.

Each wired use pins its command text (`argv` or the shell line, as the use's owner holds it: `tasks.deploy.command`, the routine's argv, the panel's command). When that text changes, the use is paused: the command runs without the value and its event says "CLOUDFLARE_API_TOKEN paused: deploy command changed". The owner confirms the new text on the secret's row.

| Use | Default | Runs | Note |
|---|---|---|---|
| `deploy`, `release` | none | the default tip, landed code | the land and deploy approvals guard what runs with it |
| `routines.<name>`, `panels.<name>` | none | the main checkout, in wsxd | |
| `sessions` | none | new owner sessions of the project | an agent typed into the session inherits it; the broker refuses `session create`, `send-text` and `peek` on such a project for every agent actor |
| checks | never | worker code | not offered as a use |
| an approved run | none | `wsx project run --secret NAME -- <argv>`, one approval per run | the card names the secret; its output is redacted before the agent reads it |
| an agent's own process | never | | |

One injection point: `clean_env` becomes `command_env(process, project, use)`. It drops `WSX_*` as today and adds the wired values, which it gets from wsxd. Checks, deploys, routines, panels, sessions and approved runs all call it, so there is no second path. wsxd hands values only to a same-UID peer that is not sandboxed (`LOCAL_PEERPID`, then `sandbox_check`): the task host, the web server and the owner's CLI. Every hand-out is an audit line.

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
    [*] --> Stored: add (CLI stdin or masked prompt, web NAME=value field + passkey)
    Stored --> Stored: add again replaces the value
    Stored --> Wired: wire a use (web + passkey, or CLI), its command text pinned
    Wired --> Injected: the wired command starts (command_env)
    Injected --> Wired: the command ends, output redacted
    Wired --> Paused: the command text changed
    Paused --> Wired: the owner confirms the new text
    Wired --> Stored: unwire
    Stored --> Shown: web Show or Copy + passkey
    Shown --> Stored: Hide, hide_after, page hidden, route change
    Stored --> [*]: remove (+ passkey on the web)
```

## Web

Two capabilities, both off by default: `secrets_read` (list, show, copy) and `secrets_write` (add, replace, remove, wire). Everything is one page, Settings > Secrets (`#/settings/secrets`): no sheet, no page per secret. The server enforces both bits.

- **Passkey, once per device.** Settings > Secrets on a device without a passkey shows *Set up passkey*. It needs a one-time code from the Mac (`wsx web pair --passkey`, as pairing does), then a WebAuthn registration with user verification. The credential's id and public key go beside the device in `devices.json`; revoking the device drops them.
- **Each reveal.** Show and Copy each run: a one-use, short-lived challenge, `navigator.credentials.get` with user verification (Face ID, Touch ID), then `POST api/secrets/<scope>/<name>/reveal {assertion, for: "show"|"copy"}`. The server checks the signature (ES256, `p256` already in `Cargo.lock`), the challenge, the origin, the UV flag and the counter, then asks wsxd. The answer is `{value, hide_after_ms}` with `Cache-Control: no-store`.
- **Hidden by default.** A row shows the name, its uses and `••••`. Show reveals that row only, its line saying *hides in m:ss*. Hide, the site's `hide_after`, the page going hidden and a route change all drop the value. Copy writes it with `navigator.clipboard.writeText` and toasts "Copied NAME"; Copy on a shown row needs no second check.
- **Nowhere kept.** The value lives only in that row's component state. It never goes in `localStorage`, `sessionStorage`, IndexedDB, the URL, the server log or a push. The service worker never answers API requests (`sw.js:23`).
- **Setup in the UI.** Every write is the same path as a reveal: `secrets_write`, then a one-use challenge and a passkey check on that device, then one POST. The page holds changes until *Save <n>* in its title row; one Save is one passkey check for all of them.
  - *Add or replace*: one field at the top, `NAME=value` lines. Type one line, or paste a `.env` block. The field is masked as typed (`-webkit-text-security: disc`, `autocomplete=off`, `spellcheck=false`). On Enter or paste the page parses it, clears the field and lists each name under *To save*: the name, `new` or `replaces`, the value as `••••`, a scope toggle (the project, else all projects; choice 2) and a toggle per use (all off, as "Who gets a value" says). A bad line is skipped by number ("Line 4 skipped: not NAME=value"), never by its text. An agent's ask adds its name's row with its use on, waiting for the value.
  - *Format*: `NAME=value`, an optional `export `, `#` comments and blank lines skipped, one pair of surrounding quotes removed; a double-quoted value may span lines (a PEM key). A name must match the store's rule; a repeated name keeps its last line.
  - *A secret's row*: tapping its name opens it in place (`aria-expanded`), one row at a time. It holds the scope toggle, its uses (each with the command that would get the value; a paused use says so and has *Confirm*), a masked *New value* field (one value pasted there replaces it on Save) and *Remove* (asks, then joins the Save).
  - The values are sent once, in the body of `POST api/secrets` (`{changes: [{name, scope, value?, uses?, remove?}], assertion}`), over the paired HTTPS connection. The server hands them to wsxd in memory and drops them (`zeroize`); wsxd writes them straight into the store, all or none. They never go into the config, a log, the server's state or media store, or the page's storage, and no draft keeps them. The answer is the records without values, `{name, scope, uses, updated_unix_ms}`; the pending rows and their values are dropped on Save, on a route change and when the page is hidden.
- **Audit.** wsxd appends `{unix_ms, action: add|replace|remove|wire|unwire|confirm|show|copy|env|paused, scope, name, use, by}` to `<wsx state>/secrets/audit.jsonl`, never a value. `by` is `web:<site>/<device id> <device name>`, `cli` or `<use>` (`deploy`). It rolls past 1 MiB to `audit.1.jsonl`. Settings > Secrets shows the last three lines under *Recent*; `wsx secret log` shows all of them.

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
| A pasted `.env`: three rows to save, one bad line | ![](secrets/paste-390-dark.png) ![](secrets/paste-390-light.png) | ![](secrets/paste-1280-dark.png) ![](secrets/paste-1280-light.png) |
| A row opened in place: uses, a paused use, a new value | ![](secrets/open-390-dark.png) ![](secrets/open-390-light.png) | ![](secrets/open-1280-dark.png) ![](secrets/open-1280-light.png) |
| Reveal and write gate | ![](secrets/gate-390-dark.png) ![](secrets/gate-390-light.png) | ![](secrets/gate-1280-dark.png) ![](secrets/gate-1280-light.png) |

`node docs/design/secrets/render.mjs` draws them with the client's `app.css`, theme tokens and components (`Notices`, `toast`, `confirmDialog`), lints each with `scripts/design-lint.js` and checks that the mermaid blocks render. `mock.css` holds the only new rules.

## CLI

```sh
wsx secret list   [-p <project>] [--json]          # names, scope, uses; never a value
wsx secret add    [<NAME>] [-p <project> | --global] # also replaces; stdin: the value, or NAME=value lines
wsx secret wire   <NAME> [-p <project>] [--to deploy,release,sessions,routine:<n>,panel:<n>] [--confirm <use>]
wsx secret remove <NAME> [-p <project> | --global]
wsx secret copy   <NAME> [-p <project>]            # to this Mac's clipboard; prints nothing
wsx secret log    [--json]
wsx secret ask    <NAME> --why <text> -p <project> # an agent's request to the owner
wsx secret reset                                   # a store whose key is gone: start empty
```

- `add <NAME>` reads the value from stdin when stdin is not a terminal, else from a prompt with echo off. `add` without a name reads `NAME=value` lines in the web field's format (`wsx secret add -p wsx < .env`). No flag takes a value. `wire --to` sets the uses (the list replaces the old one); `--confirm` accepts a paused use's new command text.
- Under the broker, `list` (capability `read`) and `ask` (capability `ask`) run; every other `wsx secret` command exits 2 for every actor, the trusted lead included. wsxd refuses values to a sandboxed peer either way.

## Agents

- `wsx secret list` gives names and uses (`GITHUB_TOKEN  deploy`), so an agent can say "set GITHUB_TOKEN".
- `wsx secret ask GITHUB_TOKEN --why "deploy needs it" -p wsx` is an approval (`action: secret`), with one request per name ([tasks.md](../tasks.md) "Approvals"). On the web, Approve opens Settings > Secrets with the name's row under *To save*, its project and use on, waiting for the value; the Save is the decision. The TUI card names `wsx secret add GITHUB_TOKEN -p wsx` and `wsx secret wire GITHUB_TOKEN -p wsx --to deploy`.
- A one-off command that needs a token is `wsx project run --secret NAME -- <argv>` ("Who gets a value"). An agent never wires: `wire` is not on its list.
- The rules gain one line: "A secret's value is never yours: name it, ask for it, or use a wired command."

## Open choices

1. **Storage.** Keychain key + encrypted file, one Keychain item per secret, or a passphrase file. *Recommend the Keychain key + file*: one prompt per rebuild and one path to deny.
2. **Default scope.** Per project or global. *Recommend per project*, with `--global` opt-in.
3. **Checks.** *Recommend never*: a check runs worker code. A scenario that needs a token runs as a wired routine or an approved run.
4. **Owner sessions.** *Recommend off by default*, opt-in per project with `sessions`, and the broker refuses session commands on such a project for agent actors.
5. **An agent's process.** *Recommend never*; a token-needing command goes through an approved run with `--secret`.
6. **Reveal gate.** A passkey per reveal, a code from the Mac per reveal, or a PIN. *Recommend the passkey*: a stolen cookie alone reveals nothing, and the Mac is not needed after setup.
7. **Capabilities.** `secrets_read` + `secrets_write` (add, replace, remove, wire), or one `secrets`. *Recommend two*: a phone can set a token up without being able to read one.
8. **Where `hide_after` lives.** In the site file `[secrets] hide_after_seconds` (the owner's file; a lead changes it by an approved run) or a per-device setting. *Recommend the site file*: one value per site, which no page can raise.
9. **Where the screen lives.** Settings > Secrets or its own tab. *Recommend Settings*: the tab bar holds at most 4, and secrets are rare.
10. **The pasteboard.** Deny `com.apple.pasteboard.1` to every agent profile. *Recommend yes*, after a check that headless Chrome runs without it.
11. **Reveal notices.** Audit file only, or also a line in the main chat. *Recommend the audit file and Recent*, with no chat line: one place, no noise.
12. **Where the wiring lives.** In the store with the secret, set in the UI or by `wsx secret wire`, or in `config-v2.toml`. *Recommend the store*: the owner's word is UI setup, and agents cannot write the store, so the wiring has one owner.
13. **A write's confirm.** A passkey check per save, or one check that opens a short edit window on that device. *Recommend per save*: a save is rare, and a window is a time a stolen unlocked phone gets for free.
14. **A changed wired command.** Pause the use until the owner confirms (above), or keep giving the value. *Recommend pause*: an agent's `routine edit` or a landed `tasks.deploy.command` change must not inherit a token.
15. **The add field.** One masked multi-line field for `NAME=value` lines, or a name field and a value field. *Recommend the one field*: a `.env` goes in with one paste. Assuming: Firefox lacks `-webkit-text-security`; there the field is a password input that takes one line per Enter.
16. **Where a value is parsed.** In the page, or sent raw for the server to parse. *Recommend the page*: the rows to confirm need the names before Save; the server checks the same rules again.

## Proof

| What | How | Passes if |
|---|---|---|
| No value in anything stored | Integration test in `crates/wsx/tests`: a temporary `WSX_HOME` with the file key (the Linux backend); a deploy, a routine and an approved run that print the value whole and split across writes | No file under the wsx state, `.work` or the copy holds the value's bytes; `‹NAME›` stands in each output |
| Checks get nothing | Same test: `wsx secret wire --to check` | Refused; a check's `env` has no stored name |
| A changed command is paused | Same test: wire a routine, then `wsx project routine edit` its argv as a chat would | The next run has no value, its event says paused and an audit line `paused`; `wire --confirm` gives it again |
| A sandboxed peer gets nothing | A check (`wsx task check-run`, Seatbelt does not nest) asks wsxd from under `sandbox-exec` | Refused, with an audit line |
| The broker refuses | A worker runs `wsx secret copy` and `wsx session send-text` on a `sessions` project | exit 2 |
| Keychain on macOS | A macOS-only test with a throwaway keychain (`security create-keychain`) | The store opens only with that keychain's item |
| Reveal is gated | `test-web-client.py --part chat`: a software ES256 authenticator in the fixture (Node `crypto`, as `web-push-fixture.mjs`) | 403 without `secrets_read`; 401 `confirm_required` without an assertion; 401 for a reused challenge; 200 + `no-store` with one; the server log and `<state>/web/` hold no value; the audit line names device and secret, no value |
| UI setup is gated and never echoes | `--part chat`, the same authenticator | `POST api/secrets` answers 403 without `secrets_write` and 401 without an assertion; with one, 200 and an answer without the value; the value is in no file under `<state>/web/`, the server log, the config or the media store; one audit line per add, replace, wire, remove; a Save with one bad change stores none |
| Web journey | `--browser`: CDP `WebAuthn.addVirtualAuthenticator`, clipboard permission granted | Paste two `NAME=value` lines and one bad line → two rows to save and "Line 3 skipped" → Deploy on → Save (passkey) → the row shows deploy → open it, paste a new value, Save → Show gives the new value → hidden after `hide_after` → Copy → "Copied NAME" and the clipboard holds the value; `localStorage`, `sessionStorage` and `caches` hold neither value |
