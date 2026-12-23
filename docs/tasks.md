# Project code side and agent hosts

The project's code side: the default branch, deploys, routines and the hosts that run headless agents. The conversations, work chats, epics and proposals that use them are the unified workstreams ([design/unified-workstreams.md](design/unified-workstreams.md), `wsx workstream`, [web-client-tasks.md](web-client-tasks.md)). The old task and chat model is gone: there is no `wsx task` or `wsx chat` command, no TUI chat mode and no `api/tasks` or `api/chats` route. Its stores are read once by the automatic migration (`wsx workstream plan` and `cutover`).

```sh
wsx project add <path> [--clone <url>]            # register a folder inside the home folder; a git URL alone clones into <root>/<repo>
wsx project commit <file>... -m <message>         # commit files of the main checkout on the default branch once its light checks pass
wsx project push [--commit <ref>] [--force]       # see Push
wsx project sync                                  # see Sync
wsx project deploy [--commit <ref> | --if-new]    # tasks.deploy.command, see Deploy and release
wsx project release [--commit <ref>]              # tasks.release.command
wsx project deployed                              # the last deployed and released commits
wsx project stop [--off]                          # see Stop all
wsx project workflow show|step                    # see Workflow
wsx project routine list|show|add|edit|delete|enable|disable|run|cancel|logs|fire   # the same as `wsx routine`
```

`-p <project>` and `--json` work before or after the subcommand; `-p` may be left out inside a project or with one registered.

## Project add and commit

`wsx project add <path>` registers a folder inside the home folder as a project (`ops::register_project`). With `--clone <url>` git clones it first; `wsx project add <url>` clones into `<root>/<repo>` (`ops::clone_place`: the folder holding the current project, else the one holding most projects, else `~/ws`). It refuses a path outside the owner's home (or home itself, or `..`), an existing non-git folder, a missing folder without a clone URL, a URL that is not `ssh://`, `https://` or `user@host:path` (`file://` only with `WSX_TEST_ALLOW_FILE_CLONE`), and a registered path or name.

`wsx project commit <file>... -m <message>` refuses unless the default branch is checked out and each file has a change. It commits those files as they are on disk through a private index, runs the light checks of `tasks.checks` (`cargo fmt`, `build`, `check`) on that commit in a scratch copy `<repo>-commit-<pid>`, and moves the branch only when all pass. A failure answers the command, its exit and the end of its output. The check output goes to `commit-check-<n>.log` beside the project's `follow-up.log`.

## Stop all

`wsx project stop [--off]` writes `stopped.json` in `workstreams/runtime/<project-id>/` (`project_ops::set_project_stopped`); `--off` removes it. No model turn runs for it.

- While the file is there the web runner starts no host, ends the jobs that run with "Stopped" and drops its lease holders (`workstream_runner.rs`), and `wsx workstream lead` and `run` answer that the project is stopped and start nothing.
- The owner's next message removes it: `wsx workstream say` and the web's say route clear it before they write.
- The web's overview carries `stopped`, so a page draws it.

## Workflow

A worker batch runs as one turn that follows a fixed order: context, plan, build, focused checks, review, knowledge (`workflow_guide` in `workstream_host.rs`). The owner's own words for it are `tasks.workflow.steps`:

```yaml
tasks:
  workflow:
    steps:               # the project's own; else the owner's ~/.config/wsx/wsx.config.yml
      - name: context
        prompt: Use owner:recall to load the context of this task.
      - name: review
        prompt: Use owner:vet to review the diff.
```

- The steps are listed in the worker's instructions, in order, each prompt cut at 1,200 characters, at most 12. A project's `tasks.workflow.steps` wins; without them the owner's file is used, of which only `tasks.workflow.steps` is read. A name is 1 to 32 letters, digits, `-` or `_`, unique; a prompt is 1 to 16 KiB.
- A prompt names a skill as `owner:<name>`; what the owner reads says `/<name>`. The skills the step named `review` names (`owner:<name>`) are its proof: a worker that ends without reading one of their `SKILL.md` files is sent back once in the same session (`review_skill_names`).
- `wsx project workflow show [--global]` prints the steps the project runs and the file that names them; `--json` gives the stored `owner:<name>`. `wsx project workflow step <name> <prompt>|-|--prompt-file <file> [--global]` replaces the prompt of one step, in the project's `wsx.config.yml` (left uncommitted) or with `--global` in the owner's file. It refuses a step the file does not name (it adds and removes none). Only that prompt changes, written as one quoted line: comments and other keys stay (`config::workflow`), and a step not in block style is not changed.
- `tasks.workflow.build` and `review` are parsed and no longer read.

## Deploy and release

```sh
wsx project deploy [--commit <ref> | --if-new] --json    # tasks.deploy.command
wsx project release [--commit <ref>] --json               # tasks.release.command
wsx project deployed --json
```

