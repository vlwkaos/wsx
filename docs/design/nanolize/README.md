# nanolize: scout and rollout (task 623, 2026-12-09)

[nanolize](https://github.com/NVlabs/nanolize) (Apache 2.0, read at `7924214`;
[report](https://arxiv.org/abs/2612.10354)) has a coding agent rewrite a repository into one with
fewer tokens, checked against behaviour checks frozen before the rewrite.

## Verdict

**Do not run it on this Mac. No pilot was run.** Its source shows no hidden install or telemetry,
but on macOS it cannot confine what it runs. Try its method by hand on
`crates/wsx-core/src/memory` first, with an ordinary wsx task.

| Step | Result |
|---|---|
| 1. Vet | Dependencies clean. Unsafe on the bare Mac, stops inside a wsx task |
| 2. Method | Sound, but the proof covers only what the frozen checks exercise |
| 3. Fit | 1.34M source tokens. Pilot part: `memory`, 34.7k |
| 4. Pilot | nanolize not run (blocked by step 1). Its method by hand: [no go, −21%](../nanolize-pilot.md) (task 624) |
| 5. Rollout | One task per part or repo. No wsx routine, no new wsx feature |

## 1. Vet

| Question | Answer |
|---|---|
| Installs | Python package `nanolize`; a plugin of skills plus the MCP server `nanolize serve` for Claude Code and Codex; a pi extension. No hooks. The plugin's launcher installs nothing |
| Runs | Headless `claude -p --dangerously-skip-permissions`, `codex exec`, `pi` or `agy`; the project's own check commands; `pip`/`npm` for test environments; a downloaded `codegraph` 1.6.4 binary (sha512 pinned, its telemetry switched off) |
| Network | Model APIs, registry.npmjs.org, PyPI, nodejs.org. GitHub only on upload or report publishing (publishing creates a **public** repository). Cloudflare tunnel only with `public=on` |
| Writes outside the run folder | `~/.cache/nanolize/`, temp folders, `~/.local/state/nanolize/previews` (public previews), its own trust entries in `~/.codex/config.toml` (added by Codex, removed by nanolize), a `nanolize/input-<id>` branch and worktree in the target repo, a `<repo>-nanolized-<time>` copy beside it |
| Dependencies | Today's resolution, 34 packages with `mcp` 2.3.0 and `tiktoken` 0.12.0: no malicious version in OSV or the local catalog. `mcp` is a range and there is no lockfile |
| Age | Created 2026-12-04 |

### Does it run on macOS?

The code has macOS paths (it reads processes with `/bin/ps`), its manual says local live runs need
Linux, and its CI is Ubuntu only. `bwrap` is Linux only, so **on macOS its checks run unconfined**:
agent-written code runs with your account, home folder and network.

| Runner | On this Mac |
|---|---|
| `claude`, `pi`, `agy` | Only with `"sandbox": "none"`. The author can then read the tests and the recorded results, so the checks prove much less |
| `codex` | Uses Codex's own sandbox, which may keep tests hidden (not tested). It cannot nest inside a wsx task |

Inside a wsx task's boundary:

| It needs | In the boundary |
|---|---|
| `/bin/ps` | **Refused** (`PermissionError` from its `process_identity`) |
| Nested `sandbox-exec` (Codex runner) | **Refused** (`sandbox_apply: Operation not permitted`) |
| Headless `claude -p` | Works (one probe call) |
| Writes to `~/.cache/nanolize/` | Not tested |

## 2. Method

| Stage | What happens |
|---|---|
| Capabilities | The agent you talk to indexes the repo and draws a tree of features. You tick what to keep on a local page; `unattended=on` submits the preset |
| Freeze checks | Existing tests are moved onto public behaviour and run repeatedly on the original. Each feature is disabled ("knock-out"); if no check fails, a test designer writes one with the original's output |
| Rewrite | A fresh author gets the behaviour spec and may read the original source, never the tests or Git history |
| Verify | A script, not a model, runs the frozen checks. Failures go back without test code |
| Deliver | `Succeeded`, `Completed with gaps` or `Delivered with failures`. Never merged |

| Option | Meaning |
|---|---|
| `scope=core\|all` | Which preset is ticked at the start (default `core`: dropping features is part of the saving) |
| `carry=auto\|PATHS` | Files kept byte for byte, not counted in the size change |
| `untested=keep\|rewrite\|drop` | A feature that cannot be verified here: keep its code (default), rewrite it unproven, or leave it out |

For Rust it prepares no environment; the toolchain is the machine's.

### What it reports (the authors' numbers, not measured here)

| Set | Size change | Checks | Mean cost, time |
|---|---:|---:|---|
| 9 Python repos, all features (Claude Fable 5.2) | −45.3% | 715/715 | $126.86, 1h15 |
| 14 more repos, 7 languages, half with features dropped | −58.8% | 603/603 | $168.78, 3h12 |

| Their repo | Source tokens (measured by me, today's HEAD) | Cost, time |
|---|---:|---|
| httparse (Rust, −45.7%) | 21k | $59, 56 min |
| requests | 49k | $122, 1h16 |
| click | 102k | $102, 57 min |
| detectron2 | 842k | $469, 3h20 |

Agents used 36.5% fewer tokens to understand and 35.1% fewer to run the rewrite, measured on
detectron2 only.

## 3. Fit for wsx

Tokens (`cl100k_base`, as nanolize counts) at `1f326968`: tracked files in `crates/` and `scripts/`
without tests (also `#[cfg(test)]` items), `vendor/`, the vendored `lovely-mermaid` and the generated
Ghostty bindings.

| Part | Source tokens | Test tokens | Tests |
|---|---:|---:|---:|
| `wsx` | 459,813 | 208,413 | 524 |
| `wsx-core` | 391,507 | 80,781 | 239 |
| `wsx-web/web` | 179,668 | 3,126 | 16 |
| `wsx-web` (server) | 110,994 | 1,242 | 4 |
| `wsx-daemon` | 103,131 | 71,404 | 134 |
| `scripts` | 54,558 | 59,502 | not counted |
| `wsx-terminal` | 34,551 | 11,650 | 48 |
| `wsx-mermaid` | 1,186 | 11,511 | 2 |
| **Total** | **1,335,408** | **447,629** | |

Pilot part: **`crates/wsx-core/src/memory`** (34,654 tokens; nanolize's own `count-tokens` gives the
same number). It has a written contract ([memory.md](../../memory.md)) and a check that only calls
the program. `web/` is a poor pilot: 180k tokens and 16 tests.

Frozen behaviour, with today's baseline on this Mac:

| Check | Today | Time |
|---|---|---|
| `scripts/test-memory.py "target/debug/wsx memory"` (scenario `memory`) | passes; its Korean case is skipped | 23 s after an 80 s incremental build |
| `cargo nextest run -p wsx-core --test agent_memory_contract` | 4/4 | 34 s |
| Whole `nextest` suite and clippy | wsx's own task checks | not timed |

How much of `memory` these exercise is not measured. `memory` also uses `task`, `config`, `git`,
`process` and `runtime`, so nanolize would need the whole repo with `carry=` for everything else.

**If nanolize itself ran it** (estimate, scaled from the table in step 2): $60–120 and 2–4 hours with
Rust builds. All of wsx: $750 or more. This Mac has 10 GiB free and one wsx `target/` is 2.9 GiB,
too little for the several trees a run builds.

## 4. Pilot: not run

Blocked by: `/bin/ps` in the boundary; no `bwrap` outside it.

| Way around | Needs | Keeps its proof? | Cost |
|---|---|---|---|
| **Its method by hand, in a wsx task** (recommended) | Nothing new | Partly: the author can read the tests, so test files must not change | One ordinary task (not measured) |
| nanolize on a Linux machine or VM | Python 3.11+, Git, `bwrap`, a logged-in agent, Rust and Zig, about 30 GB (estimate). UTM is installed here; this disk is too full | Yes | $60–120 for `memory` (estimate) |
| Patch its `ps` call, run in a task with sandbox off | A private patched copy (untested) | No | As above |

The by-hand pilot:

```mermaid
flowchart TD
  F["Freeze: run the checks on today's code, count tokens"] --> K["Knock out: break each memory command; where no check fails, add one that only calls the program"]
  K --> R["Rewrite in a new task: spec docs/memory.md, check files may not change"]
  R --> V{"All frozen checks pass?"}
  V -- no --> R
  V -- yes --> S{"30% fewer tokens, callers included?"}
  S -- yes --> L["Review for lost behaviour, land, take the next part"]
  S -- no --> D["Drop the branch, stop the rollout"]
```

The 30% bar is my proposal. Count the module and every changed caller, so code moved out of the
module does not count as saved.

## 5. Roll out per repo

Expected cut assumes about 40% (their full rewrites averaged 45%, mostly on Python libraries; their
one server, DeepInfer, got 20%). Costs are what nanolize itself might cost, scaled roughly from the
four repos in step 2. Test share is test tokens ÷ source tokens, not line coverage.

| Rank | Repo | Source | Test share | Expected cut | nanolize cost | Why here |
|---:|---|---:|---:|---:|---|---|
| 1 | `ir` | 199k | 35% (309 Rust tests) | ~80k | $150–350 | A command-line program: easy to check from outside |
| 2 | `wsx`, part by part | 1,335k | 34% | ~500k | $750+ in all | Largest gain; start at `memory`, leave `web/` until it has tests |
| 3 | `iam-studio`, package by package | 482k | 23% | ~190k | $300–550 | Large, thinner tests |
| 4 | `repetit` | 13k | 110% | ~5k | $35–60 | Best tested, small gain: the cheapest trial of nanolize itself on Linux |
| 5 | `kaos` | 133k | no test files | ~50k | $100–250 | Not before it has tests: nothing to freeze |

- `auwsx` (226k, 77%) is public and well tested, but its job looks like what wsx tasks now do
  (assumption). Decide whether to keep it before rewriting it.
- Other repos under `~/ws` are not listed: this repository is public.
- Before any rewrite, delete what is unused. It is cheaper and needs no new checks.

For each repo or part, the task to open:

> Rewrite `<part>` with at least 30% fewer source tokens and the same behaviour. First list the
> checks that call it from outside, run them on today's code, and add one for each command or
> endpoint that none of them would catch breaking. Commit those checks, then do not change them.
> Report tokens before and after (module and changed callers) and the checks that passed.

**Routine or workflow step?** Neither, for now. A wsx routine runs in the main checkout, outside any
task and boundary, with the project's secrets ([tasks.md](../../tasks.md) "Routines"), which is the
wrong place for a rewrite. A rewrite is also rare and costly. A task with the text above works with
every agent and needs no new code. Look again only if two pilots pay off.

## Your decisions

1. **Pilot `memory`:** by hand in a wsx task (recommended), with nanolize on a Linux machine, or not
   at all.
