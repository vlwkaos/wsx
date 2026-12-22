# wsx

Project-first terminal workspace manager: `Project → Worktree → Session → Pane → Terminal`.
`wsxd` owns sessions, PTYs and Ghostty terminal state. `wsx` is the ratatui TUI and CLI client.

Release rules, verified gotchas and the recurring audit axes are in @AGENTS.md.

## Quick Reference

```bash
cargo build -p wsx -p wsx-daemon          # adjacent target/debug/wsx and wsxd
pnpm install --frozen-lockfile            # tsc (pinned) for the web type check, crates/wsx-web/tests/typecheck.rs
cargo nextest run --workspace --locked    # unit and integration tests
cargo test --workspace --locked --doc     # doctests
scripts/dev.sh [web|env|stop|reset]       # this build as a separate wsx (own wsxd, web on :4699, TUI) under .work/dev
```

Tests that open a PTY or a Unix socket fail inside a command sandbox. Rerun them outside it.

## Crates

- `crates/wsx-core/` — published library: `cache`, `config`, `folders`, `fs_util`, `git`, `hooks`, `integration`, `memory` (the `memory` contract's record store, `docs/memory.md`), `model`, `ops`, `panel`, `process` (bounded runs and process-group stops), `project_search`, `routine` (store, cron, `local` clock and trigger text), `runtime` (wire protocol and client), `stale`, `task`, `usage` (the per-project usage ledger and its sums, `docs/web-client-tasks.md` "Usage").
- `crates/wsx-terminal/` — PTY runtime and embedded `libghostty-vt` (`vendor/libghostty-vt`).
- `crates/wsx-daemon/` — `wsxd`: state, leases, streams, agent lifecycle, live handoff.
- `crates/wsx/` — TUI (`app.rs`, `ui/`) and CLI (`cli.rs`).
- `crates/wsx-web/` — hosted web client behind `wsx web serve`: `src/` server, `web/` browser files embedded as written, `web-types/` the server's reply types as TypeScript, written from the Rust (`docs/web-client.md` "Verification").
- `crates/wsx-mermaid/` — the TUI chat's mermaid drawings: `lovely-mermaid`'s released JavaScript (vendored, pinned by `scripts/vendor-lovely-mermaid.sh`) on QuickJS.

## Where to look

- `docs/` — one contract per file, for example `agent-orchestration.md`, `daemon-discovery.md`, `terminal-exit-ordering.md`, `terminal-synchronized-output.md`, `terminal-raw-stream.md`.
- `docs/design/hot-paths/README.md` — where the terminal path spends CPU, the benchmark (`scripts/bench-terminal.sh`) and what each change gained.
- `crates/wsx-core/src/runtime/protocol.rs` — protocol version and `DAEMON_REVISION`.
- `crates/wsx-core/src/integration/` — agent hook installers and status mapping.
- Unknown project term or prior decision: `/seek <topic>` before guessing.
