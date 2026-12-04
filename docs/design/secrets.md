# Secrets

Status: proposal for the owner's review; nothing is built.

The owner (2026-12-04): "a properly secure gated way on wsx to store secrets that can be silently read (that is not used and shown on transcription but just as env on device wise) and a web client that shows and hides secret for copying."

Later:

- wsx 6401: "세팅은 ui통해 안전하게 할 수 있도록한다": setup is done safely through the UI.
- On the per-command wiring design: "이런식으로는 어렵다" (too hard).
- "근데 너무 뻔한 경로에 저장하거나 뭐 이런건 지양해야해. 우리가 원하는 건 캡슐화하는 것도 있어. 보안 관점에서 더 간단하면서 좋게 구성해봐" (avoid an obvious storage path; encapsulate; simpler and better for security).

## Today

- There is no store and no redaction. `plain_text` (panel.rs) strips only ANSI codes ([client-plugins.md](client-plugins.md) "Secrets"). `secrets` in `crates/wsx-core/src/task/policy.rs:403-413` is a list of denied paths.
- `tasks.env` is in the repo's `wsx.config.yml` and is set for the worker and every check ([tasks.md](../tasks.md) "Build output"), so it can never hold a secret. An agent's environment is an allow list ([tasks.md](../tasks.md) "Claude adapter", "Pi adapter").
- `host::clean_env` (`crates/wsx/src/task/host.rs:4925`) drops `WSX_*` for checks (`host.rs:4949`) and deploys, which the task host starts (`crates/wsx/src/task/cmd/deploy.rs:458`).
- Routines (`crates/wsx-daemon/src/routine.rs:788`) and panels ([panels.md](../panels.md) "Run") run in wsxd, outside every boundary. Panels are defined in `wsx.config.yml`. An agent with the `routine` capability adds and edits routines through its broker ([tasks.md](../tasks.md) "Capability"); a chat does so only with `--owner-said`, the owner's message of that turn (`crates/wsx/src/task/cmd/routine.rs:250`).
- Seatbelt:
  - `~/Library/Keychains` is read-denied only to strict agents (`boundary.rs:160,185`).
  - A strict agent reaches only its broker socket and egress proxy. The deny of wsxd's socket (`boundary.rs:435`) sits inside `if strict`. So a trusted agent reaches wsxd, which starts any command for whoever speaks its socket.
  - The trusted lead writes the main checkout ([tasks.md](../tasks.md) "no write" row).
- Web: capability bits per site file ([web-client.md](../web-client.md) "Site file"). A paired device holds a hashed 256-bit cookie. There is no passkey.

## The model

Secrets work like env files:

- **Global**: one list for every project.
- **Projects**: one list per project. A project's name overrides a global one.
- **Wiring**: none. There is nothing to wire, pause or confirm.

1. **Who gets values.** Every process wsxd starts for a project gets Global plus that project's values as environment variables:
   - its deploys and releases;
   - its routines;
   - its panels;
   - new owner sessions, if the owner turns that on for the project.
2. **Who gets nothing.** Agents and checks never get a value. An agent sees names only.
3. **Where values leave wsxd.** wsxd alone opens the store. A value leaves wsxd in two ways only:
   - in the environment of a process wsxd itself starts;
   - in the answer to a web reveal that passed this device's passkey.

   No CLI command or API call returns a value: there is no `get`. Nothing writes a value to disk in clear: no temporary file, env file or log.

The cost, plainly:

- Every command of a project gets every value of that project and of Global. A project's routines and panels get its deploy token.
- A value reaches code an agent wrote once that code runs as a project command. A deploy runs landed code. A panel or routine runs files in the main checkout, which the trusted lead writes. So the gate for that path is landing and the trust you give the lead, not the store. A routine an agent writes gets values too, guarded by instruction only (below). This is already true today: a deploy runs as the owner, with the owner's `wrangler` or `gh` login in their home folder.

Who asks still matters, in three places:

- wsxd starts a process **without values** when a sandboxed peer asks for it (`LOCAL_PEERPID`, then `sandbox_check`), or when the broker host forwards the request for an agent (`WSX_TASK_ACTOR`).
- **Sessions.** On a project whose sessions get values, the broker refuses `session create`, `send-text` and `peek` for every agent actor.
- **Deploys and releases.** These get values whoever asks: they run landed code at the default tip, behind the land and deploy approvals the owner already has.

