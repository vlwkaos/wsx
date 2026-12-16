# Hot paths: where wsx spends CPU

Owner's rule (wsx 7841, 7855): the model (architecture, data structures, contracts) stays the
readable part; where wsx is CPU-bound, the internals may be shaped for the hardware, behind the same
types and functions. wsx is CPU-bound on the terminal path only: PTY read, `libghostty-vt` parse,
wsxd streams, the clients. The chat and task reads (disk, git, wsxd) are I/O-bound, not CPU-bound:
`../io-layers.md` measures them.

Every change here was kept or dropped by one benchmark, `scripts/bench-terminal.sh`, on one machine.

## The benchmark

```bash
scripts/bench-terminal.sh baseline     # build release, keep it as the baseline
scripts/bench-terminal.sh --runs 5     # build release, run new against the baseline, interleaved
scripts/bench-terminal.sh --cases throughput --variants raw --profile out/   # + `sample` reports
```

A cell starts a fresh wsxd of one build under `.work/bench`, runs one case and reads **CPU time**
(user + system) of wsxd and of `wsx web serve` from the kernel. Wall time is printed and never
compared: the Mac's load varies. Runs alternate between the builds, so a before and an after see the
same minutes. A cell shows median (min–max) of at least 3 runs; the tables below use 5.

| Case | What runs |
|---|---|
| `throughput` | one pane `cat`s a 200 MB seeded file (plain text, 256-colour and truecolour SGR, cursor moves, wide and box characters) |
| `many` | 8 panes `cat` 25 MB each at once |
| `idle` | 20 s with one idle pane and nothing happening |

| Variant | Attached while it runs |
|---|---|
| `none` | no client |
| `raw` | a raw-stream client (what the web terminal gets), reading and discarding |
| `frame` | a frame-stream client (what the TUI gets), reading and discarding |
| `web` | `wsx web serve` running, no page open |

Tools in the task boundary: `ps` is refused, so CPU comes from `proc_pidinfo` (libproc, via ctypes;
Apple Silicon ticks converted with `mach_timebase_info`). Its `syscalls` counters read 0 on this
macOS; context switches (`csw`) work and count wakeups. `sample <pid>` works and is the profiler
(`--profile`); it counts blocked threads too, so read only its runnable frames. `xctrace` exists and
was not needed; `dtrace` needs root; there is no `perf`.

Machine for every number below: Apple M4, 10 cores, release build, macOS 26.

## Where the CPU goes

CPU seconds for 200 MB through one pane, before any change (median of 5):

| Cost | wsxd CPU s | + `wsx web serve` CPU s | What the profile shows |
|---|---|---|---|
| parse only, no client (`none`) | 2.28 | – | `libghostty-vt`: `printSliceFill`, `vt_write`, `clonePartialRowFrom`, the style set lookups. `read(2)` of the PTY is about a quarter of that. This is the floor: a PTY read returns about 4 KiB (270 wakeups per MB) |
| raw-stream client | 3.42 | – | +1.14 s: `itoa` and serde writing each byte as a JSON number (the wire line is about 2.5× the output), then `sendto` |
| frame-stream client | 3.01 | – | +0.73 s: render state and JSON of full 40×120 frames at the 4 ms cadence |
| `wsx web serve` running, no page | 4.23 | 1.87 | every PTY read woke the web events loop, which fetched a full snapshot and the exchanges each time; wsxd answered them |
| 8 panes at once (`many none`, 200 MB total) | 4.51 | – | the same parse, 2× the CPU per MB of one pane; `read(2)` doubles its share and threads wait on locks. Not fixed: see below |
| idle, nothing attached | 2.3 ms per s (0.2% of a core) | 0.35 ms per s | about 59 wakeups per s: the accept loop (10/s), the scanners (150 ms, 100 ms), timers. Not a cost |

The `wsx web serve` load reported at about 1.2 cores is therefore not idle cost. It is output cost:
any pane that prints makes the web server fetch a snapshot per PTY read.

## Changes

| # | Change | Where | Case it is measured on | Before | After | Gain | Kept |
|---|---|---|---|---|---|---|---|
| 1 | The PTY reader announces output (`notify`: daemon state lock, revision, `notify_all`) at most every 4 ms; the last read of a burst is announced when the reader would block | `wsx-terminal` `spawn_reader_fd`, `NOTIFY_GAP` | `throughput web`, wsxd + web serve | 6.09 s | 2.75 s | **-55%** (web serve 1.87 → 0.24 s, wsxd 4.23 → 2.50 s) | yes |
| 2 | Raw output lines come from a digit table and one copy per byte, not serde's generic sequence; same bytes | `wsx-daemon` `stream.rs` `encode_output_line` | `throughput raw`, wsxd | 3.42 s | 2.89 s with #1 (3.22 → 2.78 s on top of #1 alone) | **-15%** with #1, -14% of #1's result | yes |

