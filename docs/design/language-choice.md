# A language for wsx after Rust (finding, 2026-12-17)

**Move to Zig, one program at a time, starting with the routine run supervisor. It costs wsx the
compile-time safety Rust gives: of ten wrong programs of wsxd's bug kinds, Zig refused none at
compile time, trapped 3 and found 1; 6 ran on unnoticed (Rust refuses 5 of them).** The owner decided wsx leaves Rust for
a lower-level language with fast builds, not tuned Rust and not Go; Goose is not ready. Every
number is from this Mac (`language-choice/measure.py`, output in `language-choice/zig/`): the same
cron module with its checks, repeated to the size named. "wsx's size" is that sample at 880
copies, 184k to 202k lines by language (wsx is 183k).

| | **Zig** 0.15.2 | **Goose** v2026.6 | **Go** 1.27.5 | **Rust today** 1.96.1 |
|---|---|---|---|---|
| memory safety | Run time only. Bounds, integer overflow and narrowing casts trap in Debug and ReleaseSafe, not in ReleaseFast. Use after free, a slice or pointer kept over a shrink or growth, a stale descriptor, a returned stack address and a data race are not refused and mostly not found (table below) | Compile time, no GC: references and slices checked, no heap, threads share no memory. Bounds trap at run time. C calls unchecked | By a garbage collector. A data race is not refused at compile time (`-race` finds only the ones a test runs) and a nil pointer is a run-time panic. Not the "compile time, no GC" level | Compile time, no GC, data races included. 583 lines under `crates/*/src` mention `unsafe` |
| AI era | The cron port (181 lines) and its 3 test blocks with 16 checks passed first time. The five system programs took one to three tries each (a type mismatch, the owner-only socket mode, a PTY line needing its newline). Pre-1.0 with a moving standard library | No training data; this worker's 336 lines passed `goose check` first time, its four failed builds were all at the C boundary. The checker stops at the first error | 227 lines built and passed first time, `gofmt` and `go vet` clean | What agents write here today |
| fast | The fastest clean build at 50k lines and at wsx's size as Debug, which traps bounds and overflow: 12.0 CPU s at wsx's size (Goose `--debug` is faster at 5k). The build that keeps the traps and optimizes (ReleaseSafe) is the slowest: 131 CPU s and 5.8 GB at wsx's size. One compilation unit | Next least CPU as a `--debug` build (the least at 5k lines); its release build takes more than Rust (24.9 against 21.1 CPU s at 50k lines). One 3.3 GB compiler process, no incremental build | By far the shortest loop, and from 50k lines up the least RAM in any one process; a clean build pays 13 to 17 CPU s for the standard library once per cache | Slower loop after an edit than Go, Goose `--debug` and Zig Debug, and the slowest clean build at wsx's size except Zig ReleaseSafe; below that Go's clean build is the slower one |
| reliable | Pre-1.0 (0.15.2), Ghostty is written in it, and wsx's release already builds libghostty-vt with 0.15.2 | 3.5 months old, one author wrote 1164 of the 1292 commits of its top 8, open checker bugs (#588, #537) | In use since 2012, Google's team, a compatibility promise (not tried here) | Mature |
| 1. build folder of one copy, wsx's size | 121 MB (Debug), 123 MB (ReleaseSafe), 38 MB of it the standard library cache | 89 MB | 156 MB, about 71 MB of it the standard library | 172 MB. **wsx itself: 4.7 GB** (this copy's `target/` as it stands) |
| 2. loop after one added function, 50k lines, CPU s (wall) | 3.6 (3.5) Debug; 32.9 (33.1) ReleaseSafe | 5.0 (5.3) | **1.1 (0.45)** | 16.4 (6.3) |
| 3. clean build + checks, wsx's size: CPU s, peak RAM of the largest process | **12.0**, 2,051 MB Debug; 131.3, 5,834 MB ReleaseSafe | 17.8, 3,286 MB | 42.2, **296 MB** | 72.6, 1,635 MB. **wsx itself: 300 CPU s** (programs and test programs built, tests not run) |
| 4. four copies built at once, 50k lines, CPU s (wall) | 21 (6.2) Debug; 154 (39.2) ReleaseSafe | **23 (7.2)** | 106 (32.4): each copy compiles the standard library | 83 (14.6) |
| a second copy on a cache the copies share, wsx's size | No gain: 11.0 CPU s against 12.3 for the first copy (Debug), 120.2 against 126.8 (ReleaseSafe); the shared cache stayed 38 MB and the second copy still wrote 83 MB of its own | no cache | **0.8 CPU s and no new disk** with `-trimpath` (25.5 CPU s without) | None in use. sccache was measured at 272 against 300 CPU s and not wired in (`docs/design/sccache/README.md`) |
| wsx's needs | All five tried work, with no C shim (Zig calls libc, libSystem and the vendored libghostty-vt directly): table below | None in its library: process, socket, PTY, HTTP and terminal UI are all C behind `extern fn` (101 lines of C for a process and a socket) | Standard library or long-used packages for most; `posix_spawn` with disclaim, the peer audit token and libghostty-vt need cgo (not tried here) | Met |
| verdict | 1. The one to move to, with its safety cost and ReleaseSafe's build cost stated | 4. Pilot only | 3. Refused by the owner: a GC | 2. Keep only if run-time-only safety is refused |

