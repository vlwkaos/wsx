# Lean 0.44: what the cleanup before the release found, did and measured

Owner (wsx 8014): inspect what was built since v0.43.0 (1266 commits), clean up unused internals, make the
repo leaner. Internals only: no screen changes. This file is the plan and the record; the table at the end
holds the before and after.

## Findings and what was done

| # | Finding | Proof (tool) | Done |
|---|---|---|---|
| F1 | `docs/design` held 52 MB: 533 PNGs and 65 capture scripts of designs already built | `git ls-files docs/design \| xargs du -k` | pictures and capture scripts of the 19 designs untouched since 12-11 removed (`git show v0.43.0:<path>` has them), except the 21 pictures `docs/secrets.md` links, which stay; their READMEs lose the picture rows and say so. `docs/design/hot-paths` and `lean-0.44` have none. A task thread reads its pictures from the task's own `captures/` (`web/tasks.rs::picture` through `pictures::read(&dir, "captures/...")`), never from `docs/design`. |
| F2 | stale designs: `deep-audit-2026-12.md` (its steps were executed), `optimistic-landing.md` (replaced by the land follow-up design in `docs/tasks.md`) | no inbound reference | deleted |
| F3 | scripts nothing runs: `eval-desk.py`, `replay-landing.py` | `rg --hidden -F <name>` found no caller | `eval-desk.py`, `replay-landing.py` and `test-release-rerun.sh` deleted (owner: yes) |
| F4 | unused Cargo deps in `crates/wsx`: `glob`, `toml` | `RUSTFLAGS=-W unused_crate_dependencies cargo check --workspace --all-targets`; `rg 'glob::\|toml::' crates/wsx` | deleted `glob` and `toml` from `crates/wsx/Cargo.toml` (Cargo.lock too) |
| F5 | duplicate helpers: `age` (task_chat.rs, ui/home.rs), `first_line` (task/text.rs, task/chat_host.rs), `clip` x4, `one_line` x5, clocks | `rg 'fn <name>'`, `diff` | one `fs_util::unix_ms` and `task::now_unix_ms` for the clock and mtime conversions (4 copies of the mtime one, `secret::now_ms`, web and media `now_unix`, the web tap trace); one `age` (home.rs now uses `task_chat::age`). Kept apart on purpose: the two `first_line` and the four `clip`/five `one_line` differ in cap, trim or line rule, and a stored reason is compared to `text::first_line`, so merging would change a stored value. |
| F6 | `pub` items nothing outside their file uses | identifier-count script; clippy `-W dead_code` is silent while they are `pub` | 49 items only their own file uses are private. 85 more are in a public signature or used by an integration test, so they stay `pub` (rustc `private_interfaces` and E0603 named them). In the `wsx` binary `pub` means nothing, and `dead_code` already runs there. No item turned out dead. |
| F7 | JS: 5 unused names, unused export `threadHash`; CSS `.more-note*` | `tsc --noUnusedLocals --noUnusedParameters`; export and class scripts | removed the 5 names, `threadHash`, and `.more-note*`; `tsconfig.json` has `noUnusedLocals` and `noUnusedParameters`, so `typecheck.rs` guards it |
| F8 | duplicate crate versions (`base64`, `thiserror`, `unicode-width`, `rustix`, `hashbrown`) | `cargo tree -d` | nothing to do: every duplicate version is pulled by a third party (`ureq`, `ratatui`, the vendored `portable-pty`, `p256`, `toml`, `tokio-macros`, `rquickjs`) |
| F9 | files over 3,000 lines with several concerns: `task/host.rs`, `wsx-web/src/tasks.rs`, `http.rs`, `task_chat.rs` | `wc -l`, outline | tried and reverted: moving the check run out of `task/host.rs` and the push watcher out of `wsx-web/src/tasks.rs` made each pair bigger than the file (5277 against 5263, 3034 against 3024: module headers and `pub(super)` items). Owner: no split that grows the file. `http.rs` and `task_chat.rs` not split. |
| F10 | 780 unit tests against 237 in `crates/*/tests` | `rg -c '#\[test\]'` | not done: no tool here shows which unit test an integration test also reaches (`cargo llvm-cov` is absent), and the ones I read (`cli/tests.rs`: the CLI's argument contract) prove a contract of their own; none deleted |

Config keys: every `pub` field in `wsx-core/src/config/{global,project,reminder,workflow}.rs` is read by code
outside its file (`rg -w <name>` over non-test sources: for example `animation_ms` and the other `*_ms` in
`wsx/src/refresh.rs`, `budget_usd_per_day` in `task/agent.rs`), so none is deleted. The legacy v1 `tabs` migration and
`auto_collapse_after_hours` are a user-file compatibility path, kept.

Duplicate crate versions (`cargo tree -d`): all pulled by third parties; nothing of ours to bump.

Left alone with the reason: `ghostty/bindings.rs` (generated, 656 unused constants); `web-solid.md`,
`model-levels.md`, `client-plugins.md` (plans the owner has not decided).

## Measuring

The sandbox cannot time the tests: sockets and PTYs fail there and each failure waits about 34 s (1020 tests,
946 passed, 74 failed, 12m06s). Test wall time comes from `wsx task check-run 4`. The terminal path is
measured by `scripts/bench-terminal.sh` (`docs/design/hot-paths/README.md`) and is not changed here.

## Before and after

Before is `f3491ab9` (the plan's start), after is this branch. Release builds ran one after the other on the same
machine with a fresh target dir each (`cargo build --release -p wsx -p wsx-daemon`).

| Measure | Before | After |
|---|---|---|
| wsx-core/src lines | 51,895 | 51,897 |
| wsx/src | 66,066 | 66,058 |
| wsx-daemon/src | 18,395 | 18,389 |
| wsx-terminal/src | 9,952 | 9,952 |
| wsx-web/src | 14,097 | 14,092 |
| wsx-web/web | 11,191 | 11,185 |
| scripts | 7,561 | 6,373 |
| docs/design on disk | 52 MB | 12 MB |
| Cargo.lock packages | 252 | 252 |
| `wsx` release binary | 31,103,696 B | 31,109,584 B |
| `wsxd` release binary | 9,567,664 B | 9,589,872 B |
| clean release build | 107 s | 95 s (a machine's noise: the code is the same size) |
| tests | 1020 tests, 79 binaries (the sandbox cannot time them) | 1020 tests, 79 binaries, 1020 passed, 2 skipped, 110.9 s (`wsx task check-run 4` on the host, nextest Summary); doctests: 0 tests, none failed |
| terminal bench | not run, on purpose | no commit touches the terminal path (`wsx-terminal`, `wsxd` streams), so a rerun would only measure noise |

The Rust code is within 10 lines per crate of where it started: the clock, mtime and `age` copies went, nothing
else in Rust was dead. The repo got leaner in `docs/design` (-40 MB, -448 files) and in scripts (-1,188 lines).
Not done: deleting unit tests (no tool shows an integration test covers the same code, and "if in doubt, keep"), and
the splits of `http.rs` and `task_chat.rs`.
