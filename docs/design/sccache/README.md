# sccache for task builds (task 655)

**Result: not clearly faster, so nothing is wired in.** A second copy at another path built
9% less CPU and no faster in wall time than a build with no cache. The layer was built and
works; it is kept on the tag `sccache-layer-t655` and not on main.

## Measurement

sccache 0.21.0, this repository at `c6d4b9be`, 10 cores. Each run builds a fresh copy (`git archive`,
no `target/`) with `CARGO_INCREMENTAL=0`: `cargo build -p wsx -p wsx-daemon` then
`cargo nextest run --workspace --locked --no-run`, under `/usr/bin/time -l`. The sccache server
runs rustc, so the client's `time` misses most of the work: the server was run under `time -l`
too and its CPU added (the first cold and warm runs of the series did not, and are not used for
CPU). Host load is the 1-minute average at the start and end of the run; it was never under 10 at
the end, because other tasks build at the same time. CPU time is what compares across loads.

| run | copy path | load | wall | CPU (client + server) | hits |
|---|---|---|---|---|---|
| plain | A | 9.1 → 38.6 | 200 s | 326 s | |
| plain, repeated | G | 9.6 → 15.5 | **103 s** | **300 s** | |
| sccache, cold cache | B | 8.7 → 43.8 | 184 s | 197 + 146 = 343 s (+5% on 326) | 0 of 224 |
| sccache, warm, another path | F | 8.2 → 23.6 | 119 s | 190 + 94 = 284 s | 158 of 224 (70.5%) |
| sccache, warm, another path, repeated | H | 9.2 → 14.0 | **110 s** | **179 + 93 = 272 s (−9% on 300)** | 158 of 224 (70.5%) |
| sccache, warm, the same path as the cold run | E | 9.0 → 9.1 | 91 s | 164 + 12 = 176 s | 223 of 224 (99.6%) |

Bar set before measuring: the warm run at another path at least 30% faster in wall time and CPU,
and the cold run at most 15% slower. The wall times of the first plain run and the cold run are
inflated by other tasks' load; the repeated pair (103 s against 110 s, 300 s against 272 s) is the
fair one, and it misses the bar on both.

## Why the hit rate does not turn into time

The 66 misses at another path are the workspace crates and everything that depends on them: cargo's
`-C metadata` hash for a path dependency includes its path, so each copy's own crates are new to the
cache. They are most of the compile time. The 158 hits are registry crates, which a copy cloned from
a warm main `target/` already has (docs/tasks.md "Working copy"). A cloned copy with one file touched
recompiled the same 5 crates with the wrapper as without it, so the wrapper does not invalidate a
warm `target/`; it had nothing to add either.

The same path is where it helps: a build folder dropped under low disk and rebuilt in the same
copy, or the main checkout, hits 99.6% and takes 41% less CPU. That is one copy's own rebuild, not
what the task asked (a second copy). It is the one case the layer would help, if the owner wants it for that.

## Layer, if it is wanted later

The finished layer is the commit tagged `sccache-layer-t655` (it changes only the layer's own
files; it has not had the full checks, only clippy and the hand checks below). To use it, cherry-pick that
commit, run the full checks and restart wsxd. Its contract:

- One `sccache` server per machine, owned by wsxd: started in its own session when wsxd starts,
  looked at every 20 s and started again when it died, stopped only by the wsxd that started it and
  not on a live handoff. Port 4339 (wsx's own, so the owner's own `sccache` is left alone), cache
  folder `~/Library/Caches/wsx/sccache`, capped at 10G. Only the default wsx home has it.
- wsxd exports `RUSTC_WRAPPER`, `SCCACHE_SERVER_PORT`, `SCCACHE_DIR` and the CMake launcher
  variables on its own environment, so every session, host, check, deploy and worker inherits them;
  `AGENT_ENV` and Pi's list carry the names. Each copy keeps its own `target/`.
- Opt-out: `RUSTC_WRAPPER=""` (a project's `tasks.env`, or wsxd's environment for the owner); a
  value already set is never overridden. No `sccache` installed: the layer is off and changes nothing.
- A build must not fail because of it: a program other than sccache holding port 4339 makes every
  build fail (`sccache` exit 2), so the layer stays off then and `wsx daemon status` says so; a
  server that is down is started by the client itself and the build passes.
- `wsx daemon status` ends with a `Build cache:` line. `boundary.rs` needs no change: the server is
  outside the boundary and strict mode already allows localhost. Its rustc runs outside the
  boundary, as a check-run's commands do; this could not be tried inside the boundary here
  (`sandbox-exec` does not nest).

Checked by hand: the server comes up, survives a handoff-style stop and stops on a final one; an
empty `RUSTC_WRAPPER` turns it off (cargo then runs plain rustc); a held port keeps it off.
