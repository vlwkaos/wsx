# Unified workstreams

Replaces the split chat-lead/task-host mode with one project model: one owner-facing **Front**
conversation, durable **workstreams**, a single active worker lane, grouped **batches** and
**proposals**. Threads are conversation views; there is no stored topic field.

## Contract

- **Front**: one owner conversation per project. The lead answers, routes, calls `recall`/`seek`
  for bounded context, and records owner-level decisions. It is one agent entry; `LeadSettings`
  (`direct_write`, `trusted`) allows owner-requested direct edits in the main checkout without a
  second agent hierarchy. Private projects force direct writes off.
- **Workstream**: a durable topic with one adapter conversation, optional branch/worktree and
  proposal history. It exists without a process or worktree while parked. One workstream may be
  `Active` at a time.
- **Queue item**: owner/peer/lead/migrated request in `Backlog { group }`, `Queued { workstream }`,
  `InBatch` or `Done`. The scheduler (`workstream::scheduler`) picks a context-affinity priority
  item: owner pin/priority first, then target/focus affinity by tags, files and words, then a
  bounded age boost. Related queued/backlog items for the chosen workstream are grouped into one
  batch.
- **Batch**: one prompt delivered at a turn boundary. The dispatcher is the only writer of batches
  and enforces the single lane. A batch prompt includes all grouped requirements verbatim plus the
  structured handoff only on a first/renewed conversation.
- **Context policy** (`provider.rs`): provider descriptors own endpoint, key variable, account
  bucket, context window, compaction mode and cache TTL. Thresholds are
  `soft = min(500k, 60% window - reserve)`, `hard = min(800k, 80% window - reserve)`.
  `Keep` continues the cached conversation; `Compact` asks a provider with native compaction to
  compact at a batch boundary; `Renew` starts a fresh conversation from the workstream's
  structured `Handoff` (returned with every batch result, no extra summarization call). A parked
  conversation after its cache TTL with substantial context renews instead of rebuilding cache.
- **Model switching**: `wsx workstream switch-model --workstream <id> --adapter ...
  --model ...` (or `--lead`) changes a conversation's adapter/model without locking the chat to
  one provider. The exact same adapter/model keeps the cached session; any other switch returns a
  clear cache-bust warning and renews the conversation from its stored `Handoff` at the next batch
  boundary. Private workstreams refuse remote models.
- **Routines**: a routine remains either a plain command argv or a wsx-native `agent` action.
  `wsx routine add ... --agent [--workstream <id>] [--agent-adapter A --agent-model M]` posts the
  prompt into the unified workstream store (target workstream, or the project Front lead) instead
  of naming an external model CLI. Model choice, fallback, context policy and cache-switch warnings
  stay in wsx's own interface; an optional adapter/model override uses the same cache-impact rule.
- **Proposal**: what a batch produced: base/branch, commits/paths, checks, advisory evidence,
  summary, pending knowledge deltas and landing mode (`Choose` shows Main/PR, or `Main`/`Pr`).
  Evidence does not block landing; it is pruned after close/expiry (`evidence_ttl_ms`, default 7
  days). A proposal produced by an agent below the workstream's starting level is
  `PendingReview`; only a reviewer at or above `required_level` can accept/reject it, and its
  knowledge becomes active only when landed.
- **Private sharing**: private workstreams only reach local models. `share_private_to` requires
  explicit owner approval and imports only the selected body/artifact into a public conversation;
  the receiver never reads the private transcript.
- **Peers**: one `Message` primitive between conversations. A peer message to a workstream
  becomes a queued item; there is no second chat store.
- **Terminal**: ordinary wsxd shell sessions remain first-class outside triage/queue, including
  main-checkout terminals for fixing wsx itself.

## Storage and automatic migration

`wsx_core::workstream::Store` keeps `$state/workstreams/schema.json` (version 1) and one
owner-only atomic JSON file per project. `Store::at(state_dir)` automatically migrates an existing
legacy `tasks/`/`tasks/chats/` layout on first open: it reads old task records, open-task logs,
results and chat logs, maps tasks to parked/queued workstreams and proposals (preserving ready/
landed/closed/failed task numbers as proposal numbers), imports chat log messages to Front,
writes the new store in a staging directory, archives the legacy folder as a sibling
`tasks.migrated-<timestamp>`, and commits atomically. A failure leaves the legacy store untouched.
Runtime code reads only the new schema; `workstream::migrate` is the sole legacy reader.

## CLI

`wsx workstream status|say|dispatch|complete|land|review` exposes the state machine headlessly
(JSON with `--json`). `say` writes to Front or directly queues for `--workstream`; `dispatch`
starts the next grouped batch and prints its prompt; `complete` records the worker result,
handoff context/session and proposal; `land` lands on main or records a PR URL; `review`
accepts/rejects a pending-review proposal.

## Providers

`wsx_core::provider` is the data table read by the workstream scheduler, task accounts and the Pi
boundary. `opencode-go` and `opencode` are Pi providers with base
`https://opencode.ai/inference/go` / `https://opencode.ai/inference`, key `OPENCODE_API_KEY`, and
`opencode.ai` egress. Pi's own provider catalog and `x-opencode-session` header cover Go's models;
wsx passes the key only to agents whose provider names it and keeps each launch's models/auth
isolation.
