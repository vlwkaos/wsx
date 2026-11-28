# Memory layers: one resolution per reader, kept by wsx

Status: plan, accepted 2026-11-19. Built: the `ir` engine only. What is built is in [memory.md](../memory.md).

**Owner, 2026-11-24 (overrides where it differs):** structure is injected, facts are not. A task gets the area models
its files meet (with the commit they were checked at); rules and facts come by search only. Memory is a part of wsx
that runs by itself: it cleans up, supersedes and looks up records on a robust index, and a user's own memory system
plugs in behind it. `memory recall|update|reindex` stay. The owner's own project knowledge is not this store.

**Problem.** An agent guesses why something is built as it is while a doc already says why, because nothing points it
there. **Answer.** Four layers, each with one writer, one staleness rule, one budget and one reader at one moment; wsx
writes L2 and L3 after a land, so nobody has to remember to.

## Search engine: ir

Owner 2026-11-24: build wsx's memory on `ir` at its full use, apart from the owner's skills; with this mode on, `ir`
is a dependency. Slice 1 (BM25: no daemon, no model) is built: [memory.md](../memory.md) "Search backend". wsx calls
the `ir` command; it does not link the crate (`ir-search` has `llama-cpp-2` as a hard dependency).

Open:

- `similar` stays built-in: its 0.09 threshold is measured on built-in scores, and ir's are not comparable.
- Cost of a search: each one gathers every truth and reads the corpus folder (a manifest keyed by the store log's and
  the digest's change would skip that); one sync per owner message instead of one per kind (`notes.rs`).
- Slice 2, hybrid (vectors, rerank): `ir sync` in the repo service, and a daemon that resolves collections from the
  request's config file (an ir change).
- Slice 3: frontmatter kept out of the searched text.
- Owner's call: whether `ir` replaces the external `[memory] backend` program.

## Layers

| | What | Writer, when | Stale when | Budget | Read by, at |
|---|---|---|---|---|---|
| L3 map | one screen: each area, its globs, the owner function of each concern, links to its model and docs | wsx, after a land that adds or removes a path an area covers; the owner may edit | an area's globs match no file, or a changed path matches no area | 1.5 KiB | lead: its first message |
| L2 area model | one per area: how it works, lifecycle, owner function per concern, invariants, the owner's rules, links to the docs that hold the why | the scribe, every 5 lands whose diffs meet the area's globs | `git diff --quiet <verified> HEAD -- <globs>` fails (`start::stale_of`) | 3 KiB | worker: start block, by `--files`; lead: a message that hits the area, up to 2 |
| L1 records | `rule`, `fact`, `episode` | owner, worker memo, capture | as today | per search | on demand: `wsx memory search`, `recall` |
| L0 raw | transcripts, logs, code, git | nobody | never | none | on demand: `wsx chat search`, `rg`, `git log` |

Each layer summarizes the one below and names it: an L2 line cites the record, doc or function it came from.

## How wsx keeps L2 and L3

1. **Where.** `<memory store>/areas/<area>.md` and `map.md`, written only by wsx, with the drift rule of
   `decisions.md` (a hand edit is kept as `.drift` and said once). A header holds `globs:` and `verified: <commit>`.
   Not repo files: the repo is public, and the store already has stale-by-commit. `memory.areas` of `wsx.config.yml`
   stays for a project that keeps briefs in its repo; `memory::start` reads both through one function.
2. **Who and when: a scribe, in the background, on Haiku** (`tasks.areas.model` changes it). A land never waits.
   `fold_memo` stores the records, then queues the land. After 5 lands the scribe makes one bounded call
   (`process::run_bounded`) per area the batch's diffs meet, taken from `verified`; one refresh at a time. It also
   curates the records the batch touched: merges duplicates, retires facts whose paths are gone, never rules or
   episodes.
3. **Input of a call.** The current model, `git diff <verified>..<landed> -- <globs>` cut at 24 KiB, the memos of the
   landed tasks, the area's active records. Change only what the diff changed, keep the form, cite only what was shown.
4. **Checks, one retry, a gate.** At most 3 KiB; the labels `**Owners.** **Invariants.** **Why.**`; fences closed;
   each cited path and `name()` exists at the commit. A note that fails is sent back once; a second failure keeps the
   old file, marked stale, with one line to the lead. A batch goes live only if 8 fixed questions score no lower than
   before. Stale is shown, never hidden. The size cap is the limit that binds: step 2 raises it or trims the seed.
5. No separate `distill` command: the diff and the memo are the input.

## How a request reaches its layer

| Moment | Gets | Where |
|---|---|---|
| Lead turn start | L3, then `decisions.md` newest first; not the `context.md` memo lines | `task/notes.rs` `preamble` |
| Owner message | its top record matches (built), and the L2 models of up to 2 areas it hits (a path that meets a glob, else best BM25) | `task/notes.rs` `matching` |
| Worker start | the L2 models whose globs meet `--files`, then the rules whose paths meet them; no fact records (an evaluation found no gain) | `memory/start.rs` |
| Any time | `wsx memory search`, `recall`, `wsx chat search`, `rg`, `git log` | CLI |

It replaces the `context.md` cut and its budget split (`notes.rs` `split`, `fit`): a memo is an L1 `episode`, and L3
and L2 take its place in the first message.

## Build steps

First areas: task host, check scheduling, task views, memory, chats and roles, daemon and sessions, terminal, TUI, CLI,
web server, web client, scenarios and CI, deploy and release. Step 1 sets their globs against `rg --files`. Each result
states lines added and removed and what it deleted.

| # | Step | Proof |
|---|---|---|
| 1 | The area file (header, store folder, drift), `memory::start` reads it and `memory.areas`; `wsx memory area list/show`; seed the areas | `scripts/test-memory.py`: `wsx memory start --files <path>` shows the model; a later commit marks it stale |
| 2 | The scribe behind `fold_memo`: queue, batch of 5, call, check, retry, gate, write, curation; the size cap decided | `scripts/test-task.py` with a fake model: 5 lands make the model fresh; a failing fake leaves the old file stale |
| 3 | L3 and hit models in `preamble` and `matching` | the fake lead's first prompt holds L3 and the hit model; bytes before and after |
| 4 | Measure the real cost of 5 lands | ledger rows against the $0.15 threshold |
| 5 | Delete the `context.md` split and its budget; a check that every design doc is in an area | scenarios `task`, `memory` |
| 6 | Replay a real "why" question: does the lead's answer reach the doc that says why | answer, cost under $3 |

Steps 1 to 3 only add, so step 5 carries the deletion and waits for steps 4 and 6 to show the layers work.
