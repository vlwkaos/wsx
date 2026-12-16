# A language for wsx after Rust (finding, 2026-12-16)

**No language other than Rust or Go meets all of it today: Rust's compile-time memory safety, the
four build numbers, wsx's needs and a compiler one can rely on.** Goose comes closest and is worth
one bounded pilot outside wsxd. Every number below is from this Mac (`language-choice/measure.py`).

| rank | language | memory safety without a GC (hard requirement) | AI era | fast | reliable | four build numbers against the Rust sample (184k lines) | verdict |
|---|---|---|---|---|---|---|---|
| 1 | **Goose** v2026.6 | Compile time for references and slices, no heap, threads share no memory; bounds are a runtime trap kept in release. C calls are unchecked | This worker had no training data on it and wrote 336 lines that passed `goose check` first time; its four failed builds were all at the C boundary. The checker stops at the first error | CPU 25% of Rust's, disk 52%, but one 3.3 GB compiler process and no incremental build | 3.5 months old, one author wrote 1164 of the 1292 commits of its top 8, open checker bugs (#588, #537) | CPU 17.8 s (Rust 72.6), folder 89 MB (172), peak RAM 3,286 MB (1,635) | Closest. Pilot only |
| 2 | **Swift 6** (6.2.3) | Compile time, data races included; memory by reference counts | Well known to agents; the port passed first time | Worse than Rust on disk, CPU, RAM and parallel builds at 50k lines; better only after a small edit | Mature, Apple | CPU 90 s (Rust 21), folder 138 MB (53), four at once 391 CPU s (83) at 50k lines | Safe and mature, fails the build numbers |
| 3 | **Blood** | Claimed: no `unsafe`, no GC, bounds proved | cannot be judged | cannot be judged | No compiler released: the repo is a README (2 commits, created 2026-12-12) | not measurable | Look again when the compiler ships |
| – | Ada/SPARK | SPARK proves it in a separate proof step | | | Mature | not measured, no toolchain here | Dropped by judgment, not by a trial: proof time and little agent training data |
| – | Hylo, Vale, Rue, Austral, Jule, Milo, Ferret, CobaltC | Claimed at compile time | | | Pre-1.0, no standard library for processes, sockets or HTTP | not measured | Dropped: maturity |
| – | Mojo | Ownership, but a closed compiler aimed at Python and GPUs | | | | not measured | Dropped: needs |
| – | Zig, Odin, C3, Nim (ARC), pomarlang, Hare, C23 | Debug traps and bounds checks only. pomarlang's page: "you _can_ still hit a bad dereference or a double-free". Hare has no Homebrew formula and no official macOS port | | | | not measured | Dropped: the safety requirement (8542) |
| – | TypeScript/Bun, Gleam, Kotlin/Native, OCaml | Safe by a GC or VM | | | | not measured | Dropped: low level (8523) |

## Recommendation

Do not move wsx yet. Goose is the only candidate that is low level, has a compiler that runs here
and checks memory at compile time, and it cut build CPU to a quarter. What it gives up:

- **A compiler to rely on.** Created 2026-08-30, six releases, one main author, by its own README
  "new". Two open issues say the lifetime checker judges wrongly. wsxd holds the owner's terminals.
- **Everything wsx does with the system.** No process, socket, PTY, HTTP or terminal UI API. Each is
  C behind `extern fn`, and Goose's docs say of that C: "a wrong pointer or length is the same kind
  of error as in C, and it is not caught." wsx's Rust has 583 lines that mention `unsafe` today;
  a Goose wsx would move that part, and more, into unchecked C.
- **Parallel builds.** A program compiles as one C file in one clang process: 3.3 GB at wsx's size,
  so four builds at once need about 13 GB of this Mac's 24.

## First step and the experiment that decides

