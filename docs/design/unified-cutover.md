# Unified workstream cutover

Safe, one-release replacement of the old chat/task runtime with unified workstreams. There is no
runtime compatibility layer in the final tree: development may keep both implementations on the
branch, but the cutover commit switches every host, CLI, web and TUI consumer to the new store,
then deletes the old ones. The one-shot migrator is the only old-format reader.

## Cutover transaction

The upgrade entry point (the owner that handles daemon replacement, before any new command or UI
serves) performs this sequence under `$state/.workstreams.migrate.lock`:

1. **Quiesce.** Ask the running daemon to close only hidden orchestration sessions
   (`task-<n>`, `task-<chat>`, `task-repo-<id>`, `task-<n>-hand`) and stop their host process
   trees. Leave owner terminals, shells and interactive agent sessions running. Mark any
   interrupted open task as queued work for its migrated workstream. Refuse cutover if a hidden
   host does not leave within the bounded wait; retry is safe because nothing was written.
2. **Preflight.** Run the read-only `workstream::migrate::plan` equivalent on the real state root;
   check schema absent/current, archive target writable and free space for the new store. Report
   counts of projects, tasks, chats, open items and pending-review proposals.
3. **Stage.** Read legacy `tasks/` and `tasks/chats/` with the migrator only, write the new store
   into a sibling `.workstreams.migrating-*` directory, read every staged project back and compare
   it to the staged value, and write `migration.json` receipt (`verified: true`).
4. **Archive and commit.** Rename legacy `tasks/` to sibling `tasks.migrated-<timestamp>` and
   atomically rename the staged store to `workstreams/`. If the final rename fails, rename the
   backup back and remove staging; legacy remains authoritative. Old store is never read again.
5. **Start new runtime.** New wsx/daemon creates its workstream Front, posts one migration notice
   with the backup path, and resumes only the highest-priority in-progress batch on the single
   lane. Tasks waiting on the owner stay waiting; ready/landed/closed/failed task numbers remain
   proposal numbers. Self-healing cleanup applies the normal evidence/parked-workstream bounds.

No new-runtime write occurs before step 4 commits. Rollback is the legacy backup before the first
new-runtime write; after that the store is forward-only and older binaries refuse schema `1`.
The legacy archive is kept untouched for manual recovery and is not a runtime format.

`wsx workstream cutover` prints the plan and the hidden sessions it would close without writing;
`wsx workstream cutover --apply` closes only labels/providers matching the old task/chat/repo host
rule (never ordinary terminals, shells or interactive agents), waits for them to leave, then runs
the locked migration and prints the backup/receipt counts. Other `workstream` commands use
`Store::open_existing` and refuse an unmigrated store instead of triggering migration implicitly.

## Safe implementation order

Each phase stays on a branch with the old runtime untouched until the final cutover commit:

1. **Core and provider** (implemented): `wsx_core::workstream` model, context-affinity scheduler,
   coordinator, versioned store, migrator, provider table and OpenCode Go via Pi, `wsx workstream`
   CLI. Old runtime still uses old paths on this branch only.
2. **Engine hosts**: replace `task_host`/`chat_host`/`repo_host` with one project Coordinator and
   one reusable workstream host using existing adapters, boundary/egress, scheduler, checks/review/
   land, copy/seed and media primitives. Keep tests at the owner (`crates/wsx/tests`) with fake
   adapters; prove one active worker, queue grouping, context renewal/handoff, private share and
   lower-level review before touching UI.
3. **Web/TUI/CLI replacement**: unified Project screen (Front + Workstreams + Backlog + Proposal
   sheets with media/diagrams and icon actions), unified Session terminal list, one workspace TUI.
   Delete old `wsx chat` TUI mode, old chat/task APIs, routes and commands together; keep terminal
   shell sessions in the unified list.
4. **Config rewrite**: replace `[tasks]`/lead/chat keys with `[workstreams]`/lead settings in
   project/owner config; migrate `config-v2.toml` and `wsx.config.yml` in the same transaction;
   parser refuses old keys with a recovery message (not a compatibility reader).
5. **Delete old code and tests**: remove old `task`/`chat` store/host/runner/repo/needs/view/web/
   TUI modules and their saved-format readers; update saved-format corpus so old fixtures feed
   only the migrator; update AGENTS/docs; run `cargo nextest run --workspace --locked`, doctests,
   clippy `-D warnings`, design lint and migration replay on a copied real store.

## Verification gates before merging the cutover

- Migration tests on copied legacy fixtures: dry-run is read-only; concurrent opens migrate once;
  fail before archive leaves legacy untouched; fail after archive restores it; receipt matches
  backup and counts; newer schema refuses; `open_existing` never reads legacy.
- Engine scenarios with fake adapters: queued follow-ups coalesce into one batch; only one
  workstream Active; continuation-affinity picks related work first; hard context threshold renews
  with handoff and no extra summarization call; private share requires owner approval; lower-level
  result is PendingReview and cannot land before review; evidence expires and idle workstreams
  park.
- Cutover drill on a copy of the real store: run plan, quiesce hidden sessions, migrate, open new
  web/TUI, verify projects/tasks/chat history/media/worktrees and one resumed batch; then restore
  from backup in a second copy to prove the rollback path before commit.
- No old routes, commands or saved-format readers remain in the final diff; grep the tree for old
  chat/task host entry points and schema readers as a release gate.