- One at a time under `deploy.lock` of `workstreams/runtime/<project-id>/`. A run by hand refuses while another runs. The command runs detached: the call answers "<kind> of <commit, 12> started" (`started: true`), and the result arrives in `deployed`.
- `--if-new` waits for the lock and does nothing when the last successful deploy ran the default tip. With `tasks.deploy.auto: true` a land of a workstream proposal starts `wsx project deploy --if-new --quiet <secs>` (`tasks.deploy.quietMinutes`, default 10, `0` at once; `start_deploy` in `workstream/land.rs`): it waits holding no lock and answers `skipped` when the tip moved, so a burst of lands deploys once. `tasks.release` has no `auto`.
- The command runs through wsxd with `/bin/sh -c` in a temporary detached copy `<repo>-<kind>-<pid>` of the commit (default: the default tip), with the project's secrets in its environment ([secrets.md](secrets.md) "Who gets a value"), no `WSX_*` variables except `WSX_DEPLOY_COMMIT`, plus `SSH_AUTH_SOCK` from `git::ssh_agent` ("Push"), killed with its group after 2 h; then `cargo clean` and removal. When a run fails or is killed, what it left in its copy's `.work` moves to `<main>/.work/<copy's name>` before the copy goes, and the run's output names that folder.
- The record `{kind, commit, exit, unix_ms, duration_ms, live, since, output}` goes to `deploys.jsonl` (rolls past 4 MiB to `deploys.1.jsonl`; readers see the last MiB). `since` is the commit of the previous successful run of the kind; `live` the landed numbers a success put live; `output` the end of a failed run. `deployed` gives per kind `configured`, the last successful commit, `behind`, `failed_since` and `failed`, and `running: {kind, commit, since_unix_ms}` while `deploying.json` names a live process.
- A routine can start on a deploy's end only through `wsx routine fire --kind deploy.succeeded|deploy.failed|release.succeeded|release.failed`; wsx fires none by itself.
- wsx's own commands are `scripts/live.sh deploy` and `scripts/release.sh` (release flow in `AGENTS.md`).

## Push

```sh
wsx project push [--commit <ref>] [--force] --json
```

`push` puts the default tip, or `--commit`, on `origin`'s default branch and moves the local branch there. It asks no approval: whoever runs it is the owner's command.

- **One at a time** under `push.lock`. A commit that origin already has refuses.
- **Fast-forward only.** Without `--force` the commit must contain origin's tip and the local default branch, else "a rewrite needs --force".
- **A rewrite.** `--force` records origin's tip and uses `--force-with-lease`. A checked-out local branch moves with `git reset --keep` (an overlapping uncommitted change refuses before pushing).
- **Bounds.** `git ls-remote` and `git push` run with no stdin, `GIT_TERMINAL_PROMPT=0` and `GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=5"`. Remote is `origin`, branch the default. Every check precedes the push.
- **The agent.** A remote call (`git::remote_cmd`) uses `SSH_AUTH_SOCK` when that socket answers, else the login session's agent (macOS `launchctl print gui/<uid>/com.openssh.ssh-agent`); `Permission denied (publickey)` says which agent was asked, or why there was none.

## Sync

```sh
wsx project sync --json
```

On the owner's word (a PR merged on GitHub), `sync` fetches origin's default branch (under `push.lock`) and moves the local one to it, only when no work is lost.

| Local branch against origin's tip | Result |
|---|---|
| Has it or more | nothing to do |
| Behind | fast-forward |
| Diverged, every local commit patch-equivalent on origin (`git cherry`) | `reset --keep` |
| Diverged, every locally changed file has origin's content (squash) | moves |
| Diverged otherwise | refuses, naming commits and differing files |

A changed file in the checkout that differs between HEAD and target refuses the move unless it already has the target's content. The old tip stays in the reflog.

## Routines

A routine is `wsx routine` ([cli.md](cli.md) "Routines"): a cron or event trigger and either an argv or an agent prompt, run by the scheduler in wsxd in the main checkout, outside any agent boundary. `wsx project routine ...` is the same command with the project's `-p`. The web's Routines pill lists them ([web-client-tasks.md](web-client-tasks.md) "Routines").

Every routine runs with Global's and its project's secrets as environment variables, whoever added or last changed it, and its output is redacted ([secrets.md](secrets.md)). `wsx routine add|edit --help` tells an agent: "A routine may use a secret only by its name, as an environment variable in its command (`$GITHUB_TOKEN`). Never read, print, store, encode or send a secret's value, and never write a routine whose purpose is to expose one."

