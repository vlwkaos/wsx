# nanolize by hand on `memory` (task 624, 2026-12-09)

The pilot of the [nanolize](https://github.com/NVlabs/nanolize) method on
`crates/wsx-core/src/memory`, with [memory.md](../memory.md) as the spec.

## Verdict: no go

**The rewrite passes every frozen check and cuts 21.2%; the bar is 30%.** wsx does not roll the
method out to other parts or repos. The new checks stay; the rewrite is not kept.

| File | Before | After |
|---|---:|---:|
| `backend.rs` | 6,027 | 4,423 |
| `index.rs` | 6,462 | 5,257 |
| `ir.rs` | 4,149 | 3,246 |
| `manage.rs` | 7,593 | 5,725 |
| `mod.rs` | 109 | 87 |
| `record.rs` | 1,403 | 1,145 |
| `start.rs` | 1,636 | 1,275 |
| `store.rs` | 7,275 | 6,141 |
| **Tokens** | **34,654** | **27,299** (−7,355; 10,397 needed) |
| of them code | 27,381 | 24,247 (−11%) |
| of them comments | 7,273 | 3,052 (−58%) |
| Lines | 3,784 | 3,031 |
| Changed callers | | none |

Checks on the rewrite: `cargo fmt`, build, `clippy -D warnings`, the whole `nextest` suite and the
`memory` scenario all pass (`wsx task check-run 1 2 3 4 memory`); no check file changed.

### What stopped it

- **Little was spare.** What went: a `Backend` trait over three types, own copies of the open, lock,
  append and remove helpers, repeated record and hit building, public items no caller used.
- **The rest is behaviour** that [memory.md](../memory.md) asks for (two engines, an external
  backend, transcript search, the notes views, the deletion rule), and this pilot drops no feature.
  nanolize counts dropped features as saving.
- **Over half the cut is comments.** Deleting every comment would reach 30.03%, 10 tokens over the
  bar. That measures the comments, not the design, so it was not done.

### What the checks did not hold

Reading the rewrite, three differences passed every check: some I/O error messages read otherwise,
the search digest's append now syncs to disk, and exactly equal scores can order otherwise when a
backend repeats a slug. A frozen check proves only what it exercises.

The rewrite is the commit "memory: the pilot's rewrite" of task 624, reverted by the next one.

## Freeze (at `96e41917`)

Tokens: `cl100k_base` (tiktoken 0.12.0) over the whole files; the module has no `#[cfg(test)]`.

| File | Tokens | of them comments |
|---|---:|---:|
| `backend.rs` | 6,027 | 1,214 |
| `index.rs` | 6,462 | 1,315 |
| `ir.rs` | 4,149 | 854 |
| `manage.rs` | 7,593 | 1,810 |
| `mod.rs` | 109 | 38 |
| `record.rs` | 1,403 | 363 |
| `start.rs` | 1,636 | 397 |
| `store.rs` | 7,275 | 1,282 |
| **The part** | **34,654** | **7,273** |

**The bar:** 10,397 tokens net (30% of the part) must go, counting the part and every change in a
caller, so code moved out does not count as saved.

Checks on the unchanged code:

| Check | Result |
|---|---|
| `scripts/test-memory.py` | passes (the Korean case with the owner's own preprocessor is skipped) |
| `agent_memory_contract` | 4/4. It tests `integration::memory` (the transcript reader), **not this part** |
| wsx `chat_search`, `private_chat` | the 4 tests that start no sandbox of their own pass; the others run in the task's checks |

The part had no unit test and no integration test of its own.

## Knock-out

Each of the 11 commands, each public function and some inner rules (65 in all) was switched off in
turn, in a temporary build, to answer nothing. **13 passed every check:**

| Broke unnoticed | Check added |
|---|---|
| Refusing a rule to an agent without the owner's word (2) | `test-memory.py` |
| Capture of a landed task as a fact (2) | `test-memory.py` |
| A task's result in search, the newer replacing the older (2) | `test-memory.py` |
| A note's date, a message's quote, the owner's `ko` preprocessor (3) | `test-memory.py` |
| Capture for another project, handoff notes, landed commit, deletion at a land, rules handed back (4) | `crates/wsx-core/tests/memory.rs` |

`test-memory.py` also gained asserts for refusals, ties, several scopes, undated rules and loose
backend hits. With them, all 65 are caught. From the commit that adds these checks on, no check
file changes.
