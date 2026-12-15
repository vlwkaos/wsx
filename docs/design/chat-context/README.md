# A chat lead's context: start, turns, rotation, compaction

Status: measured and replayed 2026-12-15. **Verdict: build nothing yet** (see "Replay"). Owner asks: wsx 8061, 8063, 8064, 8067, 8071, 8073 ("optimize", "see if two can consolidate"). This task is the one owner of a lead's context: the start, what wsx adds per turn, rotation, compaction and per-thread focus. No other context task is open in any project. Numbers: `python3 -B scripts/chat-context-measure.py all` (no model call; this machine's chat logs and lead transcripts, last 14 days, 24 chats). Dollars use the price the logged cost implies (cache read $0.21, write $8.23, input+output $17.28 per million tokens). Published methods: [research.md](research.md).

wsx compacts, not Claude: a conversation ends and a **fresh one** starts with a handover built from the log (`handover()` in `chat_runner.rs`; `docs/tasks.md` "Chat host", "Notes budget").

## What came before, and what is different now

| Work | Found | Not done |
|---|---|---|
| #185, #189, #194 (manager continuity) | Resume is cheap only warm; a cold resume ($0.55 to $0.86) costs more than a fresh start ($0.34 to $0.44); idle rotation and a `context.md` budget followed | |
| #385, #392 (memory eval) | Records in the start gave no gain; a 150k rotation plus recall lost quality | |
| #456 (2026-11-14) | A lead-written handover ("notes", a hidden turn at 55 min, $0.06) against today's, 7 idle returns, one project, blind Sonnet judge, $15.87: **a tie**, not shipped | n=7, no tools, one project |
| #494 (thread context) | A per-thread block after the cached prefix; never built (#550 deleted threads) | the owner's condition: threads rebuilt well, without search |
| #630 | Each log entry stores its place, so a thread's rows are read by key | |

Different from #456: the log's places are data, so the handover is built **mechanically per thread** (no model call); 12 cases from 4 projects (wsx, dgv3, ir, kaos; 5 idle, 7 deploy) instead of 7 idle ones of one; each case runs the **next 3 owner messages**, not one; the start is pruned in the same arm. The lead-written prose is **not** rerun: #456 measured it, and its cost here ($0.07) matches #456's ($0.06).

## Research (eval-backed only; full table, drops and judgement in research.md)

| Method | Benchmark, baseline | Quality | Tokens or cost | Prompt cache | Fits |
|---|---|---|---|---|---|
| Observation masking (JetBrains, 2508.21433) | SWE-bench Verified, 5 models; raw agent, summarization | matches or beats summarization | halves cost | rewrites from the first mask | yes: our context is tool output |
| Context editing + memory tool (Anthropic) | internal and 100-turn search, self-reported, baseline undefined | +29%, +39% with memory | −84% tokens | **invalidates the cached prefix** (docs; `clear_at_least`) | yes, in big batches |
| SWE-Pruner, Squeez | SWE-bench Verified; SWE-bench interactions (618) | success kept or up; recall 0.86 | −23–54%; −92% | at insertion: prefix untouched | yes: a filter on a read |
| Last-5 pruning (2606.10209) | 50-task expense benchmark, GPT-5, full history | complete 71.0% → 79.0% (91.6% with summaries) | tokens 1.48M → 0.54M | not stated | yes |
| ACON, ReSum | AppWorld, OfficeBench; ReAct | kept or better; +4.5% | peak tokens −26–54% | rewrites the prefix | partly |
| Mem0 (LoCoMo) | full context, RAG | +26% relative | −91% p95 latency, over 90% fewer tokens | retrieval into the turn: prefix untouched | yes: memory records, per-thread rows |
| AgentFold, Context-Folding, MEM1 | BrowseComp; deep research, SWE; multi-hop QA | 36.2% / 47.3%; matches ReAct; 3.5× | context 10× / memory 3.7× smaller | rewrites | no: they need a trained agent |

