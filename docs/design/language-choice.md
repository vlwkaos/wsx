# A language for wsx after Rust (finding, 2026-12-17)

**Keep Rust if the build-cost task (a separate task) gets its numbers down; if it does not, Go is
the language to move to; Goose is not ready.** Every number is from this Mac
(`language-choice/measure.py`): the same cron module with its checks, repeated to the size named.
"wsx's size" is that sample at 880 copies, 184k to 200k lines by language (wsx is 183k).

| | **Goose** v2026.6 | **Go** 1.27.5 | **Rust today** 1.96.1 |
|---|---|---|---|
| memory safety | Compile time, no GC: references and slices checked, no heap, threads share no memory. Bounds trap at run time. C calls unchecked | By a garbage collector. A data race is not refused at compile time (`-race` finds only the ones a test runs) and a nil pointer is a run-time panic. Not the "compile time, no GC" level | Compile time, no GC, data races included. 583 lines under `crates/*/src` mention `unsafe` |
| AI era | No training data; this worker's 336 lines passed `goose check` first time, its four failed builds were all at the C boundary. The checker stops at the first error | 227 lines built and passed first time, `gofmt` and `go vet` clean | What agents write here today |
| fast | Least CPU as a `--debug` build, which the rows below show; its release build takes more than Rust (24.9 against 21.1 CPU s at 50k lines). One 3.3 GB compiler process, no incremental build | By far the shortest loop, and from 50k lines up the least RAM in any one process; a clean build pays 13 to 17 CPU s for the standard library once per cache | Slower loop after an edit than Go and Goose `--debug`, and the slowest clean build at wsx's size; below that Go's clean build is the slower one |
| reliable | 3.5 months old, one author wrote 1164 of the 1292 commits of its top 8, open checker bugs (#588, #537) | In use since 2012, Google's team, a compatibility promise (not tried here) | Mature |
| 1. build folder of one copy, wsx's size | 89 MB | 156 MB, about 71 MB of it the standard library | 172 MB. **wsx itself: 4.7 GB** (this copy's `target/` as it stands) |
| 2. loop after one added function, 50k lines, CPU s (wall) | 5.0 (5.3) | **1.1 (0.45)** | 16.4 (6.3) |
| 3. clean build + checks, wsx's size: CPU s, peak RAM of the largest process | **17.8**, 3,286 MB | 42.2, **296 MB** | 72.6, 1,635 MB. **wsx itself: 300 CPU s** (programs and test programs built, tests not run) |
| 4. four copies built at once, 50k lines, CPU s (wall) | **23 (7.2)** | 106 (32.4): each copy compiles the standard library | 83 (14.6) |
| a second copy on a cache the copies share, wsx's size | no cache | **0.8 CPU s and no new disk** with `-trimpath` (25.5 CPU s without) | None in use. sccache was measured at 272 against 300 CPU s and not wired in (`docs/design/sccache/README.md`) |
| wsx's needs | None in its library: process, socket, PTY, HTTP and terminal UI are all C behind `extern fn` (101 lines of C for a process and a socket) | Standard library or long-used packages for most; `posix_spawn` with disclaim, the peer audit token and libghostty-vt need cgo (not tried here) | Met |
| verdict | 3. Pilot only | 2. The one to move to | 1. Keep, if its build cost is fixed |

## Recommendation

**Rust's cost in wsx is mostly not the language.** The Rust sample of wsx's size, with one
dependency, builds and runs its checks in 73 CPU s and leaves 172 MB. wsx takes 300 CPU s to
build its programs and test programs (`docs/design/sccache/README.md`, tests not run), and this
copy's `target/` holds 4.7 GB after its builds. What wsx has and the sample has not: 257 locked
packages, debug info and many statically linked test programs (1.65 GB of the 3.7 GB in
`target/debug/deps` is executables). No run here splits the 300 CPU s or the 4.7 GB by these
causes: that is the build-cost task's subject. A Go wsx would bring packages and test programs
of its own.