## Recommendation

**Zig meets the owner's three asks: low level, no GC, fast builds.** Its Debug build is the
cheapest at wsx's size: 12.0 CPU s and 121 MB at wsx's size, against 72.6 and 172 MB for the Rust
sample, and 300 CPU s and 4.7 GB for wsx itself. The loop after one added function is 3.6 CPU s at 50k
lines (Rust 16.4; Go's 1.1 is still the shortest). Four copies at once cost 21 CPU s. All five
things wsxd needs from the system work from Zig with no C shim, and libghostty-vt, which wsx
already builds with Zig 0.15.2, links as the archive wsx links today.

**What it costs, plainly.**

1. **No compile-time safety.** Ten wrong programs of wsxd's bug kinds: none refused at compile
   time, 3 trapped (index out of range, integer overflow, a narrowing cast), 1 found (a double
   free, by the checking allocator), 6 not found (table below). Rust refuses 5 of those 6 (1, 2,
   3, 9, 10: by its rules; not compiled here); #4 (a stale descriptor whose number was reused) it
   refuses only behind an owned type (`OwnedFd`, `File`), not with a `RawFd`, which wsx-daemon uses
   in about 21 places.
2. **The traps are only in Debug and ReleaseSafe.** Debug code is slow code. ReleaseSafe is the
   build to ship wsxd with, and it is the build that takes 131 CPU s and 5.8 GB at wsx's size
   (Rust's sample: 73 and 1.6 GB). The sample is one compilation unit; whether several modules
   and programs bring that down is the pilot's first measurement.
3. **A trap ends the whole process.** In wsxd that is every PTY it owns. This is why the order
   below ports the helpers first and the owner of the terminals last.
4. **A shared cache gives nothing** (the 83 MB per copy and the 11 CPU s per copy stay): a second
   task copy costs what the first did, unlike Go's 0.8 CPU s with `-trimpath`.

**Rust's cost in wsx is mostly not the language.** The Rust sample of wsx's size, with one
dependency, builds and runs its checks in 73 CPU s and leaves 172 MB. wsx takes 300 CPU s to
build its programs and test programs (`docs/design/sccache/README.md`, tests not run), and this
copy's `target/` holds 4.7 GB after its builds. What wsx has and the sample has not: 257 locked
packages, debug info and many statically linked test programs (1.65 GB of the 3.7 GB in
`target/debug/deps` is executables). No run here splits the 300 CPU s or the 4.7 GB by these
causes: that is the build-cost task's subject. A Zig wsx would bring packages and test programs
of its own, so the sample's 12.0 CPU s is a floor, not a forecast.

Go has the shortest loop and a cache that serves a second copy, and gives up compile-time
memory safety with a GC (the owner's requirement 8542). Goose is the only one that is low level,
checked at compile time and cheap to build, but it has no API for anything wsx does with the
system and one author. wsxd cannot stand on it yet.

## First step and the experiment that decides

**Port the routine run supervisor first.** `wsxd __wsx_routine_run` (`run_routine_run`,
`crates/wsx-daemon/src/routine.rs:813` to 964, with its `RunSpec`) already is a separate process:
wsxd starts it with `spawn_supervisor`, writes one JSON `RunSpec` to its stdin, and the supervisor
runs the command in its own process group, keeps bounded `stdout.log` and `stderr.log`, redacts the
secrets and writes `result.json`. Rust and Zig coexist by process: wsxd starts a Zig `wsx-run`
beside `wsxd` instead of itself with `__wsx_routine_run`. The `RunSpec` on stdin and `result.json`
are the existing contract; neither language is linked into the other, so one binary never pays
both build costs. Next, in this order, each a process over the socket's existing requests: the
routine scheduler (`routine/`, 893 lines, `cron.rs` done here), the scanners
(`scanners.rs`, `peer.rs`), then the daemon's PTY and terminal state last, because a trap there
ends every terminal.

| measured in the Zig pilot | Zig is refused when |
|---|---|
| `wsx-run` built by `zig build` in Debug and ReleaseSafe with the real flags | the ReleaseSafe clean build of a program stays over 130 CPU s per 200k lines with several modules, or the loop after one edit is over 5 s wall |
| the same `result.json`, logs and redaction as Rust on the owner's recorded `RunSpec`s | output differs |
| a run killed, a run that fills its output bound, a secret in the output | the Zig supervisor leaks the secret, leaves a process behind or hangs |
| every trap becomes a logged abort of the supervisor alone | a trap loses a run's result without wsxd noticing |

Cost: about three worker tasks for the supervisor. The cost of the whole port is not estimated:
the pilot gives dollars per 1,000 lines.

## The Zig trial

Sources and output: `language-choice/zig/`. Compiler: Zig 0.15.2 (Homebrew), the one wsx's release
already uses.

**The system pieces wsxd needs** (`zig/system/`, run by `zig/system/run.sh`, output in
`zig/system/output.txt`):

| piece | result |
|---|---|
| libghostty-vt used natively and one PTY (`ghostty_pty.zig`, 51 lines) | works. `@cImport` of the vendored header, linked with `vendor/libghostty-vt/zig-out/lib/libghostty-vt.a` (no libc++ flag). A child on a `forkpty` PTY wrote two lines, the terminal read them, and cursor and plain-text screen matched. The Zig module of libghostty was not tried |
| `posix_spawn` with `responsibility_spawnattrs_setdisclaim` (`spawn_disclaim.zig`, 42 lines) | works. The private symbol is an `extern`; the disclaimed child is its own responsible process (pid 74788 answers 74788), a plain child is held by an ancestor (2128) |
| a Unix socket server answering wsxd's hello from a second thread (`hello_server.zig`, 78 lines) | works. The reply is the JSON of `Response::Hello` (`protocol` 16). wsx-core's own `Client::status()` accepted it and went on to send `Snapshot`, so the owner-only socket check, the peer-owner check and the decoding all passed. The client first refused it without `chmod 0600`, then as `Incompatible` until the three capabilities it needs were in the reply. The check was one throwaway Rust test, not kept |
| the peer audit token of a connecting client (`peer_token.zig`, 39 lines) | works. `getsockopt(SOL_LOCAL, LOCAL_PEERTOKEN)` and `audit_token_to_euid` / `audit_token_to_pid` from libbsm: euid 501 and the client's pid |
| a listening socket and a PTY fd passed to a second process (`fd_pass.zig`, 93 lines) | works. `sendmsg` with `SCM_RIGHTS`; the second process accepted on a listener it never created and wrote to a PTY it never opened, and the parent read it |

**Ten wrong programs** (`zig/wrong/`, run by `zig/wrong/run.sh`, output in `zig/wrong/output.txt`).
Each runs in Debug, ReleaseSafe and ReleaseFast, alone and "crowded" (512 other blocks live, as in
a daemon; alone, a freed block that was the only one on its page makes the allocator unmap the
page and the next read faults, which is luck, not a check). Values the compiler could not fold
come from the argument count. The race has a list form (1) and a counter form (1b), the stack address two forms (10, 10a):

| # | bug | refused at compile time | trapped at run time | found by a tool | result |
|---|---|---|---|---|---|
| 1 | two threads on one table (a list, and a fixed counter table in 1b) | no | the list: `DebugAllocator`'s own bounds check panics in 3 of 3 runs in Debug and ReleaseSafe by accident; ReleaseFast segfaults in 3 of 3. The counters: never | none: ThreadSanitizer crashes at start on this Mac, also for a C program built by clang (`tsan_check.c`) | **not found**: 1b ended at 1,000,000 to 1,017,721 of 2,000,000 in Debug and ReleaseSafe (2,000,000 in ReleaseFast, where the compiler kept the sum in a register) |
| 2 | a slice kept over a shrink | no | alone: segfault in Debug and ReleaseSafe | no | **not found**: crowded, the read returns the allocator's 0xAA fill in Debug and ReleaseSafe and 0 in ReleaseFast, no error |
| 3 | use after free | no | alone: segfault | no | **not found**: crowded, the read returns the old value (4242; 0 in ReleaseFast) |
| 4 | use after close (a stale descriptor whose number was reused) | no | no | no | **not found**: the write landed in the new pipe in all three modes |
| 5 | double free | no | no | `DebugAllocator`: "Double free detected" in Debug (abort) and ReleaseSafe crowded (logged, exit 0); alone a segfault | **found** in Debug and ReleaseSafe; not in ReleaseFast |
| 6 | index out of range | no | Debug and ReleaseSafe: panic naming the index | no | **trapped**; ReleaseFast reads past the table |
| 7 | integer overflow (a u32 revision) | no | Debug and ReleaseSafe: panic | no | **trapped**; ReleaseFast wraps silently |
| 8 | narrowing cast (70,001 into a u16) | no | Debug and ReleaseSafe: panic | no | **trapped**; ReleaseFast: `SIGTRAP` (exit 133) |
| 9 | a pointer kept into a list that then grew | no | alone: segfault | no | **not found**: crowded, the write went to the old buffer in all modes |
| 10 | a returned stack address (through a second function; 10a: `return &x` directly) | no, neither form: 0.15.2 does not refuse `return &x` of a local | no | no | **not found**: the read gave 0 (and 7 in Debug for the direct form) |

Of ten: 0 refused at compile time, 3 trapped (6, 7, 8), 1 found by the allocator (5), 6 not found
(1, 2, 3, 4, 9, 10). For the three traps: Go traps 6 (index) and wraps 7 (overflow) and 8
(narrowing) silently; Rust traps 6 in every build, traps 7 only with debug assertions, and needs
`try_from` for 8 (`as u16` truncates silently). Zig traps all three in Debug and ReleaseSafe.
Rust refuses 5 of the 6 not found (1, 2, 3, 9, 10); #4 only behind an owned type (`OwnedFd`,
`File`), because with a `RawFd` the stale write compiles and lands in the new pipe as in Zig. No
Rust program was compiled for this table: these are Rust's rules.
The only tool that could look at 1 (ThreadSanitizer) does not run on this Mac.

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
33 from other tasks' builds during the Rust, Go, Goose and Swift runs and 2 to 6 (`uptime` lines in
`zig/measure-output.txt`) during the Zig runs, so compare CPU, not wall. Each copy has its own cache.

| about 50k lines | CPU s (wall) | build folder | peak RAM, largest process | after one added function, CPU s (wall) | four copies at once, CPU s (wall) |
|---|---:|---:|---:|---:|---:|
| Rust 1.96.1 | 21.1 (8.8) | 53 MB | 577 MB | 16.4 (6.3) | 83 (14.6) |
| Zig 0.15.2 Debug | 4.9 (4.5) | 64 MB | 806 MB | 3.6 (3.5) | 21 (6.2) |
| Zig ReleaseSafe | 34.9 (34.5) | 63 MB | 1,853 MB | 32.9 (33.1) | 154 (39.2) |
| Go 1.27.5 | 25.4 (8.7) | 94 MB | 269 MB | 1.1 (0.45) | 106 (32.4) |
| Goose `--debug` | 5.6 (6.2) | 25 MB | 939 MB | 5.0 (5.3) | 23 (7.2) |
| Goose release | 24.9 (25.8) | 16 MB | 1,087 MB | 23.7 (24.0) | 115 (31.1) |
| Swift 6 | 90.3 (28.5) | 138 MB | 1,073 MB | 3.3 (3.3) | 391 (62.6) |

| about 5k lines | CPU s (wall) | build folder | peak RAM | after one edit, CPU s | four at once, CPU s |
|---|---:|---:|---:|---:|---:|
| Rust | 3.4 (4.3) | 14 MB | 167 MB | 2.6 | 15 |
| Zig Debug | 2.6 (2.3) | 45 MB | 369 MB | 1.1 | 11 |
| Zig ReleaseSafe | 7.7 (7.5) | 43 MB | 667 MB | 6.4 | 34 |
| Go | 17.4 (4.1) | 73 MB | 294 MB | 0.8 | 71 |
| Goose `--debug` | 1.1 (1.6) | 3.4 MB | 130 MB | 0.8 | 5 |
| Swift 6 | 30.7 (25.9) | 45 MB | 1,065 MB | 1.4 | 126 |

| wsx's size, clean build only | lines | CPU s (wall) | build folder | peak RAM |
|---|---:|---:|---:|---:|
| Rust | 198,015 | 72.6 (23.0) | 172 MB | 1,635 MB |
| Go | 199,763 | 42.2 (21.6) | 156 MB | 296 MB |
| Goose `--debug` | 183,940 | 17.8 (18.4) | 89 MB | 3,286 MB |
| Zig Debug | 201,520 | 12.0 (11.1) | 121 MB | 2,051 MB |
| Zig ReleaseSafe | 201,520 | 131.3 (134.9) | 123 MB | 5,834 MB |

One copy of Go's sample (227 lines of Go) costs 17.4 CPU s (13.3 in a later run) and 71 MB,
almost all of it the standard library, compiled into the cache once: 24 copies cost 17.4 CPU s
and 73 MB. On one cache for two copies at wsx's size, the second copy at another path took
25.5 CPU s and 85 MB more, and with `-trimpath` 0.8 CPU s and nothing more: its packages and its
test results came from the cache.

**Tokens.** `scripts/token-waste/measure.py roles --days 14` (from commit f722bb76): of $99.68 a
day, worker build steps are $20.44 (20.5%) and turns woken by a check result (`check_run`,
`check_retry`) $1.09 (1.1%). A language can change at most the first and directly the second;
everything outside worker build steps (plan, review, the lead's turns) is the other 79.5%.

On one Zig global cache for two copies at wsx's size (`measure.py zig 880 shared`), the second
copy at another path took 11.0 CPU s in Debug (the first 12.3) and 120.2 in ReleaseSafe (the
first 126.8): the cache held the standard library (38 MB, unchanged by the second copy) and nothing
of the sample's own code, and the second copy wrote 83 MB into its own tree.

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
| Odin, C3, Nim (ARC), pomarlang, Hare, C23 | Debug traps and bounds checks only, as Zig's, and not tried here. pomarlang's page: "you _can_ still hit a bad dereference or a double-free" |
| TypeScript/Bun, Gleam, Kotlin/Native, OCaml | A GC or VM and higher level than Go |

## How it was measured

- `measure.py <rust|go|goose|goose-debug|swift|zig|zig-safe> <copies> [clean|shared]`: the cron module with its checks,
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
- Zig: `zig test all.zig -O Debug` (`zig`) or `-O ReleaseSafe` (`zig-safe`) over one file per
  copy, 24, 240 and 880 copies (5,496, 54,960 and 201,520 lines), each tree with its own
  `ZIG_GLOBAL_CACHE_DIR` and `ZIG_LOCAL_CACHE_DIR`; the checks of 240 copies ran as 720 test blocks
  plus the 240 of `all.zig` ("All 960 tests passed", both modes). The 880 runs are clean build only
  (`clean`); `shared` builds one tree at two paths on one global cache. Zig 0.15.2 on `PATH`
  (Homebrew). Incremental compilation (`-fincremental`) was not tried.
- Not tried: any of wsx's needs in Go (packages named from knowledge), cgo's build cost, Swift
  and the rest against the needs, Goose's PTY, fd passing, Seatbelt and `posix_spawn` disclaim.
  Zig: libghostty's Zig module (the C API was used), Seatbelt, the system pieces under
  load, and any of the ten wrong programs in Rust (the Rust column is by its rules).