Dropped without numbers: Claude Code and Codex compaction, Anthropic's context-engineering post, MemGPT and A-MEM (no number on the abstract page), the LLMLingua family (single-turn). The numbers come from abstract pages, not full papers. **No paper prices a cache write at 40 times a read** (ours: $8.23 against $0.21), so a token count overstates what clearing saves: a token cleared after its write saves only the later reads.

## Measured sources

| Where the context comes from (73 conversations of 3+ turns) | Share |
|---|---:|
| Tool results (Bash 87%) and the lead's tool calls | 55.7% + 17.9% |
| Start block (decisions, context notes, answers, handover) | 11.0% |
| wsx's turn text (events, memory records, ledger) | 10% (1.5k chars a later turn) |
| Lead's text, owner's words | 4.0%, 1.2% |

| Measure | Value |
|---|---|
| What ends a conversation (99) | 75 deploys, 22 idle, 2 size (124k, 130k); 400k never reached |
| Turn cost | ordinary $0.16 (3 calls); first turn $0.39 (9.3% of $323) |
| Cost split | cache writes 48%, reads 38% |
| Old tool output | 75.6% of tool-result chars are older than 3 owner turns; an identical Read or Bash comes again for 0.1% of them (0.3% of calls) |
| Start (99 starts) | `decisions.md` cut in 16, `context.md` in 33; 93% of decisions lines are bare owner words (1,455 of 5,003 are 40 chars or less); 38.8% of the answers are 25 chars or less; 55.8% of the asks were over 3 days old |
| After a rotation | 35% of thread-bound owner messages (36 of 103) need a row older than the handover's 8 |
| Hidden handover turn | $0.07 warm, $0.82 cold (median 93k context); 99 rotations = $7 warm, $81 cold |
| What each option could save (14 days, of $323) | (a) block: costs about $1; (b1) clear old results after the fact: up to $59, and each clear rewrites the prefix; (b2) keep tool output out: up to $87; (c) 150k limit: +$7; (d) half the start: $14.6 |

Already in the host: Bash output is capped at 8,000 characters (`BASH_MAX_OUTPUT`), and a warm small conversation takes changed instructions as a message instead of rotating.

## The handover that was tried (H1)

One section for each open thread (a row in the last 3 days, at most 4, and the thread of the owner's message): its root and its last 4 rows read by key, then the main chat's last 4 rows, in place of today's last 8. In the start: the bare decisions lines out, and the answers kept only when the ask is under 3 days old or the answer quotes it. A median 5.6k characters smaller (up to 12k); in 2 of 12 cases (90, 393) the thread blocks outweigh what was cut and the start grows by 0.5k and 1.5k. Written by code from the log; no model call.

## Replay (12 real rotations, spend $19.24 of the $30 cap)

`python3 -B scripts/chat-context-measure.py replay --run --cap 28 --out <file>`; `--report <file> <rejudge file>` prints the table. Each case: the chat's real first turn text and instructions at the rotation (H0 today's, H1 above), then the owner's next 2 logged messages, Opus 5.5 at high effort, Read/Glob/Grep in an empty folder (**no Bash: the lead cannot run `wsx chat ledger`**), judged blind by Sonnet against the logged reply and the owner's reaction: facts 0-2, right thread 0-2, minus 1 for re-asking a decided question. Estimate stated before running: $20; actual $18.12 for the cases and the first judge, $1.12 to judge the same replies again with other labels.

