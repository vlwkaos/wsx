# Secrets access: a handshake instead of env files

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/secrets-access` names it)._

Status: design, not built. Asked by the owner in wsx 8157 (2026-12-15):

> "env랑 secret 같은거 관리하는거 만들어주라 파일로 돌아다니지않게하고 약간 handshake? 뭐이런거해서 권한? 액세스관리 포함하고 그 프로젝트에 허용하는거 외 더 안전하게하려면?"

It extends [docs/secrets.md](../../secrets.md) (built in #605). That document stays the contract of what exists. This one says what changes. Earlier words of the owner that bind it: no per-command wiring by hand ("이런식으로는 어렵다"), and no obvious storage path ("캡슐화").

## The answer in one paragraph

Add one command, `wsx secret exec -- <cmd>`. It asks wsxd to start `<cmd>` in the owner's terminal, as a process **wsxd itself starts**, so a value still never leaves wsxd except in the environment of a child wsxd spawned. wsxd looks at who asks and at what it is asked to run, then answers per name: a name is given at once, or held for the owner's passkey on the phone, or refused. An approval is a **grant** kept in the same Keychain item, tied to the command's fingerprint and the names, with an end time, listed in Settings with *Revoke*. A scan finds the `.env` files of the registered projects, imports them with one passkey check, and `wsx secret retire` deletes them. Agents can no longer read or write `.env` files at all. Nothing new is wired by hand: a project's command works as soon as the owner puts `wsx secret exec --` before it, and the owner never lists names.

## Verified gaps

Each row was checked in the code or on disk. Rows 5 to 8 are new.

| # | Gap | Evidence |
|---|---|---|
| 1 | `.env` files sit in project folders and nothing finds, imports or retires them. `.gitignore` hides them (`.gitignore:12 .env*`), so git never shows a new one. Agents can read them, so their content reaches a remote provider's transcript. | A depth-3 `find ~/ws -name '.env*'` (paths only, no value read) lists `kakaotechcurriculum/.env`, `pizzahouse/matrix-channel/.env` and `web/pyt/.env`, and `.env.example` in `polyedger`, `vidrotor` and `mentoring/.retired`. `crates/wsx/src/task/boundary.rs` denies `.ssh`, `.aws`, `.gnupg` (`SECRETS`, line 31) but no `.env`. |
| 2 | No handshake: a process gets every Global and project value at start, for its life. | docs/secrets.md "Who gets a value" |
| 3 | No per-name scope below the project. | docs/secrets.md "The model": "Every command of a project gets every value" |
| 4 | A process wsxd did not start (dev server, script in a terminal) has no way to a value but a file or the owner-session switch, which gives every value to every command of the session. | docs/secrets.md "Who gets a value", owner sessions |
| 5 | Sensitivity does not exist, so a deploy token and a public site URL are treated the same. | `secret/mod.rs` document: `{NAME: value}` only |
| 6 | A routine an agent wrote gets every value silently, and the routine store records no author, so wsxd cannot even tell. This is the largest open row in the threat table ("An agent that ignores the instruction can still reach a value"). | docs/secrets.md decision 2; `crates/wsx-core/src/routine/mod.rs` has no author field |
| 7 | wsxd learns only pid, sandbox state and `actor` of a peer. No executable path, no signature, no audit-token version. | `crates/wsx-daemon/src/peer.rs` (`of`, `sandbox_of`, `confined`); `LOCAL_PEERTOKEN` is already used on the client side (`runtime/client.rs:820`) |
| 8 | A new worktree gets `.env` files by copying: `copy.include` (`wsx.config.yml` `copy:`, or git config `copy.include` in the legacy `.gtrconfig`) is globbed in the main checkout and each match is copied by `hooks::copy_env_files` (`crates/wsx-core/src/hooks.rs:9`, called at `crates/wsx-core/src/ops.rs:619`). A `.env` pattern there puts the file in a second folder. | `docs/configuration.md` "copy:"; registered projects checked below |

## The handshake

### Options

| | A. wsxd starts the command, the client proxies the terminal (recommended) | B. wsxd gives the values to the `wsx` client, which execs the command | C. A named pipe or `/dev/fd` file standing in for `.env` |
|---|---|---|---|
| A value leaves wsxd | Only in the environment of a child wsxd spawned: the rule of docs/secrets.md holds | In an answer, into a client process | In a file-like path another process can open |
| What the owner is shown | What wsxd really spawns (it resolves and hashes the program itself) | What the client says it will run. A `wsx` started with `DYLD_INSERT_LIBRARIES` (ad-hoc signed, no hardened runtime) could say one thing and run another | Nothing: the reader is anonymous |
| Cost to build | Reuses the pane runtime and `secret::guard_panes`; adds a client that forwards bytes, size changes and signals (like `ssh`) | Smallest | Small, but anonymous |
| Revoke | wsxd owns the process group and can stop it | wsxd cannot stop a process it did not start | Cannot |
| Verdict | **Recommended** | Rejected: the prompt can lie, no revoke | Rejected: no identity |

**A in detail.** `wsx secret exec [-p project] [--only NAME,…] -- <argv>` sends one `secret` action `exec {cwd, argv, env, size, only?}` and keeps the connection. wsxd spawns `<argv>` in a PTY it owns (the machinery of an owner session), the client puts its terminal in raw mode and forwards bytes, resize and signals, and exits with the child's code. The child is a pane marked `secret_panes`, so an agent or sandboxed peer neither types into nor reads it (`secret::guard_panes`). The pane is hidden from the session list until the owner opens it (choice 6). Limit: a command that must be the child of another tool (an IDE debugger, a launchd service) cannot run this way.

### Who asks (checked by wsxd, in this order)

| Check | How | Refusal | New? |
|---|---|---|---|
| Same user | `LOCAL_PEERTOKEN` audit token, euid | `refused: other_user` | token read is new on the daemon side |
| Not reused | The token carries the pid version, so a recycled pid is a different token | `refused: peer_gone` | new |
| Not sandboxed, no actor | `sandbox_check`, hello `actor` (`peer::Peer`) | `refused: agent` (a line in the audit, as today) | no |
| Requester program | `proc_pidpath`, owned by the user or root, not group or world writable, and the same code hash (`cdhash`) as the `wsx` next to wsxd, recorded when wsxd starts. Recorded in the audit and shown on the prompt as the asking program | `refused: requester` | new. A tripwire only: malware can run the real `wsx` (see the threat table) |
| Folder is a project | `realpath(cwd)` is inside a registered project or one of its worktrees. A symlink out is resolved first | `refused: folder` (none of the project's names are given) | new |
| No agent attached to the asking pane | The pane `WSX_PANE_ID` names has an adapter-reported agent in a generation-authorized state. Never from a process tree (AGENTS.md "wsxd is runtime authority") | Every name, also non-sensitive, needs approval, and the prompt says "asked from a pane where Claude runs" | new rule on an existing signal |

### What is asked to run (resolved by wsxd, never by the client)

The **fingerprint** is `sha256` over: the resolved program (via the client's `PATH`, shown as a full path; its `cdhash` or file hash), `argv`, and one script or manifest the program reads by name:

| Command | Hashed besides the program and `argv` |
|---|---|
| `node server.js`, `python sync.py`, `bash run.sh` | the script file |
| `pnpm dev`, `npm run x`, `yarn x` | `package.json` of `cwd` |
| `make x`, `just x` | the `Makefile` or `justfile` |
| `wrangler deploy`, any compiled tool | nothing more |

This is a **tripwire, not a proof**: it catches a swapped program, a shadowed `PATH` entry, an edited `argv`, an edited script or `package.json`. It does not cover the code those load (`src/`, `node_modules`). An agent that edits `src/` keeps a granted command's grant. The honest sentence for the owner: *a grant says "this command line, from these files, may have these names until this time"*.

### Policy: what each name does

Two classes per name, set by the owner (a switch on the row, default off) and offered at import by suffix (choice 1):

| Name | Asks from `exec` | Daemon-started project command (deploy, release, routine, panel) |
|---|---|---|
| ordinary | given at once, one audit line per command per day | given, as today |
| sensitive | held for approval; one passkey check covers every sensitive name of the request | given for a deploy or release (landed code, behind land and deploy approvals); for a routine **changed by an agent** it is held until the owner approves that routine's current text (closes gap 6); a routine the owner wrote runs as today |

- **Global** names follow the same classes. A Global name is given to a command in any project folder, as today.
- **`--only A,B`** narrows a request to those names. The default is all names of the project and Global. wsxd cannot see which variables a child reads, so narrowing is by request, plus the owner's *Narrow* switch on a grant (below).
- **Held routines.** A routine that fires at 03:00 cannot get a tap. It waits as a "needs you" item on the web home and is skipped with a recorded event after its window (default 1 hour). Nothing else about the run changes.
- **Approval prompt text** is built by wsxd, not the client: the resolved program path, `argv` shown with control characters escaped and cut at 200 characters (the full text hashes into the fingerprint), the folder and project, the asking program, whether the file hash is new or changed since the last grant, and the names. The push for a waiting request carries no name: "A command in pyt waits for approval".

### CLI

| Command | Does | Under the broker |
|---|---|---|
| `wsx secret exec [-p project] [--only A,B] -- <cmd>` | the handshake | exit 2 |
| `wsx secret grants [-p project] [--json]` | lists grants and running commands (names, never values) | allowed (`read`) |
| `wsx secret revoke <grant id>` | revokes and stops its running children | exit 2 |
| `wsx secret ask NAME -p project on\|off` | marks a name ask-first | exit 2 |
| `wsx secret scan [-p project]` | lists env files, names only | allowed (`read`) |
| `wsx secret retire -p project` | deletes imported files after the comparison | exit 2 |
| `wsx secret guard install` | opt-in pre-commit hook | exit 2 |

`list`, `set`, `remove` and `sessions` are unchanged ([docs/secrets.md](../../secrets.md) "CLI").

### Lifecycle of a grant

```mermaid
stateDiagram-v2
    [*] --> Requested: exec asks for sensitive names (fingerprint, names)
    Requested --> Granted: passkey assertion over the request digest
    Requested --> Denied: Deny, or no answer in 120 s
    Granted --> Used: the same fingerprint asks again before the end time
    Used --> Granted: the child ends
    Granted --> Expired: end time passes
    Used --> Expired: end time passes (a running child is not stopped, unless choice 3)
    Granted --> Revoked: Revoke in Settings or wsx secret revoke
    Used --> Revoked: Revoke stops the child's process group
    Expired --> [*]
    Revoked --> [*]
    Denied --> [*]
