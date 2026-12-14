# Lean 0.44: what the cleanup before the release found, did and measured

Owner (wsx 8014): inspect what was built since v0.43.0 (1266 commits), clean up unused internals, make the
repo leaner. Internals only: no screen changes. This file is the plan and the record; the table at the end
holds the before and after.

## Findings and what was done

| # | Finding | Proof (tool) | Done |
|---|---|---|---|
| F1 | `docs/design` held 52 MB: 533 PNGs and 65 capture scripts of designs already built | `git ls-files docs/design \| xargs du -k` | pictures and capture scripts of the 19 designs untouched since 12-11 removed (`git show v0.43.0:<path>` has them); their READMEs lose the picture rows and say so; the 12-12 and later designs keep theirs until they settle |
| F2 | stale designs: `deep-audit-2026-12.md` (its steps were executed), `optimistic-landing.md` (replaced by the land follow-up design in `docs/tasks.md`) | no inbound reference | deleted |
| F3 | scripts nothing runs: `eval-desk.py`, `replay-landing.py` | `rg --hidden -F <name>` found no caller | deleted. `test-release-rerun.sh` is a contract scenario for `release.sh`, kept. |
| F4 | unused Cargo deps in `crates/wsx`: `glob`, `toml` | `RUSTFLAGS=-W unused_crate_dependencies cargo check --workspace --all-targets`; `rg 'glob::\|toml::' crates/wsx` | see the commit log |
| F5 | duplicate helpers: `age` (task_chat.rs, ui/home.rs), `first_line` (task/text.rs, task/chat_host.rs), `clip` x4, `one_line` x5, clocks | `rg 'fn <name>'`, `diff` | see the commit log |
| F6 | `pub` items nothing outside their file uses | identifier-count script; clippy `-W dead_code` is silent while they are `pub` | see the commit log |
| F7 | JS: 5 unused names, unused export `threadHash`; CSS `.more-note*` | `tsc --noUnusedLocals --noUnusedParameters`; export and class scripts | see the commit log |
| F8 | duplicate crate versions (`base64`, `thiserror`, `unicode-width`, `rustix`, `hashbrown`) | `cargo tree -d` | see the commit log |
| F9 | files over 3,000 lines with several concerns: `task/host.rs`, `wsx-web/src/tasks.rs`, `http.rs`, `task_chat.rs` | `wc -l`, outline | see the commit log |
| F10 | 780 unit tests against 237 in `crates/*/tests` | `rg -c '#\[test\]'` | see the commit log |

Left alone with the reason: `ghostty/bindings.rs` (generated, 656 unused constants); `web-solid.md`,
`model-levels.md`, `client-plugins.md` (plans the owner has not decided).

## Measuring

The sandbox cannot time the tests: sockets and PTYs fail there and each failure waits about 34 s (1020 tests,
946 passed, 74 failed, 12m06s). Test wall time comes from `wsx task check-run 4`. The terminal path is
measured by `scripts/bench-terminal.sh` (`docs/design/hot-paths/README.md`) and is not changed here.

## Lines at v0.43.0+1266 commits (before)

| Area | Lines |
|---|---|
| wsx-core/src | 51,895 |
| wsx/src | 66,066 |
| wsx-daemon/src | 18,395 |
| wsx-terminal/src | 9,952 |
| wsx-web/src | 14,097 |
| wsx-web/web | 11,191 |
| scripts | 7,561 |
| docs/design on disk | 52 MB |
| Cargo.lock packages | 252 |