| case | cause | H0 | H1 | H1 − H0 | judge 2 | $ H0 / H1 | start chars H0 > H1 |
|---|---|---:|---:|---:|---:|---|---|
| 6474 wsx | idle | 4.00 | 3.33 | −0.67 | −0.67 | 0.83 / 0.72 | 36615 > 24618 |
| 7183 wsx | idle | 3.33 | 3.33 | 0.00 | −1.00 | 0.92 / 0.90 | 37579 > 28148 |
| 6573 wsx | idle | 2.33 | 3.33 | +1.00 | +1.00 | 0.93 / 0.63 | 38835 > 27290 |
| 8022 wsx | idle | 3.00 | 3.00 | 0.00 | +0.33 | 0.79 / 0.68 | 35137 > 27701 |
| 7964 wsx | idle | 2.67 | 4.00 | +1.33 | +1.00 | 0.99 / 0.78 | 39765 > 34240 |
| 76 dgv3 | deploy | 3.33 | 4.00 | +0.67 | +0.33 | 0.50 / 0.50 | 6810 > 6142 |
| 712 ir | deploy | 2.67 | 2.33 | −0.33 | −0.67 | 0.52 / 0.47 | 18315 > 11756 |
| 90 dgv3 | deploy | 3.00 | 3.33 | +0.33 | −0.33 | 0.55 / 0.61 | 5576 > 6059 |
| 372 kaos | deploy | 2.33 | 4.00 | +1.67 | +1.00 | 0.59 / 0.77 | 14074 > 13683 |
| 667 ir | deploy | 3.00 | 3.33 | +0.33 | +0.33 | 0.58 / 0.54 | 15424 > 9677 |
| 393 kaos | deploy | 3.67 | 3.33 | −0.33 | +0.33 | 0.80 / 0.79 | 13841 > 15313 |
| 778 ir | deploy | 3.33 | 3.00 | −0.33 | 0.00 | 0.67 / 0.68 | 20314 > 16333 |

| | Judge 1 | Judge 2 |
|---|---|---|
| Mean H1 − H0 (0-4 a reply) | +0.31 (95% bootstrap −0.08 to +0.69) | +0.14 (−0.25 to +0.50) |
| H1 better / worse / equal | 6 / 4 / 2 | 7 / 4 / 1 |
| Mean facts H0 → H1 | 1.28 → 1.49 | |
| Re-asked a decided question | H0 1 of 36, H1 0 of 35 | |
| Cost a case (three turns) | H0 $0.72, H1 $0.67 (−7%, $0.05) | |

### Verdict

**Build nothing yet.** The rule fixed before the run needed +0.3 and no re-ask loss and no cost rise: judge 1 gives +0.31, judge 2 +0.14, and both intervals include zero, so the gain is not shown. The owner's condition is "without loss": H1 is worse in 4 of 12 cases by each judge (judge 1: 6474, 712, 393, 778; judge 2: 6474, 7183, 712, 90). It is a little cheaper ($0.05 a case, about $5 over 99 rotations) and re-asked nothing. n=12 and one sample of the lead for each arm.

What the judge saw in both arms: the commonest error is a wrong claim about task state ("#677 awaits review", "no task exists yet", "not registered") that the log contradicts; H1 does not carry task state per thread either. A lead with Bash would run the ledger, so the replay under-measures a handover's real risk and cannot separate the pruned start from the thread blocks. The next experiment, if the owner wants it: add the ledger's state and revision of each task of a thread to its block, give the lead Bash with the replay's fake `wsx` (as `bench-manager.py` had), and run 12 new cases (about $20).

Not run: the replay of old tool output (b1/b2): it needs the same fake `wsx` and cold-cache cases, about $15; the offline numbers (75.6% old, 0.1% read again) are the evidence for now, and (b2) saves more than (b1) because a cleared token's write is already paid.

## Owner's choices

1. Leave the handover as it is until the next experiment (the verdict), or run it with task state in each thread block and the lead's Bash (about $20)?
2. Old tool output: replay (b2) next (a pruned read or a subagent: no prefix rewrite) for about $15, or leave it, given Bash output is already capped at 8,000 characters?
3. Decisions with their subject: have the lead's reply write a record when the owner decides (a bare "yes" is 93% of today's lines), whatever the replay says, since it is free and a rule stays findable?
4. Keep `rotateTokens` at 400k (nothing reached it in 14 days).
