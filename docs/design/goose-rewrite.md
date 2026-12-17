# Rewriting wsx in Goose, one program at a time

The owner decided it (wsx 8775, 8776): wsx is rewritten in [Goose](https://github.com/aardappel/goose)
step by step, as a try. Every step proves itself on numbers and on the same output as Rust before
the next one starts. The reasons for and against the language are in `language-choice.md`; this file
is the plan and what step 1 measured. Goose v2026.6: one author, 3.5 months old, no library for
processes, sockets, PTY, HTTP or terminal UI.

## 1. The order, and what stays Rust

Rust and Goose never link into one binary. Each Goose program is a process over a contract that
already exists, so Rust keeps running whatever has not moved, and a step is undone by unsetting its
switch.

| step | program | contract it keeps | Rust until then |
|---|---|---|---|
| **1** | `wsx-run`, the routine run supervisor (`wsxd __wsx_routine_run`, `run_routine_run` in `crates/wsx-daemon/src/routine.rs`) | `RunSpec` JSON on stdin; `result.json`, `stdout.log`, `stderr.log`, `pid` in the spec's `dir` | **built, switch `WSX_RUN_BIN`, Rust is the default** |
| 2 | the routine scheduler (`routine/`, cron done in the trial): reads and writes the store, starts `wsx-run` | the socket's existing routine requests and the store's files | wsxd serves the requests and holds the store lock |
| 3 | the scanners (`scanners.rs`, `peer.rs`: listeners, process metadata) | the socket's existing requests; results are ephemeral | wsxd runs them in process |
| 4 | wsxd's PTY and terminal state (libghostty-vt, leases, streams, handoff) | the protocol in `runtime/protocol.rs` | last: a trap there ends every terminal |
| never in this plan | the TUI, the CLI, the web server, wsx-core | | Rust |

Each step needs the one before it proved and the owner's go. A later step is not planned in detail
until the one before it has its numbers.

**What a Goose trap costs, by step.** A trap ends its process. In step 1 that is one run: its
`result.json` is missing and wsxd marks the run `interrupted` and shows the message (below). In
step 4 it would be every terminal, which is why the PTY owner is last and why a worker that traps
alone (`thread_spawn_contained`) is looked at before it.

## 2. The one C layer, the build, the compiler, the release

**`goose/`** at the repository root:

| path | what |
|---|---|
| `goose/goose.lock` | the compiler: version `v2026.6` and the sha256 of its macOS arm64, macOS x64 and Linux x64 archives |
| `goose/build.sh <program> [--debug]` | fetches the pinned compiler into `.work/goose`, checks its sha256 (a mismatch stops with both hashes and deletes the download), builds into `target/goose/<release\|debug>/<program>` and prints that path. One build at a time (a lock folder), so tests may call it from many processes. No cargo is involved |
| `goose/wsx_os/` | the C layer, a Goose package of its own: `wsx_os.h` (the C), `wsx_os.goose` (its `extern fn` declarations), `wsx_os.build` (names the header). Every program writes `import wsx_os from "../wsx_os";` |
| `goose/wsx-run/wsx_run.goose` | step 1 |
| `goose/tests/trap.goose` | a program that traps, for the check that wsxd notices one |

`wsx_os.h` is the only C. It passes scalars and byte slices only, because the C name of a
namespaced Goose struct carries a generated suffix. What it holds now (291 lines): `posix_spawn`'s
job done with `fork` and `execvp` (so the child can write `pid` and take its own group before
exec), pipes, `poll`, non-blocking and blocking writes, reads into a builder, `waitpid`, the
group stop (`wsx_core::process::terminate_group` in C), the process start token
(`proc_pidinfo`, or `/proc` on Linux), an atomic 0600 file write, `strerror`, and the clock.
Later steps add to the same header: the Unix socket, SCM_RIGHTS, `posix_spawn` with
`responsibility_spawnattrs_setdisclaim`, the peer audit token, the PTY and the
`libghostty-vt.a` that wsx already builds with Zig 0.15.2 (the trial linked and used all of them
from Zig; from Goose they are untried).

**The compiler is pinned**, not found on `PATH`: `goose.lock` holds the version and the hashes of
the release's archives (copied from its `SHA256SUMS`, checked against the GitHub asset digests).
Bumping it is one commit that changes the version and the three hashes together. `goose/build.sh`
uses the first C compiler on the machine (`cc`; Apple clang 17 here). Goose needs its own
`GOOSE_HOME` for the runtime object it compiles once: `build.sh` keeps it under `.work/goose`.

**CI** (`.github/workflows/ci.yml`) runs `goose/build.sh wsx-run --debug` and `trap --debug` before
the tests, on macOS and Linux, so the pin is fetched and verified there as it is here; the tests
build through the same script, so the nextest gate needs Goose and does not skip without it.

**Release (not changed in step 1).** `scripts/package-companion.sh` builds `wsx` and `wsxd` for both
macOS targets and `lipo`s them. `wsx-run` joins them after step 1 is proved and the owner says go:
one more `lipo -create` into `$STAGE`, beside `wsx` and `wsxd` (wsxd already finds `wsxd` adjacent
to `wsx`; it would find `wsx-run` the same way). **Measured now: Goose cross-targets x86_64 from
an arm64 Mac.** `goose build --cc <script that runs clang -arch x86_64 -mmacosx-version-min=10.15>`
built a Mach-O x86_64 `wsx-run`; it ran under Rosetta and wrote the right `result.json`;
`lipo -create` with the arm64 build and `lipo <file> -verify_arch arm64 x86_64` passed. The Goose
compiler itself stays the arm64 one on both release runners. Not tried: the Homebrew bottle build.

## 3. The limits, and what stops the try

| limit of Goose v2026.6 | how `wsx-run` lives with it | what the next programs must do |
|---|---|---|
| values are fixed-size; a growable array cannot sit in a struct | a secret or an argument is a span (offset, length) of one byte array: `Pair { value, value_len, marker, marker_len }` over one arena. The streams' state is a small struct of numbers and the buffers are separate arguments | the same: text lives in arrays, records hold offsets. A title or path in a dictionary is a bounded inline array (48 bytes in the trial) and a name longer than it is refused, never cut |
| a reference cannot be rebound at another scope depth ("declare a new variable") | text is copied into the builder it belongs to at once (`add_pair`), and `program` is a length into `argv`, not a slice | write code that moves bytes into arrays early; no long-lived `var` holding a slice |
| `if` is an expression and there is no `?:`; the checker stops at the first error | `if x { a } else { b }` | none |
| no process, socket, descriptor or `poll` API | all in `wsx_os.h`; the supervisor is one thread and one `poll` loop (stdin write, two reads, the child's end), so there is no Goose thread at all | the scheduler and scanners need a clock tick and sockets: `poll` with a timeout again; a thread only where a trap in it should end that worker alone |
| `goose run` fails for C that uses libc | every program is built, never run | same |
| a namespaced struct has a generated C name | the shim has scalars and byte slices only | same |
| integer overflow and narrowing check only with `--debug` | the checked (`--debug`) build is the one tests and CI run and the one to ship: it costs 0.49 s of CPU against 0.26 s for 15 MB of output ("Build numbers" below) | each program is shipped checked unless its numbers say it cannot be |
| a bounds, overflow or narrowing check ends the whole process | that is one run, and wsxd notices (below) | a worker that can trap and must not end its owner runs in `thread_spawn_contained` |

**A trap is a logged abort that wsxd notices.** wsxd starts `wsx-run` with its stderr in
`<run dir>/supervisor.log` (mode 0600). A trap prints `goose runtime error: ...` there and ends
only that process. wsxd's reconcile already marks a run whose supervisor is gone without a
`result.json` as `interrupted`; it now also puts the log's last 16 KiB in the run's `final_output`.
A first real trap showed up in the port: `time() as i64` of a fractional second, caught by the
checked build, and replaced with an integer clock in C.

**The try stops when any of these is found**, and the lead writes it up for the owner:

1. the output of a Goose program differs from Rust's on a recorded input and the difference is
   not a Goose bug fixed in the same step;
2. a secret reaches a log or a result, or a process of a run is left behind;
3. a trap loses a run without wsxd noticing it;
4. a compiler or runtime bug (the open ones are #588 and #537) makes a program wrong or its
   build fail in a way no rewrite of that code avoids, twice in one step;
5. a clean checked build of a program grows to more than a tenth of wsx's 300 CPU s without
   the program being a tenth of wsx, or an edit loop over 5 s wall (the Zig pilot's own limit);
6. the author's silence or a breaking release leaves a pinned bug open for a step's length;
7. a later step's contract cannot be met without a second implementation of something Rust owns.

## 4. Step 1: `wsx-run`

**What it does.** `wsxd` starts it in place of `wsxd __wsx_routine_run` when `WSX_RUN_BIN` names it
(an absolute path; unset, Rust runs every run). `spawn_supervisor` in
`crates/wsx-daemon/src/routine.rs` is the one place that chooses, so a routine's run, a fired
event's run and a deploy or release (`start_deploy`) all go through it. For a Goose run wsxd sets
`SSH_AUTH_SOCK` itself (Rust's supervisor did, by `wsx_core::git::ssh_agent()`, which stays Rust),
and keeps the supervisor's stderr.

```mermaid
stateDiagram-v2
    [*] --> Spawned: wsxd start: RunSpec on stdin, own process group
    Spawned --> Running: wsx-run opens the logs, forks the command, which writes pid and takes its own group
    Running --> Running: poll loop: read the pipes, redact, keep head and tail, write the prompt
    Running --> Draining: the command ended, or a deploy's timeout stopped its group
    Draining --> Done: the group is stopped, the pipes are empty, result.json is written atomically
    Spawned --> Failed: the command cannot start: spawn_failed result with the message
    Running --> Trapped: a check fails: message in supervisor.log, no result.json
    Trapped --> [*]: wsxd reconcile: interrupted, with the message
    Done --> [*]
    Failed --> [*]
```

It keeps Rust's behavior on every point the test below compares: `0600` logs and an atomic
`result.json`; `pid` as `<pid> <start ms>` written by the command's own process before it takes
its own group, so a cancel at any moment reaches it; logs of at most 8 MiB (the start, then the
last 128 KiB after `\n[wsx: middle output cut]\n`); redaction longest value first, values of 8
bytes or more, `‹NAME›`, with the longest value less one byte held back so a value split across
reads is found, and before the cut; a prompt written without blocking while the command's output
is read; a deploy's own folder, cleared environment, one ordered stream and timeout; the
`final_output` as the last 16 KiB of `stdout.log` (else `stderr.log`) in Rust's lossy UTF-8 with
`trim_end` of Unicode white space; serde_json's string escaping.

**How it is proved** (integration tests at their owners, no screen and no journey):

| test | file | what it decides |
|---|---|---|
| 17 comparison tests | `crates/wsx-daemon/tests/wsx_run.rs` | both supervisors run the same scratch `RunSpec` (made-up secrets, never the owner's) in their own folders and the test requires equal `result.json` (without `finished_epoch`, the second the run ended), `stdout.log`, `stderr.log` and a `pid` file of the same shape. Cases: plain run; prompt and event payload; a 1 MiB prompt to `cat`; a command that never reads its prompt; a command that cannot start; stderr fallback and Unicode white space; invalid UTF-8; JSON escapes; **a run that fills its bound** (14.8 MB of numbers: head, cut marker, tail); **a secret in stdout, stderr and the result**, split across two reads, with a value inside another, and across the cut; a command ended by a signal; **no process left** (a backgrounded `sleep`, then the group is checked gone); **a cancel** by the `pid` file's group; a deploy (folder, environment, one stream); a deploy past its time |
| 1 spec test | same | a spec over 4 MiB, or without a command, ends both with a nonzero exit and no `result.json` |
| 1 trap test | same | `goose/tests/trap.goose` indexes past a table: nonzero exit, `goose runtime error` on stderr, no `result.json` |
| 2 wsxd tests | `crates/wsx/tests/routine_wsxd_lifecycle.rs` | a real wsxd with `WSX_RUN_BIN` records a succeeding and a failing routine run as it does for Rust; with the trap program as supervisor it records `interrupted` with the message in `final_output` |

All 19 comparison tests and the 2 wsxd tests pass; the comparison file runs in 2.6 s once the
program is built.

## Build numbers (this Mac, Apple clang 17, Goose v2026.6)

`/usr/bin/time -l goose/build.sh wsx-run`, runtime object and compiled program, from an empty
`GOOSE_HOME` and `target/goose`. The program is 451 lines of Goose, 291 of C and 23 of `extern fn`
(765 lines; the Rust it ports is about 210 in `routine.rs`, 130 in `redact.rs` and 40 for the group
stop, with `serde` and the standard library behind them).

| | CPU s (user + sys) | wall s | peak RAM | output |
|---|---:|---:|---:|---:|
| clean build, checked (`--debug`) | 0.64 | 0.69 | 88 MB | `wsx-run` 360 KB, runtime cache 956 KB |
| clean build, release | 1.34 | 1.40 | 87 MB | `wsx-run` 160 KB, runtime cache 712 KB |
| after one edit, checked | 0.43 | 0.46 | 70 MB | |
| after one edit, release | 0.88 | 0.93 | 84 MB | |

The compiler is 26 MB (once per machine, outside the build folder); the sources are 52 KB. For
scale: wsx itself builds in 300 CPU s into 4.7 GB (`language-choice.md`); the trial's sample at
wsx's size built in 17.8 CPU s, so one 765-line program in 0.64 s fits that line (about 0.8 ms per
line). Running a 14.8 MB output through two redaction values: Goose release 0.26 s CPU and 2 MB,
checked 0.49 s and 2 MB, Rust's debug-profile `wsxd __wsx_routine_run` 0.64 s and 9.8 MB (Rust's
release build was not measured).

## Not proved yet

- The Linux branch of `wsx_os.h` (`/proc` start time) compiled and ran only in CI, not here: the
  macOS tests above passed, the Linux ones have not run.
- A `lipo`-ed universal `wsx-run` inside the release archive and the Homebrew bottle: step 1 does
  not change the release.
- Behavior under a live handoff of wsxd: a run outlives its wsxd by the same mechanism as Rust's
  (own process group, result file), and `a_run_outlives_a_live_handoff_and_records_its_exit` runs
  for Rust only.
