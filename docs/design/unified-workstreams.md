# Unified workstreams

Replaces the split chat-lead/task-host mode with one project model: one owner-facing **Front**
conversation, durable **workstreams**, a single active worker lane, grouped **batches** and
**proposals**. Threads are conversation views; there is no stored topic field.

## Contract

- **Front**: one owner conversation per project with its own persisted `ContextState` (provider
  session, token count, generation, cumulative session cost and wait). A normal Front turn resumes
  the same provider session and sends only the waiting messages plus the small live
  workstream/queue summary, so the provider's cached conversation prefix stays valid and a fixed
  transcript window is not resent every turn. A first turn, a renewed conversation (provider
  context threshold), or a model switch starts a fresh provider session with the bounded recent
  Front transcript (~24k chars, older messages named as omitted) and the project-wide memory rules;
  after that the new session resumes incrementally. Front answers, routes, accepts queued
  peer messages from chats, calls `recall`/`seek` for bounded context, and records owner-level
  decisions. It is one agent entry; `LeadSettings` (`direct_write`, `trusted`) allows
  owner-requested direct edits in the main checkout without a second agent hierarchy, and the
  adapter's own trust (Claude on Anthropic's endpoint only) stays authoritative. Private projects
  force direct writes off.
- **Companion (epic)**: a synchronous conversation beside Front, created only when the owner
  opens one — never pre-created per project. It has its own persisted `ContextState`, goal,
  notes and agent, answers like Front, and spawns/routes only workstreams it owns
  (`Workstream.owner_companion`); prompts list only its own queue namespace. It shares the
  project's files, skills and written memory (landed knowledge, area briefs, notes read via
  recall), never a live transcript or backlog with Front or another companion. A Front
  `spawn` action creates an owned workstream and optionally routes the pending message into
  it. Closing the loop stays explicit: mentions are peer messages, outcomes are written
  knowledge. Companions appear in lists only where one was opened.