**Routines** get Global plus their project's values whoever added or last changed them, an agent included. The guard is instruction, not a gate (the owner's choice, for convenience). Where an agent adds or edits a routine through wsx, wsx tells it:

> A routine may use a secret only by its name, as an environment variable in its command (`$GITHUB_TOKEN`). Never read, print, store, encode or send a secret's value, and never write a routine whose purpose is to expose one.

The build puts that text in:

- `crates/wsx/src/cli/args.rs:536`: the doc comments of `RoutineCmd::Add` and `RoutineCmd::Edit`, which `wsx project routine add|edit --help` shows (`crates/wsx/src/task/args.rs:476` reuses `RoutineCmd`);
- `crates/wsx/src/task/args.rs:475`: the `Routine` variant's doc, the line `wsx project --help` lists;
- `crates/wsx/src/task/instructions.rs:68`: the chat instructions, after the sentence that names `wsx project` (routines);
- [tasks.md](../tasks.md) "Routines".

Routine output and events stay redacted ("Redaction").

Assuming: `sandbox_check(pid, NULL, 0)` reports a Seatbelt-sandboxed peer reliably. The build proves it first ("Proof").

## Threat model

| Reader | Reaches today | Reaches after | Cannot stop |
|---|---|---|---|
| Trusted Claude lead or worker (Seatbelt, trusted profile) | Home but `~/.ssh` `~/.aws` `~/.gnupg`. Keychain reads. wsxd's socket, so any command. | Names (`wsx secret list`). `‹NAME›` in outputs. The store's Keychain item names only wsxd, so `security find-generic-password` raises a prompt that names `security`, which the owner denies. wsxd starts nothing with values for it, and takes no write from it. The broker allows `wsx secret list` only. | Code it lands, or (the lead) writes in the main checkout, that a project command runs. That code can send a value anywhere or print it transformed. A routine it writes (row "An agent that writes a routine"). A value the owner pastes into a chat. The owner pressing Allow on a Keychain prompt for some other program. |
| Untrusted agent (Pi, Claude on another endpoint) | Strict profile: no Keychain, no wsxd socket, egress only to its provider | Same as today, plus names through the broker | The same landed-code path. Anything it sees leaves for a remote provider, so it never sees a value. |
| Project command (deploy, release, routine, panel) | The owner's environment | Global + its project's values, also for a routine an agent added or last changed. wsxd redacts its output before storing or relaying it. | The command is code the owner chose to run: it can send a value anywhere or print it transformed. |
| An agent that writes a routine (a chat with `routine`, on the owner's message of that turn) | Any command, run by wsxd outside every boundary | The same, now with values. wsx's help and instructions tell it to use a secret by name only and never expose one. Routine output and events are redacted. | **An agent that ignores the instruction can still reach a value through a routine** (`env \| base64`, or a send to any host). The owner accepted this for convenience. |
| A task's checks | `tasks.env` | Nothing | — (a check runs the worker's code) |
| The owner's own sessions (TUI, web terminal) | The owner's shell environment | Values only on a project the owner turned on, and only in sessions the owner starts | What the owner types (`echo $X`) lands in scrollback and wsxd's terminal state. An agent the owner starts by hand in such a session inherits the values. |
| A paired web device | No secrets | With `secrets_read`: names. A value only after a passkey check on this device, per reveal or copy. Each one is audited. | The value is on screen while shown. A copy stays in the clipboard and its history (Universal Clipboard, clipboard managers). `terminal_input` is already a shell as the owner. |
| The web setup path (a device with `secrets_write`) | Nothing | Set, replace and remove, each Save behind a passkey check. The value travels once, from a masked field in one POST body over the paired HTTPS connection, to wsxd; the answer never echoes it. | A keyboard or screen recorder on the device. Keyboard learning: the field is a textarea masked with CSS, so `autocorrect=off` and `autocapitalize=off` ask the keyboard not to learn it, but a third-party keyboard may ignore them. A pasted `.env` stays in that device's clipboard. A browser without `-webkit-text-security` gets a password input instead (Firefox). |
| A stolen or shared web session (cookie) | Every capability of the site | Names only: the passkey stays on the owner's device. `wsx web devices --revoke` ends it. | The names. With `terminal_input`, the shell. |
| Malware running as the owner outside any sandbox | Everything the owner reaches | No `get`. The Keychain prompt names the program asking. | It is the owner to wsxd: it can start a project's routine that prints the environment. |
| Another local user | Owner-only modes, peer-UID checks | Keychain per user; wsxd refuses other UIDs | root, or an admin who reads wsxd's memory |
| A backup or git push | State and config in Time Machine. The repo holds `tasks.env`. | No secret file exists. The login keychain is backed up encrypted with the login password. No value goes in config, the repo, logs or the web media store. | A backup restored together with the login keychain and its password |
| This Mac's clipboard | Everything the owner copies; agents can run `pbpaste` | Unchanged unless choice 5 denies the pasteboard to agents | A copy in a browser on this Mac lands where any unsandboxed process can read it |