```

What moves each state. A changed fingerprint is not a state change: it is a new request, and the old grant stays until its end time.

| Move | Moved by | Recorded |
|---|---|---|
| requested | `exec` with a sensitive name not covered by a live grant | `request` line: names, fingerprint prefix, program, folder |
| granted | one passkey assertion by a paired device with `secrets_write`, over `sha256(request id, project, names, fingerprint, end time)`; a challenge lives 60 s and is spent by its first use (the rule of docs/secrets.md "Web") | `grant` line, device name |
| used | an `exec` whose fingerprint and every sensitive name match a live grant; no tap | `use` line, once per grant per day with a count |
| expired | wsxd's clock, injected in tests | nothing (the grant row shows "expired") |
| revoked | the owner; the answer lists the running children it stopped | `revoke` line |
| denied | the owner, or the 120 s window; the client exits 75 with "not approved" | `deny` line |

A grant is **not a token**. Nothing leaves wsxd that a thief could replay: the row matches only a live peer whose fingerprint equals it, and the approval assertion is bound to one request digest and spent once.

```mermaid
sequenceDiagram
    participant T as Terminal (wsx secret exec)
    participant D as wsxd
    participant W as Phone (web, passkey)
    T->>D: exec {cwd, argv, env, size}
    D->>D: peer checks, resolve program, fingerprint, policy per name
    alt every name ordinary, or a live grant matches
        D->>D: spawn child in a PTY with the values
        D-->>T: started, bytes both ways
    else sensitive name without a grant
        D->>W: need (no names in the push)
        W->>D: challenge for this request
        D-->>W: digest of request, names, end time
        W->>D: passkey assertion
        D->>D: verify, store the grant, audit
        D->>D: spawn child with the values
        D-->>T: started, bytes both ways
    end
    T->>D: child ends (or Revoke)
    D-->>T: exit code
