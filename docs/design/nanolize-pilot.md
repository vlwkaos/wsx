# nanolize by hand on `memory` (task 624, 2026-12-09)

The pilot of the [nanolize](https://github.com/NVlabs/nanolize) method on
`crates/wsx-core/src/memory`, with [memory.md](../memory.md) as the spec.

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