Claude and Pi write their own transcripts (`~/.claude/projects`, Pi's session folder), which wsx cannot rewrite. A value reaches one only through a "Cannot stop" path.

## Storage

| | One Keychain item (recommended) | Keychain key + encrypted file | One Keychain item per secret |
|---|---|---|---|
| On disk | Nothing of wsx's: the item lives in the login keychain | `<wsx state>/secrets/store`, a file to find and copy | Nothing of wsx's |
| Who opens it | wsxd, the one program the item's access list names | wsxd (key), any reader (ciphertext) | wsxd per item |
| After a rebuild (ad-hoc signature, new code hash) | One prompt, "wsxd wants to use…" | One prompt | One prompt per secret |
| Names readable without wsxd | No: the whole store is one item, so names are inside it | No | Yes: item attributes are readable |
| Size | One item. A throwaway keychain stored and read back 700 000 bytes through `security add-generic-password` here, well past a store's need | Any | Any |

**Recommended: the whole store as one generic-password item in the login keychain.** It needs no file, gives one path to the secrets (wsxd), and causes one prompt per rebuild.

- **The item.** Service `wsx secrets`, account the `WSX_HOME` id, so a separate wsx (`scripts/dev.sh`) has its own. Its access list holds the `wsxd` binary only (`SecAccessCreate`, `SecTrustedApplicationCreateFromPath`).
- **Not synced.** Items in the file-based login keychain never sync to iCloud. The data protection keychain would need a team-signed binary with `keychain-access-groups`, and wsx is ad-hoc signed.
- **What it holds.** One versioned document:

  ```
  {version: 1,
   global: {NAME: value},
   projects: {<project id>: {sessions: bool, values: {NAME: value}}},
   passkeys: [{device, credential_id, public_key, counter}],
   audit: [the last 200 lines]}
  ```

  The passkeys and the audit sit inside it too, so no other program can add a key or erase a line.
- **Limits.** Names match `[A-Z_][A-Z0-9_]{0,63}`. A value is at most 64 KiB, and the item at most 512 KiB.
- **Reads and writes.** wsxd reads the item once at start and keeps the document in memory, `zeroize`d on drop. A change rewrites the item in place (`SecItemUpdate`), with no temporary file.
- **wsxd's memory.** wsxd sets `RLIMIT_CORE` to 0 and calls `ptrace(PT_DENY_ATTACH)`, so neither a core file nor a same-user debugger copies its memory.
- **Unreadable item.** An item that exists but cannot be read (the prompt was denied) is an error that names it. wsxd never writes over it.

Linux: the same document as one Secret Service item (libsecret over D-Bus). Without a Secret Service, `wsx secret set` refuses and says why; there is no file fallback. No agent runs on Linux (no Seatbelt), so the threats there are other users and backups.

Never in: a file of wsx's, config, the repo, `tasks.env`, logs, events, the web server's state or media store, the page's storage.

## Who gets a value

| Process | Gets | How |
|---|---|---|
| deploy, release | Global + project | The task host asks wsxd to start it (`run {project, kind, argv, cwd}`) instead of spawning it with `clean_env` (`deploy.rs:458`). wsxd streams the redacted output back, with the exit code. |
| routine, panel | Global + project | wsxd already starts them, whoever added or last changed the routine |
| new owner session | Global + project, when the project's *My new sessions get these* is on (off by default) | `TerminalRuntime::spawn` (`crates/wsx-terminal/src/lib.rs:237`). A session an agent asks for gets none. |
| check | nothing | Stays in the host with `clean_env` |
| agent, worker, chat | nothing | Never sent to wsxd |

## Redaction

Redaction is the second line, not the gate. Before wsxd stores or relays the output of a process it gave values to, it replaces each current value of 8 bytes or more, byte for byte, with `‹NAME›`. That covers:

- routine stdout and stderr, and routine events;
- panel results;
- deploy and release output (`deploys.jsonl`, the follow-up log, the event's last lines).

wsxd holds back the last *longest value − 1* bytes of a stream until its next read, so a value split across two reads is still caught.

Limits:

- A transformed copy (base64, hex, URL-encoded, hashed) or a partial print.
- A value shorter than 8 bytes (`set` warns).
- The live terminal (Ghostty state, scrollback, raw stream), which stays byte-exact.
- Text an agent or the owner writes: agents never hold a value, and what the owner pastes is stored as typed.

This replaces the "Secrets" row of [client-plugins.md](client-plugins.md): known values, not a pattern scrubber. The build edits that row.

## Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Stored: set (CLI stdin, or the web field + passkey)
    Stored --> Stored: set again replaces
    Stored --> InEnv: wsxd starts a project command or an owner session
    InEnv --> Stored: the process ends, its output redacted
    Stored --> Shown: web Show or Copy + passkey
    Shown --> Stored: Hide, hide_after, page hidden, route change
    Stored --> [*]: remove (CLI, or web + passkey)
```

## Web

**Capabilities.** Two, both off by default in the site file:

- `secrets_read`: names, Show, Copy;
- `secrets_write`: set, replace, remove, and the sessions switch.

The web server enforces both bits. wsxd checks every passkey assertion itself, against the public key in the store. So the web server relays a confirm but cannot make one.

**Passkey, once per device.** On a device without one, Settings > Secrets shows *Set up passkey*. It takes a one-time code from the Mac (`wsx web pair --passkey`, as pairing does), then a WebAuthn registration with user verification. Revoking the device drops its key.

**Each reveal and each Save.**

1. wsxd issues a one-use challenge that lasts 60 s.
2. The page calls `navigator.credentials.get` with user verification (Face ID, Touch ID).
3. The server relays the assertion.
4. wsxd checks the signature (ES256, `p256` is already in `Cargo.lock`), the challenge, the origin and rpId, the user-verified flag and the counter.
5. Only then does wsxd answer, with `Cache-Control: no-store`.

**One page**, Settings > Secrets (`#/settings/secrets`):

- **Order.** Global first. Then each project that has secrets, A to Z. Then *Add to a project*: a menu of the projects without secrets, which opens that project's field.
- **A list.** A label (the project's name, or *Global · every project*), an *Add* button, then its rows.
- **A row.** The name, `••••••••`, *Show*, *Copy*, *Replace* and *Remove*. A project's name that is also in Global says *overrides Global*.
- **Sessions switch.** Each project's list ends with the switch *My new sessions get these*.

**Show and Copy:**

- *Show* puts the value under its row, with *hides in m:ss* (the site's `hide_after`). Hide, `hide_after`, the page going hidden and a route change all drop it.
- *Copy* calls `navigator.clipboard.writeText` and toasts "Copied NAME". On a row already shown it needs no second check.

**Add and Replace:**

- *Add* opens one masked field at the top of its list. *Replace* opens the same field with `NAME=` typed.
- The field is a textarea with `-webkit-text-security: disc`, `autocomplete=off`, `autocorrect=off`, `autocapitalize=off` and `spellcheck=false`. Firefox lacks the CSS mask, so there it is a password input that takes one line per Enter.
- *Format:* `NAME=value`, with an optional `export `. `#` comments and blank lines are skipped, and one pair of surrounding quotes is removed. A double-quoted value may span lines (a PEM key). A repeated name keeps its last line.
- *Parsing.* Paste parses at once. Enter parses, except inside an open double quote: there it inserts a newline, and parsing waits until the quote closes.
- *Pending rows.* Each parsed name joins the list as a row marked `new`, `replaces` or `overrides Global`, with its value as `••••` and *Drop*. A bad line is reported by number ("Line 4 skipped: not NAME=value"), never by its text. *Save n* (one passkey check for all of them) and *Cancel* close the field.
- *Remove* asks in the same gate dialog (danger) and saves at once.
- *Keeping pending values.* They stay in the page's memory until Save, Cancel or leaving the page. Switching to a password manager hides the page but keeps them, so the owner can fetch the next value. Only shown values hide.

**One write path.** `POST api/secrets {list: "global"|<project id>, changes: [{name, value?, remove?}], sessions?, assertion}`. wsxd stores all of the changes or none. The answer holds names and times, never a value. The server holds the body in memory only, `zeroize`s it, and logs no body.

**Nowhere kept.** A value lives only in its row's component state. It never goes in `localStorage`, `sessionStorage`, IndexedDB, the URL, the server log or a push. The service worker never answers API requests (`sw.js:23`).

**Audit.** wsxd keeps `{unix_ms, action: set|replace|remove|show|copy|sessions, list, name, by}` in the store's audit, never a value. `by` is `web:<device name>` or `cli`. *Recent* shows the last three lines; `wsx secret list --log` shows all of them.

**Agent links.** A link `#/settings/secrets?add=<project>/<NAME>` opens that list's field with `NAME=` typed. The page takes a name from a link, never a value.

```mermaid
sequenceDiagram
    participant P as Page
    participant S as wsx web serve
    participant D as wsxd
    P->>S: POST challenge (cookie, secrets_read)
    S->>D: challenge
    D-->>S: one-use challenge, 60 s
    S-->>P: challenge
    P->>P: navigator.credentials.get, user verified
    P->>S: POST reveal {list, name, assertion}
    S->>D: reveal + assertion
    D->>D: check signature, challenge, origin, UV, counter, then audit line
    D-->>S: value
    S-->>P: value, no-store
    P->>P: show or copy, drop on hide
```

## CLI

```sh
wsx secret list     [-p <project> | --global] [--json] [--log]  # names and lists; --log: the audit; never a value
wsx secret set      [<NAME>] (-p <project> | --global)            # stdin: the value, or NAME=value lines
wsx secret remove   <NAME> (-p <project> | --global)
wsx secret sessions on|off -p <project>                           # new owner sessions get the project's values
```

- `set <NAME>` reads the value from stdin when stdin is not a terminal, else from a prompt with echo off. `set` without a name reads `NAME=value` lines in the web field's format (`wsx secret set -p wsx < .env`). No flag takes a value, and no command prints one.
- A list is always named (`-p` or `--global`), so a token never lands in Global by default.
- Under the broker only `list` (capability `read`) runs; the others exit 2 for every actor. wsxd refuses `set`, `remove` and `sessions` from a sandboxed peer either way.

## Agents

- `wsx secret list -p wsx` gives `GITHUB_TOKEN  global` and `CLOUDFLARE_API_TOKEN  wsx`, so an agent knows what its project commands will have.
- When a name is missing, the agent says so in its chat with the link: "Set GITHUB_TOKEN for wsx: `#/settings/secrets?add=wsx/GITHUB_TOKEN`". The owner pastes the value there. This needs no new approval kind.
- An agent that needs a token uses a project command that has it (a deploy, or a routine), or asks the owner to make one. A routine it writes names the secret (`$GITHUB_TOKEN`) and never handles the value ("The model").
- The rules gain one line: "A secret's value is never yours: name it, ask the owner to set it, or use a project command that has it."

## Proof

| What | How | Passes if |
|---|---|---|
| No value in anything stored | Integration test in `crates/wsx/tests`: a temporary `WSX_HOME` and a throwaway keychain (`security create-keychain`, which works inside the task boundary). A deploy, a routine and a panel print the value whole and split across writes. | No file under the wsx state, `.work`, the copy or `$TMPDIR` holds the value's bytes. `‹NAME›` stands in each stored output. The store is one item in the throwaway keychain. |
| Override and scope | Same test: `GITHUB_TOKEN` in Global and in `wsx`; a routine in `wsx` and one in another project | Each gets its own list's value; the other project gets Global's |
| Checks get nothing; routines get values | Same test: a check's `env`; a routine added through the broker with `WSX_TASK_ACTOR=chat:main` that prints the value | No stored name in the check. The agent's routine gets the value, and its stored output and event show `‹NAME›`. |
| The routine guard is said | Unit tests on the help of `wsx project routine add` and `edit`, and on the chat instructions | Each holds the guard text |
| No command prints a value | Unit test over the protocol: every request that answers a secret's field | Only `secret_reveal` with a valid assertion carries a value; `wsx secret --help` lists no `get` |
| A sandboxed peer gets nothing | A check run by the host (`wsx task check-run`; Seatbelt does not nest) asks wsxd from under `sandbox-exec` for a session and a `secret set` | The session has no value, and the set is refused with an audit line |
| The broker refuses | A worker runs `wsx secret set`, and `wsx session send-text` on a project whose sessions get values | exit 2 |
| Reveal is gated | `test-web-client.py --part chat` with a software ES256 authenticator in the fixture (Node `crypto`, as `web-push-fixture.mjs` does) | 403 without `secrets_read`. 401 `confirm_required` without an assertion. 401 for a reused challenge and for an assertion the server forged without the device key. 200 + `no-store` with one. The server log and `<state>/web/` hold no value. The audit line names device and secret, no value. |
| Setup is gated and never echoes | `--part chat`, the same authenticator | `POST api/secrets` answers 403 without `secrets_write` and 401 without an assertion. With one, 200 and an answer without the value. A Save with one bad change stores none. One audit line per change. |
| The web journey | `test-web-client.py --part chat --browser` | The list shows Global and the projects, every value hidden. Show reveals one, and Hide drops it. Copy puts it in the clipboard and toasts. A pasted `.env` in `wsx` lists `new`, `replaces` and `overrides Global`, and an open double quote takes Enter as a newline. Then the page goes hidden and comes back: the pending rows and their values are still there and the shown value is hidden. Save lists the names masked. |

## Pictures

`node docs/design/secrets/render.mjs` draws them with the client's `app.css`, theme tokens and components (`Notices`, `toast`, `confirmDialog`). It lints each picture with `scripts/design-lint.js` and checks that the mermaid blocks render. `mock.css` holds the only new rules.

| | 390 px | 1280 px |
|---|---|---|
| Global and three projects, every value hidden | ![](secrets/list-390-dark.png) ![](secrets/list-390-light.png) | ![](secrets/list-1280-dark.png) ![](secrets/list-1280-light.png) |
| One value shown | ![](secrets/shown-390-dark.png) ![](secrets/shown-390-light.png) | ![](secrets/shown-1280-dark.png) ![](secrets/shown-1280-light.png) |
| A `.env` pasted into `wsx`: three rows to save, one bad line | ![](secrets/paste-390-dark.png) ![](secrets/paste-390-light.png) | ![](secrets/paste-1280-dark.png) ![](secrets/paste-1280-light.png) |
| The reveal gate | ![](secrets/gate-390-dark.png) ![](secrets/gate-390-light.png) | ![](secrets/gate-1280-dark.png) ![](secrets/gate-1280-light.png) |
| The Save gate | ![](secrets/save-390-dark.png) ![](secrets/save-390-light.png) | ![](secrets/save-1280-dark.png) ![](secrets/save-1280-light.png) |

## Open choices

1. **Storage.** One login-Keychain item, or a Keychain key plus an encrypted file in wsx state. *Recommend the one item*: no file to find or copy, names hidden too, one prompt per rebuild.
2. **Routines an agent added or changed.** *Decided (owner)*: every routine gets values; wsx instructs the agent to use a secret by name only, and output stays redacted. An agent that ignores the instruction can still reach a value.
3. **Owner sessions.** A per-project switch, off by default, or never. *Recommend the switch, off*: a shell with a token is handy, but an agent started in it inherits the token.
4. **The gate.** A passkey check per reveal and per Save, or one check that opens a short window. *Recommend per action*: they are rare, and a window gives a stolen unlocked phone free time.
5. **The Mac's pasteboard.** Deny `com.apple.pasteboard.1` to every agent profile. *Recommend yes*, after a check that headless Chrome still runs without it.