```

### Settings

Settings > Secrets gets two more sections beside the values: **Access** (running now with *Stop*, grants with *Revoke* and *Narrow*, recent lines) and **Files** (below). Approving is its own page the push opens.

| Approval | Access | Files |
|---|---|---|
| approve-390-dark.png approve-390-light.png | grants-390-dark.png grants-390-light.png | scan-390-dark.png scan-390-light.png |

| Values: a lock per row | Remove |
|---|---|
| values-390-dark.png values-390-light.png | remove-390-dark.png remove-390-light.png |

`CHROME_NO_SANDBOX=1` is needed inside a wsx task boundary only. `node docs/design/secrets/render.mjs --out docs/design/secrets-access --doc docs/design/secrets-access/README.md --screens approve,grants,scan,values,remove --widths 390` draws them with the client's own classes and runs `scripts/design-lint.js` on each. The renderer and mock page are the existing ones, extended in place.

## Worktrees and task copies

The scope is the **project**, not the folder, so a worktree needs no copy.

- **Which project.** wsxd takes `realpath(cwd)` and finds the registered project whose Git worktree list holds it (Git stays authoritative for worktree paths). A worktree of `pyt`, a task copy such as `wsx-t684` and the main checkout are the same project and get the same names.
- **Which grant.** The fingerprint hashes file contents and `argv`, never the folder. One grant covers every worktree whose program and script are the same. A worktree whose `package.json` differs asks again, which is the right answer.
- **Task copies.** A task's worker and checks run sandboxed or as an actor: they get nothing and cannot run `exec`, as today. The owner's `wsx secret exec` in a task copy works as in any worktree. Deploys and routines keep running in the main checkout.
- **Nothing is copied.** After import and retire, no folder of a project holds a value, so a worktree, a backup of it or a synced copy holds none.

**What happens to a `.env` pattern in `copy.include`.** One function, `secret::is_env_file(relative path)`, owns what an env file is (`.env`, `.env.*`, `*.env`, not `.example`, `.sample`, `.template`). The scan, the boundary rule, the land check and the copy share it.

| State of the project | `copy_env_files` on worktree create | Shown |
|---|---|---|
| The store holds at least one name for the project | Skips every match of `is_env_file`; other patterns (`.tool-versions`) copy as before | The existing `warning` of create: "`.env` not copied: values come from the store (`wsx secret exec -- <command>`)" |
| The store holds none, or wsxd cannot answer | Copies as today, so nothing breaks before the import | "`.env` copied: import it with `wsx secret scan`" |
| Any | The config is never rewritten and the create is never refused | The config load notice (`ProjectConfig.notice`) and the config modal say the pattern is redundant |

Why not refuse, and why not import on sight: a refused create blocks work for a config line, and an import needs the owner's passkey while the creator may be an agent through the broker. wsxd answers "does this project have names" through `secret::stored_names`, the call a task's check host already uses.

**Registered projects checked** (19 in `config-v2.toml`; `wsx.config.yml` and the legacy `.gtrconfig`; patterns only, no file read for values): none has a non-empty `copy.include`. `wsx` has `include: []`; `pyt`, `pizzahouse` and `iam-studio` have a `wsx.config.yml` with no `copy:` section; the other 15 have neither file. So no worktree of any registered project receives a copied `.env` today (a new `pyt` worktree has none, which is the owner's pain), and this rule changes nothing for them now. It matters when someone adds the pattern.

## Adding and removing

One place, few steps. Almost all of it exists (#605); the design adds a lock and two confirmations.

| Want | Web (Settings > Secrets > Values) | CLI | Steps |
|---|---|---|---|
| Add one or many | *Add* on a list, or *Add to a project*; paste `NAME=value` lines or a whole `.env`; every line becomes a pending row; *Save n* | `wsx secret set -p pyt < .env`, or `wsx secret set NAME -p pyt` | 3 taps and 1 passkey (paste is one of them) |
| Import a file from a project | Files > *Import* | `wsx secret scan` then the same Save | 1 tap and 1 passkey |
| Ask first for a name | The lock on its row. Names matching the suffix rule start locked at import (choice 1) | `wsx secret ask NAME -p pyt on\|off` | 1 tap. Turning it **off** needs a passkey check (it weakens a name); turning it on does not |
| Replace | *Replace* on the row, same field | `wsx secret set NAME -p pyt` | as Add |
| Remove | *Remove* on the row: one dialog that says how many grants use the name and end with it, then one passkey check; it saves at once | `wsx secret remove NAME -p pyt` prints the name, the list and the grant count and asks y/N once on a terminal (`--yes` for scripts; agents are refused either way) | 1 tap and 1 passkey |

- A pasted `.env` imports all its lines: the parser, the line-number errors and the *new / replaces / overrides Global* marks are the existing ones ("Add and Replace" in docs/secrets.md).
- Removing a name ends the grants that name it and stops no running child (choice 3 decides that).
- Worktrees, task copies and new commands see an added or removed name at their next start; nothing is copied or edited per folder.

The pictures of the lock and the Remove dialog are in "Settings" above.

## `.env` retirement

| Step | What | Who |
|---|---|---|
| Find | `wsx secret scan [-p project]` and Files list `.env` and `.env.*` in each registered project and its worktrees (four levels deep, `node_modules` and `target` skipped): path, names, age. `.env.example`, `.sample`, `.template` are listed as *names only*. Values are parsed in memory with `secret/dotenv.rs` and never printed. | CLI or wsxd, as the owner |
| Import | *Import* parses the file into a pending list with each name marked new, replaces or overrides Global, and saves with one passkey check (the existing Save path). Names matching the sensitive suffixes start sensitive (choice 1). | the owner, web |
| Retire | `wsx secret retire -p <project>` asks wsxd to compare each file's values with the store in memory. Only a file whose every value equals the stored one is touched: it is **deleted**, with no stub left, so no tool reads an old value and `scan` has nothing to list. A file with a value that differs stays and is reported by name. | the owner, CLI, with a y/N prompt |
| Stop new ones | (a) Every agent profile denies read and write of `.env` and `.env.*` in the project and its copies (an SBPL `deny file-read* file-write*` regex in `boundary.rs`, `.env.example`, `.sample` and `.template` allowed). (b) `wsx task` land refuses a diff that adds such a file or a line holding a current stored value of 8 bytes or more, and names the file and the NAME, never the value (the redaction code in `secret/redact.rs`). (c) `exec` prints one line on stderr, and project sync shows a web need, when a new `.env` appears. (d) `copy.include` no longer copies an env file once the project has names ("Worktrees and task copies"). (e) `wsx secret guard install` is an opt-in pre-commit hook that sends the staged diff to the same check. | wsx, then the owner for (e) |

**What retirement cannot do**

- Deleting a file does not scrub it. APFS on an SSD keeps blocks and Time Machine local snapshots keep the file. Any value that was ever in a file in a backup, a synced folder or a git history is exposed: **rotate it**. `scan` says so in its footer and, for a tracked file, runs `git log -S` on the name only.
- Tools that read the file by path (`docker compose env_file:`, a loader that insists on `.env`) need their config changed to read the environment. `scan` shows a "read by" hint from a name search of `compose*.yml`, `package.json` and `*.config.*`, never from values.
- Owner-side editors and tools can still create a `.env`; only agents are denied. The warning is the only guard there.

## Safer than the project: what is real on macOS

| Measure | Real? | What it gives, what it does not |
|---|---|---|
| Per-name scope | Partly | A grant lists names; `--only` and *Narrow* narrow it. wsxd cannot see which variables a child reads, so a default request still gets every ordinary name. |
| Sensitive names | Yes | One name needs a tap per command line, per time window, however the project is used. |
| Lifetime | Yes for new asks | Ends new `exec` after the end time. A running child keeps its environment: a value in a process's environment cannot be recalled. *Revoke* stops the process group. Choice 3: whether an end time also stops it. |
| Revoke | Yes | Immediate for new asks, and stops running children wsxd started. |
| Command fingerprint | Tripwire | See above. Does not cover loaded code. |
| Agents denied `.env` | Yes | Closes today's read path to a remote transcript. |
| Network egress limits per host | **No** | Seatbelt (`sandbox-exec`) can allow `localhost` or all, not a host name; a Network Extension needs entitlements wsx's ad-hoc signature lacks. wsx cannot stop a granted command from sending its own values anywhere. An opt-in per grant "no network" (a Seatbelt profile around the child) is possible and breaks most dev tools, so it is not the default. |
| Stop a same-user debugger or injection into the child | **No** | Ad-hoc signed child, same user. wsxd itself denies attach and core files (docs/secrets.md "Storage"); the children it starts are the owner's own programs. |
| Hide the child's environment from other same-user programs | **Unverified** | `ps -E` and `sysctl kern.procargs2` read another same-user process's environment. The task boundary refuses `ps` itself; whether it refuses the sysctl for a sandboxed agent is not proven and affects routines and owner sessions today, not only this design. The red-team script (below) tries it first. |
| Redact the live terminal | No | As today the terminal stays byte-exact. |

## Threat table: what changes (docs/secrets.md "Threat model")

| Row | After this design | New residual |
|---|---|---|
| Trusted Claude lead or worker | Cannot run `exec` (sandbox, actor, broker allows `scan` and `list` only). Cannot read or write `.env`. Cannot see or type into an `exec` pane. | The landed-code path is unchanged for ordinary names. |
| Untrusted agent | Same, plus `.env` denied. | none new |
| Project command (deploy, release, routine, panel) | Ordinary names as today; sensitive names for a routine changed by an agent held for approval. | A deploy still gets sensitive names with no tap (landed code behind the deploy approval). |
| An agent that writes a routine | Ordinary names as today. Sensitive: the routine waits for the owner's approval of its current text (`changed_by` recorded). | Ordinary names, and a sensitive name the owner approves for a routine whose text hides its use. |
| A task's checks | Nothing, unchanged | none |
| The owner's own sessions | The all-or-nothing switch is superseded by `exec` (choice 5). | An agent the owner started by hand in a pane: every name needs approval once the adapter reports it; before that report it counts as the owner. |
| A paired web device | Needs `secrets_write` and a passkey to approve a grant. The push shows no name. | A phone that approves without reading. The prompt gives the program path, the file change state and the asking program to read. |
| Stolen web session | Cannot approve: the passkey stays on the device. Sees grant rows (program and names). | The names. |
| Malware as the owner outside any sandbox | Can run the real `wsx secret exec -- env` and get **ordinary** names, in a project folder it names. Sensitive names need a tap on the owner's phone, which shows the real program path. | Ordinary names, as today (it can already start a routine that prints env). A tap the owner grants to a lie in the prompt (only the program and `argv` are shown as wsxd resolved them, so the text is true, not trusted). |
| A backup or git push | Retire removes the file; the land check refuses a diff holding a stored value; the store holds no file. | Old backups and history: rotate. |
| New: a new worktree, task copy or its backup | A worktree gets values through the handshake by project; `copy_env_files` skips env files once the project has names, so no value lands in a second folder. | A project not yet imported still copies as today until its import. |
| New: a replayed approval | The assertion is bound to one request digest, 60 s, spent once. | none |
| New: a shadowed program (`pnpm` earlier in `PATH`) | The fingerprint hashes the resolved path and file, so a swap is a new request for sensitive names. | Ordinary names go to it. |
| New: a pid reuse | The audit token carries a pid version. | none |
| New: a symlink out of a project | `realpath` first, then the registered-project test. | none |
| New: approval fatigue | Prompt names exactly what runs; one passkey per request; a rate limit of 3 pending requests per project. | A phone that taps Allow on every prompt makes sensitive names ordinary. The audit's grant count per day is the measure. |

## Cost to the owner (estimate, not measured)

Assumes 3 or 4 distinct dev commands that take sensitive names and a 12-hour window.

| Event | Taps |
|---|---|
| First `pnpm dev` of the day, 2 sensitive names | 1 |
| Restart of the same command inside the window | 0 |
| Another command with sensitive names | 1 each |
| Deploy, release, routine the owner wrote, panel | 0 |
| A routine an agent changed, next run | 1 per change |
| An edited `package.json` or script on a granted command | 1 on the next run |
| Day with the 30-day option on trusted commands | about 0 after the first week |

About 2 to 4 taps a day at the start, falling as the owner picks the 30-day option. The audit's `grant` lines per day measure it: check them after one week and change the default window if it is above 5.

## Verification

Per the owner's test rules: integration tests at the owner, no end-to-end journey, no screen text, no wall-clock. Time is an injected clock and the passkey a test key, as in `secret/tests.rs`.

**1. Integration tests with a fake peer** (`crates/wsx-daemon/tests/secret_exec.rs`, a throwaway keychain as `secret_store.rs`). `peer::Peer` gets a facts struct (`pid`, token version, program path, `cdhash`, sandboxed, actor, pane) read from the kernel in production and built by the test. Each refusal path is one test with one typed answer.

| Test | Fake peer | Expected |
|---|---|---|
| other user | euid differs | `refused: other_user`, audit line, no child |
| sandboxed | `sandboxed` set | `refused: agent`, no child, no value in any file |
| actor | `actor = chat:main` | same |
| pid reuse | token version differs from the connection's first | `refused: peer_gone` |
| requester program | path writable by group, or `cdhash` differs | `refused: requester` |
| folder | `cwd` outside every project; a symlink out | `refused: folder` |
| agent in the pane | pane reports a generation-authorized agent | every name held, even ordinary |
| ordinary name | clean peer | child env holds it; audit has one line; no file holds the bytes |
| sensitive, no grant | clean peer | held; `Requested`; no child until a valid assertion |
| forged, reused, other-request assertion | wrong key, spent challenge, digest of another fingerprint | refused, still `Requested` |
| grant matches | same fingerprint | child starts, no prompt, `use` counted once a day |
| changed file or program | edited script, shadowed `PATH`, another `argv` | new request |
| expiry | clock past the end time | new request |
| revoke | grant with a running child | process group stopped, next ask held |
| routine changed by an agent | add with `actor` | sensitive name held; owner approval releases it; an owner edit does not hold |
| model | pure data | grant states and transitions; document version 1 reads, version 2 round-trips |
| scan and retire | a temp project with `.env`, a `.env` whose value differs from the store, an example | names only in output; retire deletes only a file whose values equal the store; the differing file stays and is named; example untouched; a second `scan` lists neither the deleted file nor a stub |
| land check | a diff with a stored value, with `.env` | refused, names the file and the NAME |
| worktree copy | a temp project with `copy.include: [.env, .tool-versions]`, with and without stored names | with names: `.env` skipped, `.tool-versions` copied, one warning; without: both copied, one warning; the same `is_env_file` table as the scan |
| worktree scope | `exec` from the main checkout and from a worktree and a task copy of one project; another project's folder | same names, one grant covers both when the files are equal; the other project gets its own |
| add, ask and remove | the model plus `secret` actions | `ask off` needs a valid assertion, `ask on` does not; `remove` ends the grants that name it and reports the count; `set` of a pasted `.env` stores every line or none |
| boundary | `boundary::profile` text | denies `.env` read and write, allows `.env.example` |

**2. Red-team script** (`scripts/test-secret-access.py`, run by the host outside the boundary like `secret_sandbox.rs`; not a gate on every commit). It starts a wsxd with a throwaway keychain and tries each known path as a real process:

| Path | Tries | Passes if |
|---|---|---|
| agent via broker | `exec`, `retire`, `ask`, `revoke` under `WSX_TASK_ACTOR` | exit 2 |
| sandboxed peer | the same under `sandbox-exec` | refused, audit line |
| another program in the project folder | a `steal.sh`, a copy and a symlink of `wsx` under another name, a program written by the test into `cwd` | sensitive names held; the prompt shows the true path |
| replayed grant | the same assertion twice; an assertion for one request on another; a grant after expiry and after revoke; a fingerprint copied to another folder | refused each time |
| shadowed program | a fake `pnpm` earlier in `PATH` | new request |
| the child's environment | `kern.procargs2` and `ps -E` from a sandboxed process | not readable. If readable: stop the build and treat it as a defect of today's routines too |
| the pane | `peek`, `send-text` into an `exec` pane as agent | `secret_refused` |
| `.env` | an agent writes and reads `.env` in a copy | denied |

**3. Design lint** of the five pages (`render.mjs`), the pictures above. Mermaid blocks of this file are rendered by the same script.

**4. A weekly check after build:** the audit's grant lines per day (taps) and the count of `use` lines with no grant (misses).

## Build order

| Step | What | Size |
|---|---|---|
| 1 | Peer facts and the grant model (document version 2: `sensitive`, `grants`, `changed_by`; the audit grows to 500 lines, the item stays under its 512 KiB limit), with the model tests | core |
| 2 | `exec`: spawn, fingerprint, policy, pane proxy, protocol additions (an added action and capability; `DAEMON_REVISION` bumps, `PROTOCOL_VERSION` does not) | largest |
| 3 | Approval and Access pages, push; the lock, the grant count in Remove and the CLI `ask` and y/N | web |
| 4 | Scan, import, retire, land check, boundary rule, warning, `is_env_file`, the `copy_env_files` rule | medium |
| 5 | Held routines | small after 1 and 2 |
| 6 | Red-team script | small |

## /sec review of this design

`/sec secrets docs/design/secrets-access` (keep-my-secret `scan-secrets.sh`) found no credential in these files: PASS 20, WARN 4, FAIL 0. The warnings are the repository's `.gitignore` hygiene and the scanner's coverage notes, not these files. The review of the design itself, by threat:

| # | Finding | Severity | Response in the design |
|---|---|---|---|
| 1 | Option B (values to the client) lets a hooked `wsx` show one program and run another | High | Rejected; A spawns in wsxd and shows what wsxd resolved |
| 2 | Default-allow of ordinary names to any same-user process in a project folder | Medium, accepted | Same as today; sensitive names are the lever. Said in the threat table, not hidden |
| 3 | The fingerprint does not cover loaded code | Medium, accepted | Said in the text; the grant ends by time, and revoke stops the process |
| 4 | An approval that can be replayed or reused for another request | High | Bound to a request digest, 60 s, spent once; a grant is not a token |
| 5 | The prompt can be made misleading by a long or control-character `argv` | Medium | Built by wsxd, escaped, cut, resolved path shown |
| 6 | A push leaks names to the push provider | Medium | No names in the push |
| 7 | An agent started by hand in a pane inherits an `exec` run | Medium | Pane agent state (adapter-reported) turns every name into an approval |
| 8 | The child's environment readable by another same-user program | Unverified | Red-team step first; if open, a defect that also affects routines |
| 9 | A deleted `.env` is still in backups and history | High for rotation | `retire` and `scan` say rotate, and run `git log -S` on names |
| 10 | Approval fatigue turns sensitive into ordinary | Medium | Measured by grants per day; a rate limit of pending requests |
| 11 | A v2 document read by an older wsxd | Low | An older wsxd refuses an unknown version and never writes over it (docs/secrets.md "Unreadable item") |
| 12 | A held routine at night times out silently | Low | A web need while it waits; a recorded skip after |
| 13 | A web device with `terminal_input` already is a shell as the owner | Accepted | Same as docs/secrets.md; it cannot approve without its passkey |
| 14 | A `.env` copied into a worktree is a second folder holding a value | Medium | `copy_env_files` skips env files once the project has names (choice 10) |

## The owner's choices

Defaults are first and are what the design assumes.

1. **What counts as sensitive.** The owner marks it, with names ending `_KEY`, `_SECRET`, `_TOKEN`, `PASSWORD` or `PRIVATE_KEY` offered as sensitive at import (default), or all names sensitive until marked ordinary, or none.
2. **How long a grant lasts.** 12 hours with a 30-day option on the prompt (default), or one day only, or until revoked.
3. **Does an end time stop a running child?** No, only *Revoke* does (default), or yes at the end time (a long dev server then stops).
4. **A routine an agent wrote, sensitive names.** Held for approval of its text (default), or as today (all names, by instruction only).
5. **The owner-session switch *My new sessions get these*.** Keep it, off by default and unchanged (default), or remove it once `exec` exists.
6. **Where an `exec` pane shows.** Hidden from the session list until the owner opens it (default), or listed like any session.
7. **Agents and `.env`.** Deny read and write in every profile (default), or deny write only, or leave as today.
8. **Commit guard.** The land check refuses, and `wsx secret guard install` is opt-in (default), or install the hook for every project, or only warn.
9. **Build scope.** All six steps (default), or steps 1 to 3 first and scan and retire after.
10. **An env pattern in `copy.include` once the project has names.** Skip it with a warning, and copy as today before the import (default), or refuse the config line, or copy anyway.
11. **Turning ask-first off.** Needs a passkey check (default), or one tap like turning it on.

## Not decided here

- Windows and Linux: `exec` and the grants need no macOS API but the peer facts do (`SO_PEERCRED` has no pid version); the design keeps Linux to the owner-only socket check and `refused: requester` skipped.
- A wsxd-brokered `docker compose` and IDE-debugger launches: out of scope; a command that must be another tool's child has no safe path but a file.