- **Workstream**: a durable topic with one adapter conversation, optional branch/worktree and
  proposal history. It exists without a process or worktree while parked. A *lane* is one
  batch executing now; there is no fixed lane count. Admission is load-adaptive
  (`workstream::lanes`, the retired turn gate's lean rule): the host samples load and cores
  and admits while projected load (average plus what recently started batches owe inside
  the watch window) stays under `tasks.turns.headroom` of cores, up to `tasks.turns.max`;
  with nothing running one batch always admits. On-demand overrides come first by score: a
  pinned item (backlog triage's Pin/elevate) or one that waited out `waitSeconds` starts
  past the budget, up to the hard max. Host checks additionally serialize machine-wide
  through a flock check slot.
- **Queue item**: owner/peer/Front-routed/migrated request in `Backlog { group }`, `Queued { workstream }`,
  `InBatch` or `Done`, namespaced by `owner_companion` (Front's daily queue is the unowned
  namespace). Scheduling stays project-global. The scheduler (`workstream::scheduler`) picks a context-affinity priority
  item: owner pin/priority first, then target/focus affinity by tags, files and words, then a
  bounded age boost. Related queued/backlog items for the chosen workstream are grouped into one
  batch.
- **Batch**: one prompt delivered at a turn boundary. The dispatcher is the only writer of batches
  and enforces the single lane. A batch prompt includes all grouped requirements verbatim plus the
  structured handoff only on a first/renewed conversation.
- **Context policy** (`provider.rs`): provider descriptors own endpoint, key variable, account
  bucket, context window, compaction mode and cache TTL. Thresholds are
  `soft = min(500k, 60% window - reserve)`, `hard = min(800k, 80% window - reserve)`.
  `Keep` continues the cached conversation; at `Compact` (soft) a Front/companion turn first
  checkpoints a structured digest from the warm session into `ContextState.digest` and renews
  from digest + recent tail, while a worker's every-batch structured `Handoff` is its
  checkpoint; `Renew` starts a fresh conversation from the workstream's
  structured `Handoff` (returned with every batch result, no extra summarization call). Idle
  expiry never forces `Renew`: a resumed cold cache rewrites the same prefix a renewal would,
  but keeps the whole context — renewal is reserved for the hard limit. Front/transcript
  rebuilds on fresh/renew/switch use a window-derived character budget
  (`(window/8).clamp(24k, 128k)`, message clip a sixth of it), not one fixed cap.
- **Model switching**: `wsx workstream switch-model --workstream <id> --adapter ...
  --model ...` (or `--lead`/`--companion`) changes a conversation's adapter/model without locking
  the chat to one provider. The exact same adapter/model keeps the cached session; any other
  switch returns a clear cache-bust warning. Handover is checkpoint-first and token-bounded:
  a worker renews from its stored `Handoff`, rendered under a hard char budget scaled to the
  new model's window (goal, decisions, open loops, next steps, files — never a transcript
  bulk); a Front/companion switch instead *defers* disposal — the old session is kept, and the
  next turn first checkpoints it on the old agent into `ContextState.digest` only when its
  measured size is at most 150k tokens (or still cache-warm for the soft checkpoint), then
  clears it, bumps the generation, and starts fresh from digest + a recent tail capped at
  24k chars. Oversized or cold sessions skip the checkpoint entirely and renew from the last
  digest + tail: switching models never spends a full-context rewrite to save context.
  Switching back to the original agent cancels the pending handover. Private workstreams
  refuse remote models.
- **Routines**: a routine remains either a plain command argv or a wsx-native `agent` action.
  `wsx routine add ... --agent [--workstream <id>] [--agent-adapter A --agent-model M]` posts the
  prompt into the unified workstream store (target workstream, or the project Front) instead
  of naming an external model CLI. Model choice, fallback, context policy and cache-switch warnings
  stay in wsx's own interface; an optional adapter/model override uses the same cache-impact rule.
- **Proposal**: what a batch produced: base/branch, commits/paths, checks, advisory evidence,
  summary, pending knowledge deltas and landing mode (`Choose` shows Main/PR, or `Main`/`Pr`).
  Evidence does not block landing; it is pruned after close/expiry (`evidence_ttl_ms`, default 7
  days). When the project configures `tasks.checks`, the host runs them after the worker turn
  (profile env merged, `checkTimeoutSeconds` bound, full logs kept host-side) and they replace
  the worker's self-reported checks as the proposal's record; any failure fails the proposal
  naming the commands. Skills the host observed the worker read are recorded on the proposal.
  Detected language `tasks.profiles` also contribute their edit-loop note (quick/scoped) to
  worker instructions; the full gate stays the configured checks. Main landing is a real git operation: it requires a clean workstream worktree, rebases
  the workstream branch onto the current default branch when main moved, refuses with a named
  conflict or dirty-file error while leaving the proposal `Ready`, then fast-forwards the default
  branch through the main checkout's guards, records `landed_commit`, and advances the
  workstream's `base`. Then `land::after_landed` (CLI and web alike) removes the clean worktree,
  applies the knowledge and, with `tasks.deploy.auto`, starts `wsx project deploy --if-new` outside
  the caller's process tree, so a deploy that restarts the web server still records itself. A proposal produced by an agent below the workstream's starting level is
  `PendingReview`; only a reviewer at or above `required_level` can accept/reject it, and its
  knowledge becomes active only when landed.
- **Private sharing**: private workstreams only reach local models. `share_private_to` requires
  explicit owner approval and imports only the selected body/artifact into a public conversation;
  the receiver never reads the private transcript.
- **Peers**: one `Message` primitive between conversations. A peer message to a workstream
  becomes a queued item; there is no second chat store.
- **Web host**: `wsx web serve` runs a background host (`workstream_runner`). When a project's
  state file changes it starts one process per turn: `wsx workstream lead` for the Front and for
  each epic with a waiting message (owner or peer), and `wsx workstream run --batch <id>` for
  each open batch, so the Front answers while chats work and up to `settings.lanes` chats work at
  once. The runner itself starts queued work (`dispatch_batch_…_with_limit` under the store lock),
  so it knows which batch each process runs. Every process holds its turn's lease
  (`Store::try_lease`: `front`, `epic-<id>`, `batch-<id>`), so a second host for the same turn (a
  restarted runner, a CLI `run` beside the web's) does nothing. Every load that ends in a save
  holds the project's write lock (`Store::lock`, `Store::update`), never across an agent turn.
  Before a long turn the host claims pending messages as `Delivered` and after it
  reloads the state before applying the result, so messages, model switches and other edits made
  while the agent works are kept. Adapter failures are recorded (a Front error reply or a failed
  proposal), answer the messages and clear the lane instead of leaving the UI waiting forever.
  `ContextWait` pauses the affected Front conversation or active batch until its reset time and
  the host wakes itself to retry; the web UI shows the wait instead of a forever typing bubble.
  `wsx project stop` pauses automatic work until the owner's next message (which clears the stop
  marker). Migrated legacy queue items stay visible for explicit handling and are not started
  automatically by the web host.
- **Verification loop and blocked work**: a worker result that fails host checks or misses a
  configured review-skill read is sent back once in the same session with the defect named
  (check-retry / review-proof), then fails the batch. A worker may instead end `blocked` with
  one owner `question`: the workstream waits on the owner (`WaitingOwner`, items `Held`), the
  question is posted in its chat, and the owner's next message there answers it. Failed
  proposals and failed Front replies carry Retry actions that re-queue the same work/message.
- **Progress**: adapter progress lines during a turn are persisted throttled (10s) as quiet
  notice messages in the turn's conversation, so the open page shows work moving; they fold
  into the activity row and never become bubbles.
- **Harness sign-in**: Settings > Models shows per-harness sign-in state and each picker row its
  own. OpenCode sign-in runs there via the device flow (`POST /api/harness/login/opencode`, code + URL, polled status);
  Pi sign-in (`/login` in a terminal) reaches launches through the linked `auth.json` in the
  isolated Pi home; Claude sign-in stays in its config dir.
- **Accounts, usage and waits**: Front and worker turns run through the existing adapter policy,
  share `wsx_core::agent` account records for usage limits, failed sign-ins and daily budgets,
  and check the account before launching. A limit, sign-in failure or budget overrun records the
  account wait and persists a `ContextWait` rather than failing the work; a missing API key is
  shown immediately as a configuration error instead of waiting. The provider conversation's
  cumulative `session_cost_micro_usd` is passed as `cost_base` on resume and updated from each
  turn's usage, and daily spend is recorded on the account.
- **Knowledge and skills**: a fresh or renewed worker turn includes the project's memory start
  set (area briefs and active rules for its files, bounded to 4 KiB), and a fresh Front turn
  includes project-wide rules. The owner's skills (and the project's own served skills) are
  copied into a host-owned `skills-plugin/` folder readable through the agent boundary; the
  instructions name the folders and skills without a skill listing or tools, and the layout is
  the one adapter read-detection recognizes, so a worker's skill reads are recorded on its
  proposal.
  The composer offers `/` skill autocomplete (owner and project skills by name/description,
  from `GET …/skills`); picking inserts `/<name>` as typed, matching the one-name rule.