- **A command routine** takes `--arg` words, each one direct argv item; wsx never invokes a shell for it. `--findings-exit <codes>` (comma list of 1 to 255): a run exiting with one is `findings`, not `failed`: it ran to its end and found something.
- **An agent routine** (`--agent --prompt <text>`, with no `--arg` and no `--findings-exit`) posts its prompt into a workstream (`--workstream <id>`, else the project's Front) as a queued item tagged `routine`, so the model, fallback and cache policy are the workstream system's. `--agent-adapter` and `--agent-model` (both or neither) and `--agent-effort` switch that workstream's model for the run (`enqueue_agent_routine` in `wsx-daemon/src/routine.rs`). An event payload is added to the prompt.
- **Trigger.** Exactly one: `--cron "0 6 * * *"` (each matching local minute) or `--event <kind>` (`event:<kind>`, a namespaced kind such as `deploy.failed`; a running routine drops it). A routine always recurs. `routine fire --kind <kind> --event-id <id> [--payload <json>]` fires an event by hand with `WSX_EVENT_PAYLOAD` set; each (kind, id) runs once (`deduplicated`, `no matching routines`). wsx fires no kind by itself.
- `edit --new-name` renames. `add|edit|delete|enable|disable --revision <n>` names the expected store revision (stale: `stale routine revision: expected <n>, actual <m>`). `--no-post` and `--to <chat>` are stored with the routine.
- **The web's push.** A run that fails or finds something sends a push `<project> · routine <name>` ([web-client.md](web-client.md) "Notifications"); a silent success sends none.

**Scheduler.** It runs in wsxd (`crates/wsx-daemon/src/routine.rs`), one per wsxd.

| Part | How |
|---|---|
| Store | `routines/` beside wsxd's socket: `projects/<key>.json`, `logs/<key>/<run id>/{stdout,stderr}.log`. Only wsxd writes; a flock on `routines.lock` owns it |
| Minutes | Each minute once, also across restarts; a missed cron minute does not run. Local clock: a skipped DST hour skips, a repeated one runs twice. A cron naming no date is refused |
| A run | `wsxd __wsx_routine_run` (or the Goose `wsx-run` named by `WSX_RUN_BIN`, `docs/design/goose-rewrite.md`) in its own process group starts the argv; output files are kept at most 8 MiB (start and last 128 KiB) and `result.json` written. A supervisor gone without a result is `interrupted` (a Goose one's trap message, `supervisor.log`, is its output); cancel stops both groups |
| Kept | The newest 20 runs per routine; a deleted routine's runs go at once |
| Live handoff | A running run goes on and the successor records it; a daemon stop cancels runs |
| Import | The owner's wsxd (default socket, or `ASCHED_ROOT`) copies an asched store once at first start, leaving asched's files; unreadable parts are skipped with a warning, and a store that cannot be set up stops the scheduler until `wsx daemon restart` |

## Agents

A workstream host (the Front, an epic or a work chat's worker) drives one headless agent through an adapter (`crates/wsx/src/project/agent.rs`): `claude`, `pi` or `opencode`. The owner's favorites are the global `[[agents]]` entries, and `[roles]` names which favorite does each job ([design/unified-workstreams.md](design/unified-workstreams.md) "Roles", [configuration.md](configuration.md) "Models"). The hosts never read an adapter's stream: each maps it to the same turn results, usage and usage limit. An agent's `effort` (`low`, `medium`, `high`, `xhigh`, `max`) goes on every launch as Claude's `--effort`, Pi's `--thinking`, or OpenCode's model `#variant`.

- A limit belongs to an account: `claude`, or `<adapter>-<provider>` for a model written `provider/id`. Every limit an agent reports is kept for the machine in `workstreams/runtime/agents/<account>.json` (`since_ms`, `until_ms`, and for a provider's limit its `window` and the refused `model`), so no other host makes a call to learn it. A backoff within 15 minutes of the last one's end keeps its `since_ms`.
- A limit can lift before its reset, so the account record decides every wait. It goes when a Claude call reports `rate_limit_event` `allowed`/`allowed_warning`, or by one host's probe (`claude::probe_account`, one claim per period on the machine). A limit wsx made (budget, backoff, Pi refusal) shows "tries again at".
- Budget: a non-Claude account may spend the smallest `budget_usd_per_day` its agents set (default 10) per local day (`<account>.spend.json`, the current day only). Past it the account counts as limited until midnight. A local model reports no cost.
- One conversation for life: a usage limit or failed sign-in is waited out on the agent the conversation started on, and it resumes; no other model takes over (`agent::next`: `Wait` or `Stay`). The stand-in role answers the owner meanwhile ([design/unified-workstreams.md](design/unified-workstreams.md) "Changes while a turn runs").
- A hung turn ends: a turn with no agent line past its deadline is stopped by its host with "no output for <span>: the agent was stopped" (`agent::hung_turn`), and is the turn's error.
- A failed sign-in (`agent::auth_failed`: Claude's OAuth expiry or revocation, a token refresh it could not finish (`can't save to the Keychain`, `another Claude Code process is refreshing it`), `Please run /login`, `Not logged in`, `Invalid API key` or `API Error: 401`, not a bare `Failed to authenticate.`) is waited out like a limit. The record `<account>.auth.json` makes every host on the account wait; it retries every 5 minutes (`sign_in_retry_ms`) and the first turn that succeeds, or that meets a usage limit, removes it. Claude's sign-in is refreshed by a probe call outside the boundary, since inside it an agent cannot save a new token to the keychain ("Permissions").
- Local floor (`floor.rs`, [local-model](local-model.md)): the built-in stand-in `local-model`, used when no `stand_in` favorite answers.
- Process tree (`agent.rs` `AgentProcess`): each agent leads its own process group and gets `WSX_AGENT_TREE=<host pid>-<n>`. A stop closes stdin, sends SIGTERM to the group and the tree (processes with that value and their descendants), SIGKILL after 5 s, then reaps. The host never signals itself. A host closed with its pane gets SIGKILL and never runs a stop: each agent start also starts `wsx workstream agent-guard <host pid> <leader> <tree>` in a session of its own, which waits until the host is gone (it ends when the leader ends first), then stops what carries the mark the same way. Stdin is written by a thread; after 64 waiting lines a send fails.
- An agent whose program file changed is restarted idle on the same conversation before its next turn.

## Claude adapter

`claude -p --input-format stream-json --output-format stream-json --verbose --setting-sources project,local --permission-mode bypassPermissions --disable-slash-commands --model <model> --append-system-prompt <rules> --settings <no AI attribution, autoMemoryEnabled: false> [--effort <effort>] [--json-schema <result schema>]`, with `--session-id <uuid>` first and `--resume <uuid>` after a stop (`claude_args` in `claude.rs`; see Permissions and Skills). `--disable-slash-commands` leaves out the skill listing and the `Skill` tool. The Front and epics (role `Lead`) read the project's CLAUDE.md and AGENTS.md as a plain session does; any other chat role gets `claudeMdExcludes` in `--settings`. A profile's `claude_config_dir` (docs/configuration.md "Profiles") becomes `CLAUDE_CONFIG_DIR`, and a missing folder stops the start. A stdout line over 4 MiB is dropped.

- No subagents: every launch adds `--disallowedTools Agent,Workflow,ScheduleWakeup,ReportFindings` (`NEVER_TOOLS`). On 2026-11-28 the 39 subagents of six tasks were 80% of the workers' tokens: each Explore or general-purpose one read about 6M, and a fork started from its parent's 149k context. A worker searches and reads itself.
- Steer: a stream-json user message during a turn. Claude does not save it in its history, so the host logs it.
- Reply text: a turn's text is its text blocks joined with a blank line; a block with a tool call after it that is one line of at most 200 characters holds no reply, only progress (`agent::turn_text`). Pi does the same. Every text block is also logged as it comes. A block of `-` or nothing is dropped. Thinking is never shown.
- Usage (`usage` on a result): token counts summed over the turn's model calls; `context_tokens` and `model` from the last main-conversation call; `session_cost_micro_usd` is the session's running total and `cost_micro_usd` this turn's part; `calls`; `adapter`. Ref: [cost tracking](https://code.claude.com/docs/en/agent-sdk/cost-tracking).
- Usage ledger (`wsx_core::usage`): each turn of a project's Front, epics and workers is a line of `workstreams/runtime/<project-id>/usage.jsonl`, kept 40 days and at most 8 MiB; the web's Settings > Usage sums it per day, subscription, harness and model ([web-client-tasks.md](web-client-tasks.md) "Usage").
- Claude's limit state: the newest `rate_limit_info` is kept in `workstreams/runtime/agents/claude.rate.json` (dropped after 8 days); `usage::claude_limits` gives `{subscription, as_of_ms, status, windows: [{kind, status, utilization, resets_ms}]}`. Pi reports no limit.
- A structured result that arrives while background jobs run is taken at once and logged. A turn without a valid structured result is asked once more for it, and a second failure fails the batch. An error result fails at once.
- Usage limit: a `result` with `api_error: "usage_limit_reached"` is no result. The reset is the last-resetting rejected window of `rate_limit_info.unifiedWindows`, else `rate_limit_info.resetsAt`, else the text in this machine's zone; with none or one over 8 days ahead it backs off 5 minutes, doubling to an hour. The conversation waits on its account until then.

## Pi adapter

`pi --mode rpc --session-id <id> --session-dir <owner's Pi folder>/sessions/wsx --model <model> [-e <extension>] --no-extensions --no-mcp --no-prompt-templates --no-themes --no-context-files --no-skills --no-approve --append-system-prompt <rules> [--append-system-prompt <project AGENTS.md or CLAUDE.md>]` (`crates/wsx/src/project/pi.rs`, Pi's `rpc.md`). The owner's interactive setup is left out; the project's context file comes in. `--session-id` opens or creates the conversation, so the host's ID is the conversation.

- Extension: an `[[agents]]` entry with `adapter = "pi"` may set `extension = "<absolute path>"`; a launch with that entry's model adds `-e <path>`. A path that is not a file fails the launch.
- Runner policy: a launch with an extension writes `policy.json` (0600, `{tools, read, write, secrets}` from `Boundary::runner_file`) and sets `PYGMALION_POLICY` and `PYGMALION_POLICY_SHA256`; the Seatbelt profile stays the gate. The runner's `{"pygmalion":"deny"|"policy"}` stderr lines become progress lines.
- Pi folder: each launch sets `PI_CODING_AGENT_DIR` to a 0700 `TMPDIR` folder `wsx-pi-<host pid>-<n>` holding a copy of the owner's `models.json`, removed when the agent stops. A provider key comes from the environment or `models.json`; a built-in provider's `auth.json` is linked in so refreshes write back ([design/unified-workstreams.md](design/unified-workstreams.md) "Providers").
- A message is an RPC `prompt` with `streamingBehavior: steer`; `agent_start` to `agent_settled` is one turn. Usage sums the run's assistant messages; the context is the last message's input and cache tokens. The instructions carry the result schema, and the worker returns it in a `wsx-result` fenced block.
- A run that ends in an error naming missing credit or billing, a refused login or an unknown model counts as a 6-hour limit. A 429, rate or usage limit, quota or unreachable server is a limit with no reset: the host backs off (Claude adapter "Usage limit"). Another error ends the turn as an error. A `prompt` Pi refuses (`success: false`) is the turn's failed result with the same limit rule.
- A stand-in's call adds `--no-session --no-tools --thinking off` and its own `--system-prompt`, in place of the session id, Pi's coding prompt, context file and skills.
- `set_model` takes `provider/id`. Stop queues `abort`, then stops the process tree.

## OpenCode adapter

`opencode run --standalone --format json --auto --thinking --agent wsx --model <provider/model>[#<effort>] [--session <ses_...>]` (`crates/wsx/src/project/opencode.rs`). One process runs one turn: the prompt is written to stdin and stdin closed (OpenCode reads it to EOF), JSONL events on stdout become progress and one result. A fresh turn lets OpenCode create the session id (reported as the stream's `sessionID` and stored in the workstream context); a resumed turn passes it back with `--session`, keeping OpenCode's prompt cache. `--standalone` starts a private server inside the agent's Seatbelt boundary instead of the owner's long-running OpenCode service.

- The binary is `WSX_OPENCODE_BIN`, else `~/.opencode/bin/opencode`, else `opencode` on `PATH`. A launch gets private per-turn `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME` and `XDG_DATA_HOME` folders under `TMPDIR`, plus `OPENCODE_CONFIG_PROJECT_DISABLE=1`, `OPENCODE_DISABLE_AUTOUPDATE=1` and `OPENCODE_DISABLE_MODELS_FETCH=1`; the owner's interactive config, plugins, agents and MCP servers are not loaded. The session database is wsx's persistent `state/opencode/opencode.db` (`folders::opencode_dir`), so sessions survive turns and restarts. `OPENCODE_CONFIG_CONTENT` supplies the `wsx` agent with wsx's instructions (plus the project's `AGENTS.md`/`CLAUDE.md`) as its system prompt and denies the `question` tool.
- Auth: `wsx` resolves the owner's OpenCode CLI login (`opencode --standalone auth export opencode`, active `opencode` integration) into `OPENCODE_API_KEY` in memory for the launch, or takes an explicit `OPENCODE_API_KEY` from the environment. A missing login fails visibly before launch; the token is never logged or persisted. A strict agent reaches only `opencode.ai` through the egress proxy.
- Events: `text` blocks feed the reply (with progress lines before tool calls dropped like Pi), `reasoning` feeds the thinking count, `tool_use` becomes a `tool` progress line and records skill reads, `step_finish` sums tokens/cost and its `reason` (`stop`, `tool-calls`) decides the result, and a terminal `error` event is the failed result. `retry` events are internal to OpenCode and silent.
- Refusals: missing credit, a refused login and an unknown/unavailable model count as a 6-hour limit; 429/rate/quota or a transient server error is a limit with no reset (5-minute backoff); another error ends the turn as an error. `set_model` refuses a different model on the same process because each turn starts a new one.

## Agent stream recordings

`crates/wsx/tests/fixtures/agent-streams/<claude|pi|opencode>/<scenario>.jsonl` holds scrubbed turns of the real CLIs; `stream_tests.rs` runs them through the adapters. Refresh with `python3 -B scripts/record-agent-streams.py [claude|pi] [scenario ...]` (logged-in CLIs), as the folder's `README.md` says, and review the diff for anything personal.

## Permissions

wsx owns the boundary (`crates/wsx/src/project/boundary.rs`). A workstream host starts the agent as `/usr/bin/sandbox-exec -p <profile> <adapter argv>`, so one macOS Seatbelt profile per role covers the whole process tree. Inside it the adapter runs in its no-prompt mode, so nothing waits on a permission. Without Seatbelt (Linux) an agent start fails. The roles are the Front and epics (`Boundary::manager`, role `Lead`) and a work chat's worker and reviewer, which the planner and advisor also use (`Boundary::workstream`: its own worktree).

The profile is a deny-list on `(allow default)`; the last matching rule wins:

| Rule | Worker, reviewer | Front, epic |
|---|---|---|
| no read or write | `~/.ssh`, `~/.aws`, `~/.gnupg` | same |
| no write | `~/Library/Keychains` (reads stay: sign-in reads it), the wsx config and state folders, the routine store, the project's default branch ref and reflog and their `.lock`, the main checkout's files, index and HEAD, other worktrees' folders next to the project, and the git folder's `hooks` and `config`. The rest of the git folder stays open: a worktree keeps its objects, branch and `worktrees/<copy>` there | the same, but a trusted Front writes the main checkout and git folder (not `hooks` and `config`) as a plain session does |
| no write, unless listed | `/Volumes`. The owner's `tasks.boundary.writable` (`~/.config/wsx/wsx.config.yml`, folders `/Volumes/<volume>/<folder>`, at most 32; a project's config is refused) opens folders for every role; the denials above still win | same |
| no exec | nothing | `git-remote-*`, `git-receive-pack`, `/usr/bin/ssh` |
| no mach lookup | the Mac's pasteboard server, so no agent reads what the owner copied, and wsxd's agent-mark service name, which is how wsxd knows a process is an agent's | same |
| written again | its worktree | its own folder |

Everything else is open: writes in home, any host, loopback listen, PTYs and Chrome. Paths are matched as real paths. A worker that cannot go on returns `blocked`. The instructions say to stop a job only by the pid or process group it started, never `pkill -f` or `killall`. Seatbelt does not nest, so tests that start agents under it run as checks.

*Trust* decides the profile (`wsx_core::policy`). `trusted` is only the Claude adapter with no `ANTHROPIC_BASE_URL`; every other agent (Pi, OpenCode, Claude on another endpoint) is `untrusted`, derived at each start. An untrusted agent gets the same denials and also: writes only `/dev/null`, terminals, `$TMPDIR`, its role's folders and the adapter's state folder (credential file unreadable); no reads of `~/.config/gh`, `~/.netrc`, `~/.npmrc`, `~/.claude` (but the owner's skills folder, "Skills"), Keychains or wsx config; network only loopback, and the egress proxy (no other Unix socket, wsxd's included); no `sudo`, `su`, `osascript`, `launchctl`, `open`; and only its provider's API key.

A Front, an epic and a stand-in take their adapter's trust as a worker does; what a Front may write is the owner's: unless the project's `lead.trusted` and `lead.direct_write` are both on, the main checkout and its git folder stay closed to its writes (`Boundary::main_read_only`), and a stand-in never writes them.

A strict agent on a remote provider reaches only it, through an HTTP CONNECT proxy on `127.0.0.1` that its host runs per agent process (`crates/wsx/src/project/egress.rs`; the profile allows only loopback, since `sandbox-exec` cannot name a remote host). The provider is `baseUrl` in Pi's `models.json`, a named provider in `wsx_core::provider::PROVIDERS` (Anthropic on `api.anthropic.com` plus `platform.claude.com`, OpenAI on `api.openai.com`, OpenCode Go and OpenCode on `opencode.ai`, OpenRouter on `openrouter.ai`), or Claude's `ANTHROPIC_BASE_URL`. Other targets and plain HTTP get 403; private or loopback resolutions are refused unless the provider is there; at most 32 tunnels; a request head over 8 KiB or slower than 10 s ends, and so does a tunnel idle for 10 minutes. The agent gets `HTTPS_PROXY`/`HTTP_PROXY` and `NO_PROXY=127.0.0.1,localhost,::1`. A built-in provider's `auth.json` stays readable.

## Skills

Every worker and conversation has all of the owner's skills, with no config. Before each launch the host links `skills-plugin/skills` in the agent's folder to the owner's skills folder: `<profile claude_config_dir>/skills`, else `$CLAUDE_CONFIG_DIR/skills` or `~/.claude/skills` (`claude::skills_link`); the project's own skills ([skills.md](skills.md)) go to `skills-plugin/project-skills`. The instructions list only the names, the folders that hold a `SKILL.md`, and say to read `<link>/<name>/SKILL.md` when one fits (`claude::skills_note`). No agent gets a skill listing, a `Skill` tool, `--plugin-dir` or Pi's `--skill`. Their boundary leaves that folder readable, also where a strict profile hides `~/.claude`. Without a skills folder the instructions say nothing of skills.

**One name.** A skill is `<name>`, its folder, for the owner and for both adapters, so a message's `/<name>` reaches the agent as typed. `owner:<name>` is only how a workflow step prompt stores a skill ("Workflow"); what the owner reads says `/<name>`.

## Chat host

There is no resident chat host. The web server's runner (`workstream_runner`) starts one process per turn when a project's state changes: `wsx workstream lead` for the Front and for each epic with a waiting message, and `wsx workstream run --batch <id>` for each open batch. Each process holds the turn's lease (`front`, `epic-<id>`, `batch-<id>`), so a second host for the same turn does nothing. `wsx project stop` ends them ("Stop all"). The Front's reply, the owner's messages and the queue are described in [design/unified-workstreams.md](design/unified-workstreams.md) "Contract".

## Lead

The Front and epics run with role `Lead` (`wsx_core::policy`). A trusted Claude Front (the Claude adapter with no `ANTHROPIC_BASE_URL`) works as a plain session does: it edits, builds and commits in the main checkout, reads the project's `CLAUDE.md` and `AGENTS.md` and signals any process, with the Seatbelt denials of "Permissions"; only a push goes through `wsx project push`. `LeadSettings` (`direct_write`, `trusted`) allows owner-requested direct edits, and a private project forces them off. The Front's name in the Workspace tree is `tasks.lead.name`.

## Context rotation

A conversation's context is bounded by the provider's window (`wsx_core::provider::ContextAction`): below the soft cap (`min(500k, 60% of the window - reserve)`) the cached session continues; at it a Front or epic turn first checkpoints a digest, and at the hard cap (`min(800k, 80% - reserve)`) the conversation starts fresh from the digest and a recent tail, a worker from its structured handoff. Idle time alone never renews. `settings.context_limits` holds the caps. The older `tasks.agent.rotateTokens`, `rotateIdleSeconds` and `keepWarmSeconds` parse and nothing reads them ([design/unified-workstreams.md](design/unified-workstreams.md) "Contract").

## Checks, revisions and report

### Checks

When the project configures `tasks.checks`, the host runs them with `/bin/sh -c` in the batch's worktree after the worker's turn, with the profile environment merged under `tasks.env`, `tasks.checkTimeoutSeconds` as the bound and the full output kept host-side. They replace the worker's self-reported checks as the proposal's record, and any failure fails the proposal naming the commands. One host check runs at a time on the machine (a flock slot). A worker whose host check fails, or that did not read a `review` skill, is sent back once in the same session. The proposal's summary, evidence, skills read and knowledge are its report ([web-client-tasks.md](web-client-tasks.md) "Proposals").

### Profiles

A profile is data, `tasks.profiles.<name>` ("Config"): `detect` globs, `env`, `quick`, `scoped` and `unit`, with `rust` shipped in `wsx-core` `profiles.yml`. A detected profile's `quick` and `scoped` lines go into the worker's instructions; the full gate stays `tasks.checks`.

## Build output

A profile's `output` lists the folders its build leaves in a worktree from the root (`rust`: `target`). `wsx workstream maintain` trims them from parked workstreams, together with removing finished worktrees and merged branches. A name that is absolute, holds `..` or is the root is ignored. The older `minFreeGb`, `reclaimBelowGb`, `warmCopies` and `dropIdleHours` keys parse and nothing reads them.

## Landing

Landing a ready proposal on main is a real git operation (`workstream::land`, `wsx workstream land` and the web's *Land*): it requires a clean worktree, rebases the workstream branch onto the default branch when that moved, refuses with a named conflict or dirty-file error while the proposal stays `Ready`, then fast-forwards the default branch through the main checkout's guards, records `landed_commit` and advances the workstream's base. A landing mode of `pr` pushes the branch and records the pull request URL instead. After a land the clean worktree is removed, the proposal's knowledge is written to memory ([memory.md](memory.md) "Capture") and, with `tasks.deploy.auto`, `wsx project deploy --if-new` starts outside the caller's process tree ("Deploy and release").

## Review

A proposal made by an agent below the workstream's starting level is `PendingReview`; only a reviewer at or above its `required_level` accepts or rejects it (`wsx workstream review`, the web's *Accept* and *Reject*), and its knowledge becomes active only when landed. A planner or advisor turn runs read-only with the reviewer's reach (role `Reviewer`, "Permissions").

## Private chats

A private work chat's text reaches only local models. Creating one needs a local agent, a private workstream refuses remote models on a switch, and `share_private_to` imports only a body or artifact the owner chose into a public conversation. Its agent runs with `Boundary::private` and `Policy::private`: it writes only inside its own folder, reaches the loopback at its model's port only and binds nothing, and keeps only read, answer, note, handoff, recall and ask. A private project forces direct writes off, and the push for its replies carries no words of them ([web-client.md](web-client.md) "Notifications"). Local is `wsx_core::local::is_local`: a Pi model whose provider's `baseUrl` is on this Mac's loopback ([local-model.md](local-model.md)).

## Chats

A work chat is a workstream: its own title, goal, model and context, made by the Front or by the owner in the web's Chats sheet and listed there ([web-client-tasks.md](web-client-tasks.md) "Project screen"). Chats have no names or ids of their own beyond the workstream number, no `chat.json`, no main chat and no `wsx chat` command. An epic is a synchronous conversation beside the Front whose queue holds only its own workstreams.

## Store

The workstream store is `$state/workstreams/`: `schema.json` and one owner-only JSON file per project in `projects/<project-id>.json` (`wsx_core::workstream::Store`); the project's runtime files (usage ledger, deploy records, `stopped.json`, agent account records) are in `runtime/<project-id>/` and `runtime/agents/`; memory and proposal evidence are in `data/<project-id>/`. A change to a saved file must keep every older shape opening ([saved-formats.md](saved-formats.md)). The old `tasks/` folder is read once by the migration (`wsx workstream plan` and `cutover`).

## Usage

Each turn of the Front, an epic and a worker is a line of `workstreams/runtime/<project-id>/usage.jsonl`; Claude's newest limit windows are kept in `runtime/agents/claude.rate.json`. Settings > Usage sums them ([web-client-tasks.md](web-client-tasks.md) "Usage").

## Close

Sessions and processes that a check or a program wsx launched left behind are found by the mark `wsx_owner` (`process::OWNER_ENV`, `project/checks.rs` `run_mark`): a check's shell and its children carry it, so when the check ends what still carries it is stopped. wsxd and every session it starts drop the mark and wsxd lives in `/`, so the owner's daemon is never taken for a check's and never holds a worktree by its folder. A session wsx launched for its own program ends with that program ([daemon-state-store.md](daemon-state-store.md) "Sessions that end with their program"). **The task's mark.** The same `wsx_owner` environment variable; a daemon start and a detached follow-up do not pass it on.

## TUI

The TUI has no chat mode and no lead screens; `wsx` opens the Workspace. A project row shows `◈<n>` for its enabled routines, in the warning color after a run that found something and the error color after one that failed (`need_marks`); the `…` (running) and `!` (needs you) marks and the project's accent take their counts from a read that nothing feeds now, so they show nothing. `n` and `N` stop at sessions that need attention ([configuration.md](configuration.md) `attention_priority`). `ops::project_shell` opens or reuses one shell session in the project's main checkout, which the web's header button opens too.

## Approvals

No command waits for an approval: land, deploy, release, push, commit and project add run when asked. `tasks.land.approve`, `tasks.deploy.approve` and `tasks.release.approve` parse and nothing reads them. The checks of "Project add and commit" apply instead.

## Scenarios

`tasks.scenarios`, `tasks.scenarioPaths` and `tasks.scenarioFree` (slower end-to-end commands) parse into the config and no host runs them now. The same holds for `tasks.contracts` ("Contracts").

### Contracts

`tasks.contracts` (globs of files that hold decided behavior) parses and nothing reads it.

## Looks

A look (a worker's pictures posted in the chat) is gone. Evidence images and videos of a proposal replace it ("Review", [web-client-tasks.md](web-client-tasks.md) "Proposals"); `tasks.captureBudgetMb` parses and nothing reads it.

## Search

Earlier messages and proposals are found with `wsx memory search` over the project's transcripts ([memory.md](memory.md) "Search backend"); there is no `wsx chat search`.

## By hand

The owner's hand-over of a worker's copy (`wsx task hand`) is gone. A session labelled `task-<n>-hand` of an older store is still left out of the Sessions lists (`session_news::is_task_session`).

## Session news

`wsx_core::session_news` holds the rule that leaves a workstream host's sessions out of the Sessions lists (`is_task_session`: label `task-<n>`, `task-<n>-hand` or `task-manager`, or provider `task` or `manager`). No service posts session news into a chat now; a blocked or ended agent session reaches the owner by the web's "An agent needs me" push.

## Stale worktrees

One rule, `wsx_core::stale`, says what an ordinary worktree delete loses, for the web's delete and the TUI's `d`. The automatic idle sweep of the old task store is gone; a workstream's own worktrees are removed by `wsx workstream maintain` ([design/unified-workstreams.md](design/unified-workstreams.md) "Lifecycle").

- `stale::loss` reads `git status --porcelain` and the commits on the branch that are neither on the default branch nor on a remote: the uncommitted files (the first named, the total counted) and the unmerged commits. None when git does not answer.
- The web's `GET`/`DELETE api/worktrees/<id>[?confirm=true]` (rights `session_start` and `files_write`): a clean merged or pushed worktree goes after one confirm; otherwise the answer names the loss (`needs_confirm`) until the confirm names it, then the removal is forced and the branch deleted. The main checkout is refused (409 `main_checkout`) and so is a worktree that holds a workstream's copy or session (409 `task_session`). `wsx worktree delete` still refuses uncommitted work and keeps an unmerged branch.

## Config

```yaml
tasks:
  checks: ["cargo fmt --check"]
  env: { CARGO_INCREMENTAL: "0" }                                # for the checks and the worker's commands
  profiles: { go: { detect: ["**/go.mod"], quick: "go vet ./...", scoped: "go test {units}", unit: { marker: go.mod, arg: "{dir}/..." } } }
  checkTimeoutSeconds: 1200
  workflow: { steps: [{ name: review, prompt: "..." }] }          # see Workflow
  turns: { headroom: 0.8, costCores: 1.0, costTurns: 8, ramMb: 1024, watchSeconds: 30, waitSeconds: 900, pollSeconds: 2, max: 16 }   # owner config only: when a worker turn starts (design/scheduler.md "Turns")
  ownerReminder: { enabled: true, firstHours: 4, everyHours: 24 } # Settings > Notifications writes the owner's one number
  deploy: { command: "sh deploy.sh", auto: true, quietMinutes: 10 }
  release: { command: "sh release.sh" }
  lead: { name: Atlas }                                           # the name the Workspace tree shows for the Front's session
memory:
  areas: { "web/**": "docs/web-brief.md" }                        # the brief joins the first prompt of a worker whose files meet the glob (memory.md "Start set")
```

The keys below are read today. A config that does not parse, or has a known key with a wrong value, refuses `wsx project commit`, `deploy`, `release` and `deployed`; unknown keys are ignored with one warning naming the file and up to 8 paths. Older keys of the task model (`tasks.agent`, `tasks.chats`, `tasks.land`, `tasks.prune`, `tasks.scenarios`, `tasks.contracts`, `tasks.minFreeGb` and the other disk and copy keys, `tasks.captureBudgetMb`) still parse and nothing reads them.

| Key | Read by |
|---|---|
| `tasks.checks`, `tasks.checkTimeoutSeconds` (1..86400, default 1200), `tasks.env`, `tasks.profiles` | the checks a worker's batch runs on its worktree (`workstream_host.rs`) and `wsx project commit`. Up to 64 checks; a check is at most 16 KiB; `env` holds up to 64 variables (`[A-Za-z0-9_]`, not digit first, never `PATH`, `GIT_EDITOR` or `WSX_*`) |
| `tasks.profiles.<name>` | a profile is data and a new language is a new profile. wsx ships `rust` (`wsx-core` `profiles.yml`); a project's entry of the same name changes it field by field (`env` by variable), `detect: []` turns it off. `detect` globs the tree's tracked paths; `env` is set for the commands and checks under `tasks.env`; `quick`, `scoped` and `unit` are the cheap check, the tests of the touched parts and how a part is named (`wsx_core::profile`) |
| `tasks.workflow.steps` | "Workflow" |
| `tasks.deploy.command`, `auto`, `quietMinutes`; `tasks.release.command` | "Deploy and release" |
| `tasks.turns` | the owner config only (`~/.config/wsx/wsx.config.yml`); a project's file is refused. The gate a worker turn starts through |
| `tasks.boundary.writable` | the owner config only, "Permissions" |
| `tasks.ownerReminder` | the web's reminder push ([web-client.md](web-client.md) "Notifications"); a project that names none takes the owner config's |
| `tasks.lead.name` | one trimmed line of at most 64 bytes, the Front's name in the Workspace tree (`TaskConfig::lead_shown_name`) |
| `memory.areas` | [memory.md](memory.md) "Start set" |

## Verify

`cargo nextest run --workspace --locked`; the agent-host integration tests in `crates/wsx/tests` run an isolated wsxd with `scripts/fake-claude-stream.py` as `claude`.
