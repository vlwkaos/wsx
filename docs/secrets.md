# Secrets

Status: built (#605), as agreed with the owner in #586 and wsx 6678.

The owner (2026-12-04): "a properly secure gated way on wsx to store secrets that can be silently read (that is not used and shown on transcription but just as env on device wise) and a web client that shows and hides secret for copying."

Later:

- wsx 6401: "세팅은 ui통해 안전하게 할 수 있도록한다": setup is done safely through the UI.
- On the per-command wiring design: "이런식으로는 어렵다" (too hard).
- "근데 너무 뻔한 경로에 저장하거나 뭐 이런건 지양해야해. 우리가 원하는 건 캡슐화하는 것도 있어. 보안 관점에서 더 간단하면서 좋게 구성해봐" (avoid an obvious storage path; encapsulate; simpler and better for security).

## Code

| Part | Where |
|---|---|
| Contract: the document, requests, answers, `.env` rules, redaction | `crates/wsx-core/src/secret/` (`mod.rs`, `dotenv.rs`, `redact.rs`) |
| The store's owner, peer rules, deploy runs | `crates/wsx-daemon/src/secret.rs` |
| The Keychain item (macOS FFI), the Secret Service item (Linux `secret-tool`) | `crates/wsx-daemon/src/secret_keychain.rs` |
| Passkey registration and assertions | `crates/wsx-daemon/src/secret_passkey.rs` |
| Values in env: routines, panels, new sessions | `routine.rs` (`RunSpec.env`), `wsx-core/src/panel.rs` (`run`), `sessions.rs` (`spawn_runtime`) |
| Deploys and releases | `crates/wsx/src/task/cmd/deploy.rs` (`run_in_wsxd`) |
| Checks get no name | `crates/wsx/src/task/host.rs` (`clean_env`, `kept_env`) |
| CLI | `crates/wsx/src/cli/secret.rs` |
| Broker | `crates/wsx/src/task/broker.rs` (`secret_allowed`), `cli/secret.rs` (`refuse_agent_session`) |
| Web | `crates/wsx-web/src/http.rs` (`api/secrets*`), `crates/wsx-web/web/secrets.js` |

Before the store, `plain_text` (panel.rs) stripped only ANSI codes, `tasks.env` was the only env a project command could name, and a trusted agent reached wsxd's socket, which starts any command.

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

That text (`secret::ROUTINE_GUARD`) is in:

- `crates/wsx/src/cli/args.rs`: the doc comments of `RoutineCmd::Add` and `RoutineCmd::Edit`, which `wsx project routine add|edit --help` shows (`task/args.rs` reuses `RoutineCmd`);
- `crates/wsx/src/task/args.rs`: the `Routine` variant's doc, the line `wsx project --help` lists (a routine names a secret, never its value);
- `crates/wsx/src/task/instructions.rs`: the chat instructions, after the sentence that names `wsx project` (routines);
- [tasks.md](tasks.md) "Routines".

Routine output and events stay redacted ("Redaction").

wsxd reads who speaks once per connection, after its hello (`peer::Peer`, which also decides [who may stop or replace wsxd](daemon-live-upgrade.md#who-may-stop-or-replace-wsxd)): `LOCAL_PEERPID`, then `sandbox_check(pid, NULL, 0)`, and the hello's `actor` (`WSX_TASK_ACTOR`, which every client sends when it is set). A sandboxed peer counts only when wsxd itself runs outside a sandbox: a wsxd a test starts inside a task's boundary shares the boundary with its peers. A process wsxd starts with no peer (a restored pane) gets no value.

## Threat model

| Reader | Reaches today | Reaches after | Cannot stop |
|---|---|---|---|
| Trusted Claude lead or worker (Seatbelt, trusted profile) | Home but `~/.ssh` `~/.aws` `~/.gnupg`. Keychain reads. wsxd's socket, so any command. | Not wsxd's socket ([who may stop or replace wsxd](daemon-live-upgrade.md#who-may-stop-or-replace-wsxd)). Names (`wsx secret list`). `‹NAME›` in outputs. The store's Keychain item names only wsxd, so `security find-generic-password` raises a prompt that names `security`, which the owner denies. wsxd starts nothing with values for it, and takes no write from it. The broker allows `wsx secret list` only. | Code it lands, or (the lead) writes in the main checkout, that a project command runs. That code can send a value anywhere or print it transformed. A routine it writes (row "An agent that writes a routine"). A value the owner pastes into a chat. The owner pressing Allow on a Keychain prompt for some other program. |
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
- **Panes.** A sandboxed peer, or one with an actor, also neither acquires, views, sends a prompt or a later exchange round to, nor waits on or gets an exchange in a pane whose process started with values (`secret::guard_panes`). wsxd records that on the pane when it starts it and carries it through a live handoff, so it holds after the switch is off and while the store is loading or unreadable.
- **Audit.** A refusal repeated by one peer moves its line's time; refusals leave first when the audit is full.
- **Unreadable item.** An item that exists but cannot be read (the prompt was denied) is an error that names it. wsxd never writes over it. Routines and panels then run without values; a deploy gets none either and `wsx secret list` names the error.
- **A sandboxed wsxd.** The item trusts the `wsxd` binary, so an agent that started that binary itself would read every value. A wsxd inside a sandbox therefore never opens the login keychain: only a keychain file `WSX_SECRET_KEYCHAIN` names, outside `~/Library/Keychains` (the tests' throwaway keychain).
- **Loading.** wsxd reads the item on a thread of its own as it starts, so a Keychain prompt after a rebuild holds no client. A routine, a panel or a deploy waits for it; a new session does not and starts without values until it is read.

Linux: the same document as one Secret Service item (libsecret over D-Bus). Without a Secret Service, `wsx secret set` refuses and says why; there is no file fallback. No agent runs on Linux (no Seatbelt), so the threats there are other users and backups.

Never in: a file of wsx's, config, the repo, `tasks.env`, logs, events, the web server's state or media store, the page's storage.

## Who gets a value

| Process | Gets | How |
|---|---|---|
| deploy, release | Global + project | The CLI asks wsxd to start it (`secret` action `run {project, argv, cwd, env, timeout_ms}`) instead of spawning it with `clean_env`. `env` is the CLI's own environment without what `clean_env` drops. wsxd starts it through the routine supervisor (`wsxd __wsx_routine_run`, its own process group), which outlives wsxd: a deploy may restart wsxd (`wsx daemon restart`). wsxd answers `started {dir, pid}`; the supervisor writes the redacted output, stderr merged, to `<dir>/stdout.log` and `<dir>/result.json` when it ends; the CLI waits for that file, reads the end of the output and removes the folder. A sandboxed peer's run gets no value. |
| routine, panel | Global + project | wsxd already starts them, whoever added or last changed the routine |
| new owner session | Global + project, when the project's *My new sessions get these* is on (off by default) | `spawn_runtime`, for a create, split or restart that an owner's connection asks for. A session an agent or a sandboxed peer asks for gets none, nor does a restored one, nor wsx's own: a chat's or the lead's hidden session (`task::launch_chat`) and a task's host ask through `Client::acting_for`, so its runner and every command its broker runs have no value. |
| check | nothing | `host::clean_env` drops every stored name too, so a host started from a session with values hands none on. Names come from wsxd (`secret::stored_names`); none when no wsxd runs or it has no store. When wsxd cannot name them (the store still loading behind a Keychain prompt, or unreadable) the check gets only an allow list of the host's environment (`host::CHECK_ENV`: `PATH`, `HOME`, the locale, `XDG_*` folders, Cargo's and rustup's, `SSH_AUTH_SOCK`, `WSX_HOME`). |
| agent, worker, chat | nothing | Never sent to wsxd |

## Redaction

Redaction is the second line, not the gate. Before wsxd stores or relays the output of a process it gave values to, it replaces each current value of 8 bytes or more, byte for byte, with `‹NAME›`. That covers:

- routine stdout and stderr, and routine events;
- panel results;
- deploy and release output (`deploys.jsonl`, the follow-up log, the event's last lines).

wsxd holds back the last *longest value − 1* bytes of a stream until its next read, so a value split across two reads is still caught (`RedactingWriter`). A kept tail is redacted with that many bytes more before it (`redact_tail`), so a value its start would cut is still replaced whole. A routine's output is redacted before its head and tail are cut.

Checks are not redacted: they never get a value.

Limits:

- A transformed copy (base64, hex, URL-encoded, hashed) or a partial print.
- A value shorter than 8 bytes (`set` warns).
- The live terminal (Ghostty state, scrollback, raw stream), which stays byte-exact.
- Text an agent or the owner writes: agents never hold a value, and what the owner pastes is stored as typed.

This replaces the "Secrets" row of [client-plugins.md](design/client-plugins.md): known values, not a pattern scrubber.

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

**Capabilities.** Two, both off by default in the site file (`access.capabilities`), and `[secrets] hide_after` (seconds a shown value stays, default 30):

- `secrets_read`: names, Show, Copy;
- `secrets_write`: set, replace, remove, and the sessions switch.

The web server enforces both bits; a reveal needs `secrets_read` even with `secrets_write`. Global shows only on a site that reaches every project (`projects = "all"`): its values go to all of them. wsxd checks every passkey assertion itself, against the public key in the store. So the web server relays a confirm but cannot make one: no value leaves wsxd for it without the device's signature. It is still a process of the owner's outside any sandbox, so it could write as the CLI does. The page cannot show what a passkey prompt confirms: the passkey stops a stolen cookie, not a server that is no longer wsx's.

| Route | Needs | Answer |
|---|---|---|
| `GET api/secrets` | `secrets_read` or `secrets_write` | `{lists, projects, recent, passkey, write, hide_after}`: names only |
| `POST api/secrets/challenge {purpose, list?}` | `secrets_read` (reveal), `secrets_write` (save) | `{challenge, credential_id, rp_id}`; 401 `confirm_required` on a device without a passkey |
| `POST api/secrets/reveal {list, name, copy, assertion}` | `secrets_read` | `{name, value}` with `Cache-Control: no-store` (every API answer has it) |
| `POST api/secrets {list, changes, sessions?, assertion}` | `secrets_write` | `{list, saved: [{name, action}], unix_ms}` |
| `POST api/secrets/passkey {code, registration}` | either | `{ok}` |

A challenge is bound to the device and to what it confirms: a reveal names its list and NAME, a Save the SHA-256 of its list, changes (a value as its own hash) and switch (`save_digest`, which the page computes too). It is spent by its first use, right or wrong. A device has one pending challenge, so wsxd gives none to a sandboxed or agent peer, whose request would void the owner's.

**Passkey, once per device.** On a device without one, Settings > Secrets shows *Set up passkey*. It takes a one-time code from wsxd (`wsx web pair --passkey`, 5 minutes, one use), then a WebAuthn registration with user verification over that code. wsxd keeps the key from `getPublicKey()` (ES256 only), the origin and its host as rpId. A WebAuthn rpId is a domain: a site on `127.0.0.1` has no passkey, one on `localhost` or a name does. Revoking the device (`wsx web devices --revoke`) drops its key.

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
- Under the broker only `list` (capability `read`) runs; the others, and `wsx web pair --passkey`, exit 2 for every actor. wsxd refuses `set`, `remove`, `sessions` and passkey codes from a sandboxed peer or one with an actor either way, with an audit line (`refused`).
- For an agent (`WSX_TASK_ACTOR`), `wsx session create|send-text|prompt|peek` on a project whose sessions get values exit 2.

## Agents

- `wsx secret list -p wsx` gives `GITHUB_TOKEN  global` and `CLOUDFLARE_API_TOKEN  wsx`, so an agent knows what its project commands will have.
- When a name is missing, the agent says so in its chat with the link: "Set GITHUB_TOKEN for wsx: `#/settings/secrets?add=wsx/GITHUB_TOKEN`". The owner pastes the value there. This needs no new approval kind.
- An agent that needs a token uses a project command that has it (a deploy, or a routine), or asks the owner to make one. A routine it writes names the secret (`$GITHUB_TOKEN`) and never handles the value ("The model").
- The chat instructions say: "A secret's value is never yours: name it, ask the owner to set it, or use a project command that has it." (`secret::VALUE_RULE`), with the routine guard (`secret::ROUTINE_GUARD`).

## Proof

| What | How | Passes if |
|---|---|---|
| No value in anything stored; override and scope; checks get nothing, routines get values | `crates/wsx-daemon/tests/secret_store.rs`: a temporary wsx home and a throwaway keychain (`security create-keychain`, which works inside the task boundary). A deploy, a routine (one added with `WSX_TASK_ACTOR=chat:main`) and a panel print the value whole and split across writes; a task's check prints its env. `GITHUB_TOKEN` in Global and in `demo`, routines in `demo` and `other`. | No file under the wsx state, `.work`, the copy or `$TMPDIR` holds a value's bytes. `‹NAME›` stands in each stored output. The store is one item in the throwaway keychain. Each project's routine gets its own list's value. No stored name in the check. |
| The routine guard is said | `cli::tests::secret_tests`, `task::instructions::secret_tests` | `wsx project routine add|edit --help` and the chat instructions hold the guard |
| No command prints a value | `wsx-daemon` `secret::tests::only_a_confirmed_reveal_carries_a_value`; `wsx secret --help` | Only a reveal with a valid assertion carries a value; a forged, reused or other-purpose assertion and a sandboxed peer get none; `wsx secret` has no `get` |
| A sandboxed peer gets nothing | `crates/wsx-daemon/tests/secret_sandbox.rs`, run by the host (`wsx task check-run`; Seatbelt does not nest) | A session asked for from under `sandbox-exec` has no value, and its `secret set` is refused with an audit line. It and a `WSX_TASK_ACTOR` wsx cannot peek an owner session that started with values, also after the switch is off and after `wsx daemon restart`; a later session they can |
| The broker refuses | `secret_store.rs`: `wsx secret set` as a worker, `wsx session send-text` as a chat on a project whose sessions get values | exit 2 |
| wsx's own sessions get nothing; a deploy outlives wsxd | `secret_store.rs`: with demo's switch on, the chat runner's environment (`ps -E`); a deploy that runs `wsx daemon restart` | No stored name in the runner, so none in what its broker runs. The deploy is recorded as a success and its output holds `‹DEPLOY_KEY›` |
| A check starts only with names | `secret::tests::stored_names_are_empty_only_when_no_wsxd_runs` | No wsxd: no names. A wsxd that cannot be asked: an error, so the check keeps only `host::CHECK_ENV` |
| Reveal and setup are gated | `test-web-client.py --part chat` (`scripts/web_passkeys.py`) with a software ES256 authenticator (`scripts/webauthn-fixture.mjs`, Node `crypto`) | 403 without the capability, 401 `confirm_required` without an assertion, 401 for a reused challenge and a forged assertion, 200 with one. A Save with one bad change stores none, one audit line per change. The server log and `<state>/web/` hold no value. |
| The web journey | `test-web-client.py --part chat --browser`: Chrome's virtual authenticator (CDP `WebAuthn`) | Lists hidden; Show reveals, Hide drops; Copy toasts; a pasted `.env` lists `new`, `replaces`, `overrides Global`; an open double quote takes Enter as a newline; the page hidden keeps the pending rows and hides the shown value |
| No agent reaches the pasteboard | `task::boundary::pasteboard_tests`, run by the host | Every profile denies `com.apple.pasteboard.1`; `pbpaste` fails under it; headless Chrome renders under it, with `--no-sandbox`: its own sandbox cannot start inside any Seatbelt profile |

## Pictures

The agreed mockups. `node docs/design/secrets/render.mjs` draws them with the client's `app.css` (its `.secret` rules are the page's), theme tokens and components (`Notices`, `toast`, `confirmDialog`).

| | 390 px | 1280 px |
|---|---|---|
| Global and three projects, every value hidden | ![](design/secrets/list-390-dark.png) ![](design/secrets/list-390-light.png) | ![](design/secrets/list-1280-dark.png) ![](design/secrets/list-1280-light.png) |
| One value shown | ![](design/secrets/shown-390-dark.png) ![](design/secrets/shown-390-light.png) | ![](design/secrets/shown-1280-dark.png) ![](design/secrets/shown-1280-light.png) |
| A `.env` pasted into `wsx`: three rows to save, one bad line | ![](design/secrets/paste-390-dark.png) ![](design/secrets/paste-390-light.png) | ![](design/secrets/paste-1280-dark.png) ![](design/secrets/paste-1280-light.png) |
| The reveal gate | ![](design/secrets/gate-390-dark.png) ![](design/secrets/gate-390-light.png) | ![](design/secrets/gate-1280-dark.png) ![](design/secrets/gate-1280-light.png) |
| The Save gate | ![](design/secrets/save-390-dark.png) ![](design/secrets/save-390-light.png) | ![](design/secrets/save-1280-dark.png) ![](design/secrets/save-1280-light.png) |

## Decisions

The owner (wsx 6678) said yes to each recommendation:

1. **Storage.** The whole store is one generic-password item in the login keychain, opened only by wsxd. No file.
2. **Routines an agent added or changed.** Every routine gets Global plus its project's values, whoever wrote it. wsx's instruction text is the guard (`secret::ROUTINE_GUARD` in `wsx routine add|edit --help`, `wsx project --help` and the chat instructions; [tasks.md](tasks.md) "Routines"). An agent that ignores it can still reach a value.
3. **Owner sessions.** A per-project switch *My new sessions get these*, off by default.
4. **The gate.** A passkey check for each reveal and each Save, with no window.
5. **The Mac's pasteboard.** Every agent profile denies `com.apple.pasteboard.1` (`boundary.rs` `PASTEBOARD_DENY`); headless Chrome still runs under it.