Side effects of #1 on the other cells (same runs): `throughput frame` 3.01 → 2.46 s (-18%);
`many web` web serve 0.82 → 0.61 s (-26%), wsxd -3%; `many raw` and `many frame` -2% to -3%;
`throughput none`, `many none` and `idle` unchanged (2.28 → 2.29 s, 4.51 → 4.54 s).

Why #1 is safe: the first read after a quiet gap announces at once, so a keystroke's echo is not
delayed; bursts wait at most 4 ms, the frame stream's own `PRESENTATION_CADENCE`. The announce also
runs before the reader pauses for a handoff and when the reader ends, so the terminal contracts
(`terminal-exit-ordering.md`, `terminal-synchronized-output.md`, `terminal-raw-stream.md`) see the
same output in the same order.

Why #2 is safe: the model (`TerminalRawServerMessage`) and the wire line are unchanged; a test
(`raw_output_line_is_the_line_serde_writes`) compares the encoder with serde for all 256 byte values.

## Final table

Same benchmark, same machine, same minutes (runs alternate base, new). CPU seconds, median of 5
(min–max). `base` is `9066cf5e`, `new` is this branch.

| Case | Variant | base wsxd | new wsxd | base web serve | new web serve | Change (wsxd + web serve) |
|---|---|---|---|---|---|---|
| throughput 200 MB | none | 2.28 (2.25–2.33) | 2.29 (2.28–2.31) | – | – | 0% |
| throughput 200 MB | raw | 3.42 (3.38–3.44) | 2.89 (2.86–2.93) | – | – | -15% |
| throughput 200 MB | frame | 3.01 (2.96–3.07) | 2.46 (2.44–2.52) | – | – | -18% |
| throughput 200 MB | web | 4.23 (4.12–4.28) | 2.50 (2.39–2.51) | 1.87 (1.82–1.91) | 0.24 (0.20–0.26) | **-55%** |
| 8 panes × 25 MB | none | 4.51 (4.40–4.73) | 4.54 (4.42–4.69) | – | – | +1% (noise) |
| 8 panes × 25 MB | raw | 4.89 (4.86–5.11) | 4.79 (4.70–4.90) | – | – | -2% |
| 8 panes × 25 MB | frame | 4.96 (4.81–5.11) | 4.82 (4.73–4.87) | – | – | -3% |
| 8 panes × 25 MB | web | 5.08 (5.04–5.24) | 4.91 (4.83–5.05) | 0.82 (0.81–0.91) | 0.61 (0.59–0.64) | -6% |

| Idle (ms CPU per s, wakeups per s) | base wsxd | new wsxd | base web serve | new web serve |
|---|---|---|---|---|
| none | 2.26 ms, 59 | 2.17 ms, 60 | – | – |
| raw stream attached | 2.12 ms, 59 | 2.32 ms, 61 | – | – |
| frame stream attached | 2.09 ms, 59 | 2.23 ms, 61 | – | – |
| web serve running | 2.46 ms, 65 | 2.31 ms, 62 | 0.35 ms, 2.9 | 0.32 ms, 3.0 |

Nothing at idle changed beyond the run-to-run spread, and none of it is worth a change: 0.2% of one
core.

## Measured and not built

| Idea | Why not |
|---|---|
| Fewer syscalls per PTY read (read before poll, larger buffer, batch the ingest) | The kernel hands about 4 KiB per `read`, whatever the buffer; `read(2)` is about a quarter of the parse. A bigger buffer or a read-first loop saves no syscalls, and `terminal.write` already runs the SIMD UTF-8 path. No gain to measure |
| A cheaper frame (`symbol.clone()`, FFI per cell) | The frame client costs +0.73 s per 200 MB, mostly inside libghostty's render state; wsx's own cell frames show 7–11 samples next to hundreds. Below the 15% bar |
| Throttling the web events loop on terminal-only events | #1 already took web serve from 1.87 s to 0.24 s; what is left is its idle cost |
| Idle wakeups: accept loop, scanners, 250 ms stream waits | 59 wakeups per s cost 2.3 ms per s. A change would cut wakeups, not CPU you can see; the scanners are owned by orchestration |
| Why 8 panes cost 2× per MB | More `read(2)` share and lock waits show in the profile; it is parse work in `libghostty-vt`, which is vendored. Open |
| A byte-string wire format for raw output (the line is about 2.5× the output) | It is a protocol change. `sendto` was 11% of the raw stream's runnable samples in the baseline profile; the owner decides if that is worth a protocol bump |