Port `crates/wsx-core/src/routine/` (893 lines; `cron.rs` is done here) plus a read-only client of
wsxd's socket (the hello and one request) to Goose as a separate program. Nothing ships and wsxd
is untouched: the process boundary over the existing wire protocol is the only workable route,
since a Goose `export fn` is not thread-safe and an abort in Goose ends its host (#548).

| measured | stop when |
|---|---|
| lines of C shim against lines of Goose | C is over 15% of the port |
| ten wrong programs of wsxd's bug kinds (a view kept over a shrink, a stale pool slot, a reference through a queue, an index out of range) | one memory error is neither refused nor trapped |
| the same output as Rust on the owner's routine store, and 24 h of polling with flat memory | output differs or memory grows |
| `measure.py` numbers of the port | CPU or disk above half of Rust's for the same code |

Cost: about three worker tasks, roughly $30 at the ledger's 14-day price per turn (estimate).

## The Goose trial

Sources: `language-choice/goose/`. Compiler: the v2026.6 macOS arm64 archive, checksum verified.

| tried | result |
|---|---|
| `cron.rs` with 16 checks (`cron.goose`, 148 lines) | passes, built with clang |
| read a JSON file, run `git --version` and read its output, answer over a Unix socket from a second thread (`daemon_piece.goose`) | works; process and socket are 101 lines of C (`wsx_os.h`) |
| a session table opened and closed 2 and 20 million times, 64 left open | peak memory 7.0 MB both times |
| a reference kept across a `pop` | refused at compile time |
| an index out of range | runtime abort naming the line, in release builds too |
| `goose run` (no build step) | fails for code that includes C using libc: no macOS headers, `localtime_r` unresolved |
| a namespaced struct passed to C | its C name has a generated suffix (`cron_LocalTime_g4`), so the shim passes scalars and bytes only |
| a session with a title of any length in a dictionary | not possible: values are fixed-size, the title is 48 inline bytes |

What Goose's checks cover of what Rust's borrow checker covers for wsxd:

| Rust today | Goose |
|---|---|
| dangling reference, use after free | compile time; there is no heap and no free. A pool slot used after it is handed back reads its next owner's value (docs) |
| data races | threads share no memory; values cross typed queues and must hold no references |
| bounds | runtime abort; in a worker started with `thread_spawn_contained` only that worker ends |
| integer overflow and narrowing | only with `--debug` |
| the system boundary (`unsafe` blocks, audited crates) | C, unchecked |

## The four numbers

Clean build plus the checks, CPU seconds (wall seconds), then the other three. Host load was 8 to
33 from other tasks' builds, so compare CPU, not wall.

| about 50k lines | CPU s (wall) | build folder | peak RAM, largest process | after one added function, CPU s (wall) | four copies at once, CPU s (wall) |
|---|---:|---:|---:|---:|---:|
| Rust 1.96.1, reference | 21.1 (8.8) | 53 MB | 577 MB | 16.4 (6.3) | 83 (14.6) |
| Goose `--debug` | 5.6 (6.2) | 25 MB | 939 MB | 5.0 (5.3) | 23 (7.2) |
| Goose release | 24.9 (25.8) | 16 MB | 1,087 MB | 23.7 (24.0) | 115 (31.1) |
| Swift 6 | 90.3 (28.5) | 138 MB | 1,073 MB | 3.3 (3.3) | 391 (62.6) |

| about 5k lines | CPU s (wall) | build folder | peak RAM | after one edit, CPU s | four at once, CPU s |
|---|---:|---:|---:|---:|---:|
| Rust, reference | 3.4 (4.3) | 14 MB | 167 MB | 2.6 | 15 |
| Goose `--debug` | 1.1 (1.6) | 3.4 MB | 130 MB | 0.8 | 5 |
| Swift 6 | 30.7 (25.9) | 45 MB | 1,065 MB | 1.4 | 126 |

The bars set before measuring (folder at most 10% of Rust's, CPU and loop at most 25%) are met by
no candidate. Goose `--debug` reaches 27% of the CPU and 47% of the folder at 50k lines.

**What the reference shows about today's cost.** The same module repeated to wsx's size (198k
lines of Rust, one dependency) builds in 73 CPU s and leaves 172 MB. A plain build of wsx itself
takes 300 CPU s (`docs/design/sccache/README.md`) and this copy's `target/` is 4.7 GB, 27 times
the folder. The difference is
its 257 locked packages and its statically linked test programs (1.65 GB of the 3.7 GB in
`target/debug/deps` is executables). A port to any language removes that part only as far as it
drops those packages and test programs, and Goose has no packages to replace them with.

**Tokens.** `scripts/token-waste/measure.py roles --days 14` (from commit f722bb76): of $99.68 a
day, worker build steps are $20.44 (20.5%) and turns woken by a check result (`check_run`,
`check_retry`) $1.09 (1.1%). A language can change at most the first and directly the second;
plan, review and the lead's turns are the other 79.5%.

## How it was measured

- `measure.py <rust|goose|goose-debug|swift> <copies>`: the cron module with its checks, repeated
  under different names (24 copies about 5k lines, 240 about 50k, 880 about wsx's size), built
  from an empty folder under `/usr/bin/time -l`. The 880 run is one clean build only.
- Rust builds with wsx's own dev profile and `cargo test`; Swift with `swift build` in the Swift 6
  language mode; Goose with `goose build` (clang 17).
- Not measured: Swift, Ada and the rest against wsx's needs; Goose's PTY, fd passing, Seatbelt
  and `posix_spawn` disclaim (the same C route as the socket, untried).
- Blood: `github.com/anomalyco/blood` holds README, LICENSE and SECURITY; its site says "the
  compiler and docs arrive next week" and names no safety model beyond the claims above.
- The other new languages come from one web search and their own pages, not from a trial.