What no Rust fix reaches, and Go has: the loop after an edit (1.1 against 16.4 CPU s at 50k lines)
and a second task copy that costs 0.8 CPU s when copies share one cache. What Go gives up: memory
safety at compile time without a GC (the owner's requirement 8542) and compile-time refusal of
data races, in a daemon that holds the owner's terminals across threads.

Goose is the only one that is low level, checked at compile time and cheapest to build, but it has
no API for anything wsx does with the system and one author. wsxd cannot stand on it yet.

## First step and the experiment that decides

1. **The build-cost task reports wsx's two numbers after its fixes.** Proposed bar, the owner's to
   set: a copy's `target/` under 1 GB, and its programs and test programs built in under
   100 CPU s (today 4.7 GB and 300). Met: keep Rust, no pilot. The sample's floor is 172 MB and
   73 CPU s.
2. **Missed: a Go pilot, outside wsxd.** Port `crates/wsx-core/src/routine/` (893 lines; `cron.rs`
   is done here) plus a client of wsxd's socket (the hello and one request) as a separate program.
   Migration is by process over the existing wire protocol, one program at a time; Rust and Go in
   one binary would put both build costs in every copy.

| measured in the Go pilot | Go is refused when |
|---|---|
| libghostty-vt linked through cgo and one PTY opened: `measure.py` numbers with cgo in the build | the loop after one edit is over 5 s wall or the shared cache no longer serves a second copy |
| a listening socket and a PTY passed to a second process (live handoff), the peer audit token, `posix_spawn` with disclaim | one of them cannot be done |
| ten wrong programs of wsxd's bug kinds (two threads on one table, a view kept over a shrink, use after close, an index out of range) | one is neither refused, trapped, nor found by `go test -race` |
| the same output as Rust on the owner's routine store | output differs |

Cost: about three worker tasks, roughly $30 at the ledger's 14-day price per turn (estimate). The
cost of the whole port is not estimated: the pilot gives dollars per 1,000 lines.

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
33 from other tasks' builds, so compare CPU, not wall. Each copy has its own cache.

| about 50k lines | CPU s (wall) | build folder | peak RAM, largest process | after one added function, CPU s (wall) | four copies at once, CPU s (wall) |
|---|---:|---:|---:|---:|---:|
| Rust 1.96.1 | 21.1 (8.8) | 53 MB | 577 MB | 16.4 (6.3) | 83 (14.6) |
| Go 1.27.5 | 25.4 (8.7) | 94 MB | 269 MB | 1.1 (0.45) | 106 (32.4) |
| Goose `--debug` | 5.6 (6.2) | 25 MB | 939 MB | 5.0 (5.3) | 23 (7.2) |
| Goose release | 24.9 (25.8) | 16 MB | 1,087 MB | 23.7 (24.0) | 115 (31.1) |
| Swift 6 | 90.3 (28.5) | 138 MB | 1,073 MB | 3.3 (3.3) | 391 (62.6) |

| about 5k lines | CPU s (wall) | build folder | peak RAM | after one edit, CPU s | four at once, CPU s |
|---|---:|---:|---:|---:|---:|
| Rust | 3.4 (4.3) | 14 MB | 167 MB | 2.6 | 15 |
| Go | 17.4 (4.1) | 73 MB | 294 MB | 0.8 | 71 |
| Goose `--debug` | 1.1 (1.6) | 3.4 MB | 130 MB | 0.8 | 5 |
| Swift 6 | 30.7 (25.9) | 45 MB | 1,065 MB | 1.4 | 126 |

| wsx's size, clean build only | lines | CPU s (wall) | build folder | peak RAM |
|---|---:|---:|---:|---:|
| Rust | 198,015 | 72.6 (23.0) | 172 MB | 1,635 MB |
| Go | 199,763 | 42.2 (21.6) | 156 MB | 296 MB |
| Goose `--debug` | 183,940 | 17.8 (18.4) | 89 MB | 3,286 MB |

One copy of Go's sample (227 lines of Go) costs 17.4 CPU s (13.3 in a later run) and 71 MB,
almost all of it the standard library, compiled into the cache once: 24 copies cost 17.4 CPU s
and 73 MB. On one cache for two copies at wsx's size, the second copy at another path took
25.5 CPU s and 85 MB more, and with `-trimpath` 0.8 CPU s and nothing more: its packages and its
test results came from the cache.

**Tokens.** `scripts/token-waste/measure.py roles --days 14` (from commit f722bb76): of $99.68 a
day, worker build steps are $20.44 (20.5%) and turns woken by a check result (`check_run`,
`check_retry`) $1.09 (1.1%). A language can change at most the first and directly the second;
everything outside worker build steps (plan, review, the lead's turns) is the other 79.5%.

## Looked at and dropped

Go fails the no-GC requirement (8542) like the last row here; it is in the first table because
the owner asked to weigh it (8608).

| language | why |
|---|---|
| Swift 6 (6.2.3) | Safe at compile time (reference counts) and mature, but worse than Rust on disk, CPU, RAM and parallel builds (tables above) |
| Blood | No compiler released: the repo is README, LICENSE and SECURITY (2 commits, created 2026-12-12) |
| Ada/SPARK | By judgment, not a trial: a separate proof step, little agent training data, no toolchain here |
| Hylo, Vale, Rue, Austral, Jule, Milo, Ferret, CobaltC | Pre-1.0, no standard library for processes, sockets or HTTP (one web search, their own pages) |
| Mojo | A closed compiler aimed at Python and GPUs |
| Zig, Odin, C3, Nim (ARC), pomarlang, Hare, C23 | Debug traps and bounds checks only. pomarlang's page: "you _can_ still hit a bad dereference or a double-free" |
| TypeScript/Bun, Gleam, Kotlin/Native, OCaml | A GC or VM and higher level than Go |

## How it was measured

- `measure.py <rust|go|goose|goose-debug|swift> <copies>`: the cron module with its checks,
  repeated under different names (24 copies about 5k lines, 240 about 50k, 880 about wsx's size),
  built from an empty folder under `/usr/bin/time -l`. The 880 run is one clean build only.
  The figures of "The Goose trial" are from running the sources in `language-choice/goose/`.
- Rust builds with wsx's own dev profile and `cargo test`; Go with `go test ./...`, 24 copies to
  a package, pure Go (the clock is the `time` package), its cache and home inside the tree; Swift
  with `swift build` in the Swift 6 language mode; Goose with `goose build` (clang 17).
- The Go toolchain is the go.dev archive for darwin-arm64, checksum verified, unpacked under
  `.work/lang/go-dl`. The shared-cache run is `gen_go` twice at 880 copies with one `GOCACHE`.
- Peak RAM is the largest single process (`/usr/bin/time -l`). Go compiles several packages at
  once, so its total is higher than its 296 MB; the total was not measured.
- The sample is one small module repeated, without wsx's generics, macros or packages: it shows
  each compiler's floor, not what a port of wsx would cost.
- Not tried: any of wsx's needs in Go (packages named from knowledge), cgo's build cost, Swift
  and the rest against the needs, Goose's PTY, fd passing, Seatbelt and `posix_spawn` disclaim.