- **Memory rules and missing keys**: memory start context is bounded and omitted facts remain
  findable through `wsx memory recall`; a provider configuration error (for example no
  `OPENCODE_API_KEY`) is never converted into a silent limit wait.
- **Terminal**: ordinary wsxd shell sessions remain first-class outside triage/queue, including
  main-checkout terminals for fixing wsx itself.

## Changes while a turn runs

What happens to work in progress when the owner changes something. A turn wsx ends leaves an
alert line where it ran (`MessageKind::Alert`, never folded into activity); what it claimed stays
open: a message waits for the next answer, a batch runs again (`Batch::runs` above one tells the
worker its worktree may hold part of the work).

| Change | Front or epic turn running | Batch running | Waiting on its account | Queued |
|---|---|---|---|---|
| Its model | The runner ends the turn; "Model switched from A to B: stopped the answer in progress"; B answers the same message. A turn that ends before the runner sees the switch is dropped the same way (`lead_turn` checks the agent before applying) | The runner ends the run; the batch runs again on B from its handoff. A host that finishes anyway records nothing (`run_batch`) | The wait ends (`switch_context`); B answers now | Starts on B |
| Lanes (`settings.lanes`) | Not affected | Lowering stops nothing | Not affected | Waits for a free lane |
| Next chat's model (`worker_agent`) | Not affected; the Front's `spawn` uses it from then on | Not affected | Not affected | New chats only |
| Project stop | The runner ends it: "Stopped: stopped the answer in progress" | The runner ends it; it runs again after the owner's next message | Stays waiting | Nothing starts until the owner's next message |
| A lost sign-in | The turn fails into a sign-in wait (`WaitKind::SignIn`): the page says "sign-in failed" with Sign in | Same, for the batch | Retries at its time, or at once on a new model | Starts and meets the same wait |

