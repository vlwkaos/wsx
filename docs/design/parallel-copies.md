# Parallel task copies: APFS clones and jj, measured

Asked by the owner (wsx 7123, 8602, 8605, 8606): can agents work in parallel without the costs of git worktrees, by APFS clones or by Jujutsu (`jj`)? This is the measurement, before any change to how wsx makes task copies. Nothing in wsx changed.

Measured 2026-12-16 and 12-17 on the owner's Mac (10 cores, APFS, 228 GB, 35 to 39 GB free), wsx at `eafe00a7`, cargo 1.93.0, jj 0.48.0. Scripts and raw numbers: [`parallel-copies/`](parallel-copies/).

## Answer

**A task copy is already an APFS clone** (`copy::fill`, `cp -c -R` of main's checkout and `target/`). It costs no disk at birth. What costs is that cargo does not accept the cloned build output, for five named reasons, and that the reclaimer's `cargo clean` makes the next build cold. Fix those first. Dropping the file waits is the owner's decision and needs no jj. jj adds nothing that git does not give here, and four conflicts.

| | Today | Clone kept valid | No file waits, git | jj |
|---|---|---|---|---|
| Disk a new copy really holds | 0 MB (`du` says 5,280 MB) | same | – | – |
| First check run in a new copy writes | 1,672 MB | 0 MB | – | – |
| Check run after a reclaim writes | 2,348 MB (cold) | 0 MB (cloned again) | – | – |
| CPU of the first check run | 236 s (cold: 569 s) | 2.5 s | – | – |
| Hours waited on `after --because files`, 14 days | 247.6 h (44 waits, median 1.14 h, max 36 h) | – | 0 by rule; about 1.9 h of conflict turns (−99%) | same as git |
| Conflicts that need a worker turn, 14 days | 12 | – | 12 + about 21 (the replay's estimate) | 12 + about 23 |
| "Rebase now" notices to workers, 14 days | 116 | – | fewer by the model (194 → 147 pairs) | same as git |
| Sampled trees that compile | all (each land passed its checks) | – | 5 of 5 | same trees |

The first check run is `cargo build -p wsx -p wsx-daemon`, `cargo nextest run --workspace --locked --no-run` and `cargo +1.96.1 clippy --workspace --all-targets --locked -- -D warnings`, one after another.

**Build first:** keep a clone's build output valid (section "What keeps a clone valid"). It is one task in wsx's copy layer, for every project, and one small task for two build scripts of the wsx repo. Estimated cost: two tasks, about 10 to 20 USD at the last 14 days' mean of 5.04 USD a task (635 USD over 126 tasks, median 3.19 USD). It removes 236 CPU-s and 1.7 GB from every new copy of wsx and ends the cold builds after a reclaim.

**Then, the owner's decision:** stop making tasks wait for files. 14 of the 39 landed tasks that waited met no text of anything that landed meanwhile (39.6 h waited for nothing). The other 25 (181.2 h) touch text that landed meanwhile: up to a conflict each, a worker turn of median 1.7 min and 0.21 USD.

**Not jj.** It passes the bar (waiting −80% or more, no extra build failure) only because the waits go, which git does as well.

## Today, rechecked

From the task store (`replay.py`, tasks created in the last 14 days) and `private-size.py`:

| | 12-08 (the task's numbers) | now |
|---|---|---|
| tasks, landed | 47, – | 126, 113 |
| tasks that waited `after` | 22 | 46 (44 of 46 waits are `--because files`) |
| wait: median, max, sum | 3 h, 36 h, – | 1.14 h, 36 h, 248.9 h |
| "rebase now" notices | 56 | 116, on 52 tasks |
| `conflict` events at land | – | 12, on 12 tasks |
| main's `target/` | 5.2 GB | 6,363 MB by `du`, of which 1,600 MB no copy shares |
| turns that started from the disk queue (`trigger: disk`) | – | 239, on 98 tasks |

The 12-08 figures were not reproduced for that date. `trigger: disk` is read as "the turn waited for free disk" from docs/tasks.md "Free disk"; the log has no separate wait event to confirm it.

## APFS: what a clone costs

`du` counts a cloned file in full in every clone. `private-size.py` reads what deleting a folder gives back (`ATTR_CMNEXT_PRIVATESIZE`), the blocks no other file shares.

| Folder | `du` | Really its own |
|---|---|---|
| a new copy's `target/` (wsx-t705, never built) | 5,280 MB | 0 MB |
| the six live copies' `target/` | 3,124 to 5,854 MB | 0, 0, 0, 189, 422 and 2,715 MB |
| a copy after its first check run and five rebuild rounds | 6,586 MB | 1,461 MB |
| pizzahouse (not Rust, 60,187 files) cloned | 689 MB | 0 MB, also after a one-file change |
| kaos (not Rust, 1,260 files, `node_modules`) cloned | 71 MB | 0 MB |

Making the clone takes 8 to 19 s for wsx (35,000 to 55,000 files), 10 to 12 s for pizzahouse and 0.4 to 0.5 s for kaos: the time follows the number of files. A rebuild writes a unit's files under the same names, so a copy's own disk stays near 1.5 GB and does not grow with each rebuild.

`df` could not show any of this: other tasks' builds moved the free space by gigabytes within one step (between −4,621 and +2,546 MB for steps that wrote under 1 GB). So each step is counted by the files it wrote (`new_mb`) and each folder by its private size. Files written is an upper bound: cargo copies each finished binary out of `deps/`, and on APFS that copy is a clone. The host's first check run in this task's copy wrote 1,421 MB in 1,642 files, of which the copy owns 1,094 MB.

One limit of the private size: blocks that main has dropped and several clones still share count for none of them. Main's own prune and rebuilds replace its files, so the share decays with time. The last clone left holding such blocks then owns them: this task's copy wrote no file under `target/` and four hours after it was made owned 268 MB there. The host's check run then removed 28,654 of the cloned files, and the 15,808 that stay own 0 MB again.

### Why cargo rebuilds in a clone

Each run below is the first check run in a clone, with `CARGO_LOG=cargo::core::compiler::fingerprint=info`.

| Clone | Rebuilt | CPU | Written |
|---|---|---|---|
| no `target/` at all (cold) | 214 crates | 569 s | 2,348 MB |
| as wsx makes it today | every workspace unit: 7 crates, 84 test units, 97 clippy units; none of the 207 registry crates | 236 s | 1,672 MB |
| with main's settings (`CARGO_INCREMENTAL` unset, `incremental/` cloned too), build and nextest only | 5 crates and their tests | 340 s | 2,996 MB |
| of a copy that ran the checks, same settings (causes 1 and 2 gone) | wsx-terminal, wsx-daemon | 85 s | 475 MB |
| the same with `cp -p` and a relative path in wsx-terminal's build script (causes 1 to 4 gone) | nothing | 2.5 s | 0 MB |

The causes, as cargo names them:

1. **The settings differ.** Tasks set `CARGO_INCREMENTAL=0` (`tasks.env`), main builds with incremental, and that flag is in the hash of every workspace unit. Log: `fingerprint error … failed to read .fingerprint/wsx-core-676a8f3bcec9a943/lib-wsx_core: No such file`, for each workspace unit. With main's settings no unit has this error, so **the path of the clone is not in the hash**: `CARGO_TARGET_DIR` and `--remap-path-prefix` are not needed and were not tried further.
2. **Main's build output is older than main's files.** A land rewrites files in main and nobody builds there after it. Log: `ChangedFile { stale: "crates/wsx-core/src/task/chat.rs" }`, then every crate that depends on wsx-core.
3. **`cp -c -R` gives every folder a new mtime** (files keep theirs). A build script that watches a folder then reruns. Log: `ChangedFile { stale: "vendor/libghostty-vt/include" }`: the zig build of libghostty-vt runs again, then wsx-terminal and wsx-daemon.
4. **wsx-terminal's build script prints absolute paths** (`crates/wsx-terminal/build.rs:27`). Log: `RerunIfChangedOutputPathsChanged { old: ["../../vendor/…"], new: ["/…/crates/wsx-terminal/../../vendor/…"] }`. Same units as 3.
5. **wsx-web's build script watches git's `HEAD`, `packed-refs` and the branch ref** to put the commit in the binary (`crates/wsx-web/build.rs`). Every commit reruns it: wsx-web, wsx and wsx's 38 test units build again, 65 CPU-s and 719 MB for a commit that changes no file. Log: `ChangedFile { stale: "/…/wsx/.git/packed-refs" }`.

For scale, in one copy: a one-line change in `crates/wsx` costs 32 CPU-s and 363 MB, one in `crates/wsx-core` 177 CPU-s and 1,688 MB.

### What keeps a clone valid

- **Same settings and same tree as the build that made the output.** The copy whose checks just passed has exactly that: they built its tree, the one that lands next, with the tasks' settings. So new copies clone their build output from the last copy that passed them (a seed, made at that check before the copy's own output goes), not from main's `target/`. This needs no knowledge of the build tool, so it holds for any project.
- **`cp -c -R -p`**, which keeps folder mtimes. One flag in `copy::clone_entries`, for any project.
- **Relative `rerun-if-changed` paths** in wsx-terminal's build script. wsx repo only.
- **No watch on `HEAD` in dev builds** of wsx-web. wsx repo only, and the owner's call, since Settings shows the build commit.

Measured with the first three: 0 units, 2.5 CPU-s, 0 MB. Not measured in that setup: cause 5 in a real new copy, where a new branch moves `HEAD`. Until it is fixed, expect one round of it (65 CPU-s, 719 MB).

Other tools: `node_modules` cloned fine in both projects. A Python `.venv` holds absolute paths; neither project has one, so it is not measured.

### The reclaimer

`build::reclaim` and `build::trim` run `cargo clean` in idle copies, picked by idle time.

- In a copy that never built, `cargo clean` frees 0 MB of the 5,280 MB `du` shows.
- In a copy that worked, it frees what the copy wrote, about 1.5 GB.
- The next check run there is cold: 569 CPU-s and 2,348 MB written, more than was freed. One live copy (wsx-t699) holds 2,715 MB of its own in 8,245 files, the shape of a cleaned and rebuilt copy; its log does not say so.

So a reclaim should replace the copy's build folders with a new clone of the seed: the same disk comes back and the next build stays warm. It also works for any ignored folder, where `cargo clean` is Rust only.

```mermaid
flowchart LR
  land["the last check passes<br/>(host.rs give_back_build)"] --> seed["seed: clone of the checked copy<br/>cp -c -R -p, beside the checkout"]
  seed --> fill["copy::fill<br/>new copy = clone of the seed,<br/>git reset --hard base"]
  seed --> reclaim["build::reclaim, build::trim<br/>idle copy's build folders =<br/>a new clone of the seed"]
  next["the next passing check"] --> seed
  idle["no open task for<br/>tasks.dropIdleHours"] --> gone["seed removed"]
```

It is proved when `measure-apfs.py` shows a new copy's first check run compiling no workspace unit, and an integration test at `crates/wsx-core/tests` shows a filled copy keeping its folders' mtimes.

## jj and the file waits

`replay.py` reads each landed task's log and the commits its revisions keep (`refs/wsx/task/<n>/r<k>`). Main's history was rewritten on 12-15, so the replay uses those kept commits, not `main`.

- **today:** what the logs say.
- **git, no file waits:** each task's landed change is put back on the commit the task was created on (`git merge-tree`, in memory). A conflict means the change meets something that landed while the task was open.
- **jj:** the same move with `jj duplicate --onto`.

| 113 landed tasks | git | jj |
|---|---|---|
| waited on files, no conflict | 14 (39.6 h waited) | 11 |
| waited on files, conflict | 25 (181.2 h waited) | 28 |
| did not wait, base did not move | 22 | 22 |
| did not wait, no conflict | 42 | 41 |
| did not wait, conflict | 10 | 11 |

- The four tasks where jj differs conflict only in `CHANGELOG.md`. Git merges it as a union (`.gitattributes`); jj has no such rule.
- How far to trust it: of the 11 landed tasks that logged a real `conflict`, the replay marks 9. It misses 611 and 614, whose logged conflicts were in `crates/wsx/src/home.rs` and `crates/wsx-web/tests/interact.rs`: it sees only the final change, after the worker resolved it. The other way, 5 of the 10 marked tasks that did not wait logged none (602, 622, 638, 678, 685), and a task that waited was written on top of the other's result, which the replay still counts. So 25 is an estimate, not a bound. 4 of the 25 logged a conflict today as well, so 21 tasks are new (jj: 23 of 28).
- A conflict costs little: from the `conflict` event to the next checked revision is 0.09 h at the median, and the worker turn 1.7 min and 0.21 USD.
- Five waited tasks, each put on the commit it was created on (702, 701, 683, 655, 643): `cargo check --workspace --all-targets --locked` passes for all five.
- jj is fast: 0.6 s to open the repository, 0.09 s a rebase, a 38 MB store.

What jj does with a worker that uses git, tested in a small repository:

- `git commit` works in a jj workspace: jj 0.48 makes a git worktree for it, with a detached `HEAD`.
- jj does not see that commit until a jj command runs in that workspace.
- A rebase started from the main checkout changes neither the files nor git's `HEAD` in the worker's workspace. The worker goes on, commits on the old commit, and jj then holds both versions of the change (divergent).
- A recorded conflict shows in the files only after `jj workspace update-stale`, in jj's own marker format; `git status` says nothing of it.
- jj runs no git hook: `jj commit` passed a `pre-commit` hook that refuses.
- `git push` of a jj bookmark from the colocated repository works.

So an automatic rebase cannot reach a running worker. It has to be applied at a step boundary by the host, which the host can do with `git rebase` too, and `git merge-tree` already tells it in memory whether a task conflicts with a new main.

## What changes in wsx

| | Clone kept valid | No file waits, git | jj |
|---|---|---|---|
| `crates/wsx-core/src/task/copy.rs` | `clone_entries` adds `-p`; `fill` clones build output from the seed | – | `create`, `remove`, `rebase`, `move_branch` through jj workspaces and bookmarks |
| ready path (`crates/wsx/src/task/host.rs`) | `give_back_build` refreshes the seed at the last check, then removes the copy's build output (`settle_landed` only when the copy still has one) | `tell_overlaps`: the host checks with `merge-tree` and rebases at the step boundary; a worker turn only on conflict | `jj rebase`, an import in every workspace before each step, an export for git |
| reclaimer (`crates/wsx-core/src/task/build.rs`) | `reclaim`, `trim`: clone again in place of `cargo clean` | – | – |
| boundary (`crates/wsx/src/task/boundary.rs`) | the seed is read only for workers | – | writes to `<main>/.jj`, which today's rule denies (only the git folder under the main checkout is open) |
| lead rules | – | "Tasks meet no one" (`view::meetings`) stops refusing; `after --because files` stays as a choice | – |
| wsx repo | two build scripts | – | – |

Risks:

- **Clone kept valid:** a seed inherits the landed copy's ignored files, so `.work` must stay out and `.env` must still come from main. A land that rebased cleanly without a new check run leaves rewritten files newer than the build output; the build task's plan has to cover it.
- **No file waits:** about 21 more conflict turns in 14 days by the replay, which is an estimate, and a worker resolves a conflict with another task's change it did not write. The checks rerun after it, as today.
- **jj:** before 1.0, and its flags change between releases; a second store beside git in every project and a binary wsx would have to ship; divergence when a worker commits with git after a host rebase; no union merge; no git hooks.

## Built (task 706)

Causes 1 to 4 are fixed in wsx and the reclaimer re-clones: `copy::seed` (called by the host when a task lands) makes `<parent>/<repo>-seed`, a clone of the landed copy; `copy::fill` clones it, not main's `target/` (git-ignored top-level entries such as `.env` and `.work` still come from main); `copy::clone_entries` passes `-p`; `build::reset_target` (`reclaim`, `trim`) removes a copy's `target/` and clones the seed's again, and a copy whose `target/.seeded` names the current seed (the seed's `.wsx-seed` identity) and that nothing built in since is left alone; `build::drop_seed` removes a seed (only a folder holding `.wsx-seed`; a plain `<repo>-seed` is never touched) no land refreshed for `tasks.dropIdleHours`; wsx-terminal's build script prints relative paths. `crates/wsx-core/tests/copy_seed.rs` checks the copy's build folder comes from the seed, `.env` from main, the folders' mtimes are kept (the test fails without `-p`) and the reclaimer's re-clone.

Measured on the owner's Mac (10 cores, 12-17), a scratch main built with `CARGO_INCREMENTAL` unset, a landed copy that changed a core file and built with the tasks' settings, then the first check run (`cargo build -p wsx -p wsx-daemon`, `cargo nextest run --workspace --locked --no-run`, `CARGO_INCREMENTAL=0`) in a new copy cloned two ways, with `measure-apfs.py` and `private-size.py`:

| New copy cloned from | Units built | CPU | Written | Private size of its `target/` |
|---|---|---|---|---|
| main (as before) | 14 | 193.1 s | 1,274 MB | 809 MB |
| the seed | 0 | 0.6 s | 0 MB | 0 MB |

The copy of this run was made by hand (`git clone --shared`, `cp -c -R -p`, `reset`), not by `copy::fill`, which `copy_seed.rs` covers. Cause 5 (wsx-web's build script watches `HEAD`) is not changed, and the hand-made copy did not show its round (65 CPU s, 719 MB in #705).

## Open

- The owner decides whether tasks stop waiting for files, and whether dev builds of wsx-web may stop showing the build commit.
- Wall times are not compared: the machine ran other tasks' builds meanwhile. CPU seconds and bytes written are the numbers.

## How to run it again

```bash
python3 -B docs/design/parallel-copies/measure-apfs.py .work/pc clone <main checkout> today
python3 -B docs/design/parallel-copies/measure-apfs.py .work/pc run today build -- cargo build -p wsx -p wsx-daemon
python3 -B docs/design/parallel-copies/private-size.py <folder>...
python3 -B docs/design/parallel-copies/replay.py <task store>/<project id> <main checkout> .work/pc/replay --jj <jj binary>
```

Raw numbers: [`parallel-copies/results.jsonl`](parallel-copies/results.jsonl) (one line a step) and [`parallel-copies/replay.json`](parallel-copies/replay.json) (summary and one row a task).