The page draws a wait over the composer (`WaitLine`: the account, limit / sign-in failed / daily
budget spent, when it resumes, and "Use another model" or "Sign in"), never a typing bubble.
Each reply records the model that wrote it (`Message::by`), shown as its author, so a switch is
visible in the transcript. A switch away from a model that waits on its account skips the
handover checkpoint on that model (it could not answer) and renews from the last digest and
the recent tail.

## Roles

`[roles]` in config-v2.toml (Settings > Models, `PUT api/models/roles`) names a favorite
(`[[agents]]` entry) for each job; `wsx_core::workstream::roles` reads it at each turn, so a
change applies to the next one. A role whose favorite is removed falls back to its default.

| Role | Does | Unset |
|---|---|---|
| front | a new project's Front (`roles::new_project`); a project keeps its own after | `default_agent()` |
| planner | plans each batch before the worker: a read-only turn (the reviewer's reach) in the worktree, from the memory start set of the batch's files plus `wsx memory recall`/`search`; its plan (steps, files, checks, risks, "Knowledge used") is kept on the batch (`Batch::plan`, so a re-run does not plan again), shown in the chat as **Plan** by its model, and added to the worker's prompt | no planning turn |
| worker | a new work chat's model when its project names none (`roles::worker_for`) | the Front's |
| advisor | answers a worker that ends a turn with `status: advise` and a question: the host asks it (read-only, outside the worker's boundary) and the worker's same session continues with the answer, at most `ADVICE_PER_BATCH` (3) times a batch; past that the worker is told to decide, and a further question ends the turn | the worker is not offered it |
| stand_in | answers the owner while a Front's or an epic's model waits on its account | messages wait |

The planner is skipped when it is the worker's own model, when the batch already has a plan, and
when the Front marked the work `direct` (an item tag) for a small, clear change. The Front's
prompt lists the favorites with their level; its `spawn` may name one (`model`) for hard or
routine work. The page (`models.js` `Roles`) draws Front, Planner and Worker as numbered steps
on one line, Advisor and Stand-in under them, each with its favorite and level; a tap opens the
picker, whose first row is the job's default.

## Exchanges between chats

A peer message records the conversation it came from (`Message::from`). Both ends draw it as an
exchange card (`ExchangeCard`): "From <chat>" or "To <chat>", the other chat's name (the Front
by its project's name, an epic by its title, a chat by its label) in that chat's color, at most
three lines until a tap opens the rest. A conversation's own agent is named by the model that
wrote the reply, not by a role word. Labels stored before `from` (`manager:<x>`, `chat:<x>`,
`Chat · <x>`) show the name alone.

## Lanes

`settings.lanes` (default 2, 1 to 8) is how many work chats run at once: `lanes::owner_gate` caps
the host's load gate (`tasks.turns`) by it, the wait override included, for the web runner and
`wsx workstream dispatch`/`run` alike. Lowering it stops no running batch; queued work waits for a
free lane. `settings.worker_agent` is the model a new work chat starts with (the Lead's routing
and New work chat); unset, it is the Front's (`default_agent`). The Front's header shows the
model and `running/lanes`; each opens its sheet (Model, Work lanes), which `POST
api/workstreams/<project>/model` and `POST api/workstreams/<project>/lanes {lanes?, worker?}`
(`worker.adapter` empty: same as Front) write (`crates/wsx/tests/workstream_lanes.rs`).

## Storage and automatic migration

`wsx_core::workstream::Store` keeps `$state/workstreams/schema.json` (version 1) and one
owner-only atomic JSON file per project. `Store::at(state_dir)` automatically migrates an existing
legacy `tasks/`/`tasks/chats/` layout on first open: it reads old task records, open-task logs,
results and chat logs, maps tasks to parked/queued workstreams and proposals (preserving ready/
landed/closed/failed task numbers as proposal numbers), imports chat log messages to Front,
writes the new store in a staging directory, archives the legacy folder as a sibling
`tasks.migrated-<timestamp>`, and commits atomically. A failure leaves the legacy store untouched.
Runtime code reads only the new schema; `workstream::migrate` is the sole legacy reader.

## Web curation

- **Home** shows one two-line row per project *that holds a conversation* (a Front message, a
  chat or work under way) with its preview, trays and time; a registered project without one is
  not listed. The + in Home's top row opens New chat: a list of the projects, each opening its
  Front (where work chats and epics are made). Projects quiet for 14 days with nothing open fold
  behind a button.
- **Chats vs Front**: the project screen opens Front; each created chat is a separate workstream
  with its own title, goal, model and context. Companions (epics) the owner opened appear in
  their own Epics section — a project with none shows none — and open a synchronous companion
  conversation whose queue holds only its owned workstreams. The header's Chats sheet shows
  Front, epics, recent chats (or search results), a New chat / New epic form, and the archive
  folded away. The queue lives in the same sheet only when items wait, scoped to the open
  conversation's namespace. New chat, New epic and model switching are also in the `⋯` menu.
  The header names the project (and the open chat/epic), not both Front and lead words for one
  speaker; bubbles carry no `(lead)` suffix.
- **Mentions**: `@` in a composer picks Front or another chat. Sending posts one peer message
  between those conversations; a workstream target queues it and Front records it. Authors show
  chat names, not worker numbers.
- **Front identity and numbers**: one word everywhere — the coordinator conversation is
  **Front** (its speaker reads "Front", colored by `leadColor` from the project id); there is
  no second "lead" name for it. Chat speakers use the same palette from their workstream id.
  Workstreams keep their `#id` in the chats list and the Front "replying" line, and proposals
  keep their preserved numbers. The header shows the short model name and keeps the full
  adapter/model/effort in its title and the model sheet.
- **Model**: the project Front model is the default for new chats and can be changed with the
  model sheet's rows: the owner's favorite models from Settings > Models (the global `[[agents]]`
  in order, with tags and level), else wsx's presets — the `opencode` presets
  `opencode-go/deepseek-v4.1-flash` (DeepSeek V4.1 Flash 1214) and `opencode-go/muse-ember-1.1`
  (Muse Ember 1.1) on OpenCode Go, and Claude models — or a custom adapter/model/effort.
  A per-chat change applies only to that chat and preserves the cache when the pair is unchanged.
- **Routines**: a Routines pill appears only when the project has routines and lists schedule,
  last run, target and enable/run-now actions from wsxd's scheduler.
- **Transcript**: background events and system notices fold into one quiet activity line; long
  chat updates fold their details; proposals show concise summaries and a detail sheet with
  checks, files, evidence images/videos and knowledge. The open chat shows a typing bubble with
  elapsed time while a batch works and a replying link while another chat works from Front.
- **Payload and rendering**: the preview trims archived chat bodies, proposal summaries and
  check output, and scopes messages/proposals to the open conversation; it carries the newest
  200 messages (`limit`, raised by Show earlier; `messages_more` counts the rest), the 30 newest
  parked chats as list rows (`parked_more`; `chats=all` for the chat list's archive and search)
  and, of a chat's closed proposals, the newest. The server keeps each project's last read
  state while its file is unchanged, and a poll that sends back the reply's `rev` gets
  `unchanged` with no state while the file, the stop, the window and the view are the same
  (`crates/wsx/tests/web_workstream_poll.rs`). The page caches rows by signature so polls only
  redraw changed rows. Idle polls wait longer than active ones.
- **Worker workflow**: batch instructions follow context → plan → build → focused checks →
  review → knowledge, include the owner's configured workflow steps, and ask for a short
  `What changed` / `Verification` / `Left open` summary.
- **Structured worker result**: the worker turn returns `title`, `summary`, `checks`
  (`command`, `exit`, `timed_out`, `output`, `ms`), `evidence` (`kind`, committed relative `path`
  or `url`, `caption`), `knowledge` (`fact`/`rule`/`episode`, one-sentence `text`) and `handoff`.
  Claude returns it through `--json-schema`; Pi returns the same object in a `wsx-result` fenced
  block, which is stripped from the human summary. The host persists these fields on the
  proposal. File-backed evidence is copied from the worktree into
  `workstreams/data/<project>/evidence/<proposal>/` and served to the web client at
  `api/workstreams/<project>/proposals/<proposal>/evidence/<index>`; an image or diagram is shown
  in the proposal sheet. Unknown or missing evidence paths, unrun checks and malformed result
  fields never fail the batch.
- **Knowledge activation**: a landed proposal's `knowledge` deltas are written to the project's
  memory store (`fact`/`rule` verified by `task:<proposal>` with the proposal's changed paths,
  `episode` unverified) automatically by both CLI and web land; pending, failed and open PR
  proposals activate nothing. Attachment/evidence bytes and the proposal record remain together
  under the unified store.

## CLI

`wsx workstream status|say|dispatch|complete|land|review` exposes the state machine headlessly
(JSON with `--json`). `say` writes to Front or directly queues for `--workstream` and clears a
project stop marker; `dispatch` starts the next grouped batch and prints its prompt; `lead`
processes pending Front messages with the project model, resuming its stored session and adding
the Front transcript only for a fresh conversation; `run` dispatches (or resumes) one real
worker batch (`--skip-migrated` ignores legacy items); `complete` records the worker result,
handoff context/session and proposal; `land` performs the git landing on main (or records a PR
URL); `review` accepts/rejects a pending-review proposal. The web server drives `lead` and
`run` automatically; a missing provider key or adapter failure is shown in the conversation as
a Front error reply or a failed proposal and never leaves the queue or active lane stuck.

## Lifecycle (worktrees and artifacts)

A worktree is created lazily at first dispatch (`<repo>-ws-<id>` on `wsx/ws-<id>`) and kept
while anything depends on it: an undone batch, an open item, or an open proposal
(Ready/PendingReview/PR). The host sweep (`workstream maintain`, also run by the web runner
when nothing else is queued, and after a landing or a review-close) removes a candidate
worktree only when `git status` is clean — never forced — deletes its branch only when merged
into its base, and clears both fields so the next dispatch recreates them (reattaching a kept
unmerged branch). Failed proposals keep their worktree for inspection/retry; dirty worktrees
are left untouched. Parked workstreams that stay lose their profiles' build-output folders
(`tasks.profiles[].output`) in the same sweep. Evidence bytes already live in the evidence
store, so removal never loses proposal attachments. Recorded skills-read and host check logs
live with the proposal/runtime, not in the worktree. When a closed proposal's evidence expires
(`evidence_ttl_ms`, 7 days) its checks keep their command and exit and the last 1,000
characters of their output.

## Providers

`wsx_core::provider` is the data table read by the workstream scheduler, task accounts and the
agent boundary. `opencode-go` and `opencode` have both a Pi provider row and an `opencode` CLI
adapter row, with base `https://opencode.ai/inference/go` / `https://opencode.ai/inference`, key
`OPENCODE_API_KEY`, and `opencode.ai` egress. The OpenCode adapter runs the owner's installed
OpenCode CLI (`opencode run --standalone --format json`) with private per-turn XDG config/state/
cache folders and wsx's persistent session database under `state/opencode`, resuming the stored
`ses_...` id across turns to preserve OpenCode's prompt cache. It resolves the owner's OpenCode
subscription login with `opencode --standalone auth export opencode` (or an explicit
`OPENCODE_API_KEY`) into memory for that launch only; the token is never logged or persisted.
Pi's own provider catalog and `x-opencode-session` header remain available for custom Pi agents;
wsx passes the key only to agents whose provider names it and keeps each launch's models/auth
isolation. The web model sheet offers the owner's favorites, else `opencode-go/deepseek-v4.1-flash`
(DeepSeek V4.1 Flash 1214) and `opencode-go/muse-ember-1.1` (Muse Ember 1.1) as `opencode` adapter
presets alongside Claude models, plus custom pairs. Every row's hint carries the harness sign-in state found on this machine
(environment key, credential file, or OpenCode database), so a missing login is visible in
the picker before a turn fails on it. OpenCode sign-in itself happens in Settings > Models (device
flow above); Pi signs in with `/login` in a terminal and launches read that `auth.json`
(linked into the isolated Pi home, so refreshes write back); Claude signs in under its
config dir in a terminal.
