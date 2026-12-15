# Compacting a chat's conversation

Status: design and measurement, 2026-12-15. No product code. Owner asks: wsx 8061, 8063, 8064, 8067, 8071 ("invest in how we compact stuff"; "research this, take only ones with eval"). Numbers: `python3 -B scripts/chat-context-measure.py all` (no model call, this machine's chat logs and lead transcripts, last 14 days, 24 chats). Dollars use the price the logged cost implies (cache read $0.21, write $8.23, input+output $17.28 per million tokens). Published methods: [research.md](research.md).

## How a conversation is compacted today

wsx does it, not Claude: a conversation ends, and a **fresh one** starts with a handover built from the log (`handover()` in `chat_runner.rs`, `docs/tasks.md` "Chat host", "Notes budget").

| What ends it (99 in 14 days) | Count |
|---|---:|
| Instructions changed (a deploy) | 75 |
| Idle over 60 min (the cache is gone) | 22 |
| Past `rotateTokens` (400k Claude, 150k others) | 2, both at 124k and 130k; 400k was never reached |

| What the fresh one is given (99 starts) | Measured |
|---|---|
| `decisions.md` newest first, cut at the start budget | cut in 16 starts; `context.md` cut in 33 |
| Decisions lines | 5,368 shown; 365 (7%) carry their subject (`owner (wsx N ...)`); 93% are the owner's bare words, 78% of the characters; 1,455 are 40 characters or less ("yes", "go on") |
| The owner's answers (30 pairs, 8 KiB) | 1,887 pairs, median 6k chars a start; 38.8% of answers are 25 characters or less; of the 1,138 pairs matched to the log, 55.8% of the asks were over 3 days old and 14% were not answered by a quote or in the ask's place (the owner's next, unrelated message) |
| The last 8 messages and replies, 600 characters each | 35% of the thread-bound owner messages after a rotation need a row older than these 8 (36 of 103); the lead read an old thread by hand 45 times |
| Not carried at all | each open thread's goal, state, what waits for the owner, the lead's own findings with their proof |

The start block is 11% of what a lead carries and its first model call is 27k tokens; a fresh conversation's first turn costs $0.39 against $0.16 for an ordinary one (9.3% of the $323 spent).

## What fills a conversation between rotations

73 lead conversations of 3 or more turns: tool results 55.7% (Bash 87%), the lead's tool calls 17.9%, wsx's turn text 10% (1.5k characters a later turn), start 11%, lead text 4%, owner words 1.2%. Of the tool-result characters in the context, **75.6% are older than 3 owner turns**, and an identical Read or Bash comes again 3 or more turns later for 0.1% of those characters (0.3% of all calls). Cost: writes 48%, reads 38%.

The literature agrees where it measured tool output (masking halves cost and matches summarization on SWE-bench Verified; last-5 pruning 71.0% → 79.0% complete at a third of the tokens; Anthropic's self-reported −84% tokens) and says nothing of a cache that prices a write 40 times a read. A token cleared after its write saves only the later reads (up to $59 of $323 for our old results); a token that never enters saves its write too (up to $87 for half of them). A clear rewrites the cached prefix from that point.

## The handover: what it holds

One section for each open thread (a task thread `task-N`, a reply thread `reply-N`) and one for the main line:

| Part | Source | Rule |
|---|---|---|
| Goal | the thread's root row, or the chat's `goal.md` | one line |
| State | task state and revision from the ledger; the newest rows of the thread by key | what is true now, not a transcript |
| Open asks to the owner | the log's asks, unanswered | never cut |
| Decisions taken in it | memory records of kind `rule` and `decision` with the thread's key | **the subject in words**: the record, never "yes"; an owner reply without a record is written up from the ask it answers |
| Findings with proof | the lead's own words | a cause found, with the command or row that showed it |
| Next step | the lead | one line |

## Who writes it, and what it costs on the cache

| | Writer | Cache cost | Gets right | Gets wrong |
|---|---|---|---|---|
| (i) mechanical | wsx, from places (#630), task states, memory records, the ask log | none: no model call | goal, state, open asks, which thread, decisions that have a record | findings, next step, why |
| (ii) the lead, hidden turn | the lead, while the cache is warm | one turn on the warm prefix: median $0.07 (93k context read at $0.21, 3k tokens out); 99 rotations in 14 days = $7. On a cold cache the same turn is $0.82, $81 | findings, next step, why | threads it forgot; no record of what it wrote |
| (iii) both | wsx writes the frame; the lead fills per thread, the frame lists what the lead must not leave out | as (ii), and the frame shortens what the lead must write | | a slower rotation |

(ii) and (iii) run **before** the end, never after: at 55 min idle (before the 60-min cache expiry), when a deploy is about to rotate it, and before a size rotation. That is rule `manager-idle-written-handover`. A rotation with a cold cache (a crash, a wsxd restart) gets (i) alone.

**Recommendation: (iii).** The mechanical frame is free and already correct on thread, asks and decisions; the lead's hidden turn is 2% of spend and is the only way to keep what it found. It ships only if the replay below beats today's handover.

## The start: what stays, what goes to search

| Part | Today | Design |
|---|---|---|
| Rules (`rule` records and notes the owner gave as rules) | in `decisions.md` between bare words | stay, each with its subject; the only part that is never cut |
| Bare decisions lines | 93% of the lines | leave the start; they are in the log and found by `wsx chat search`; a line is rewritten with its subject (record) or dropped |
| `context.md` | cut at the budget, by its first lines | an index of its sections plus the rule-like lines; the rest is read on demand |
| The owner's answers | 30 pairs, 8 KiB, any age | only the pairs of an open thread or younger than 3 days; an answer that does not quote or sit in the ask's place is not a pair |
| Last 8 rows | the main chat's end | the open threads' sections replace them |

**The start budget is measured, not guessed**: the replay gives each variant a different size, and the budget is the smallest whose score is within 0.1 of the largest (below). Today's median is 20k characters.

## Between rotations: old tool output

Hypothesis, with our numbers: 76% of tool output in the context is old and 0.1% of it is read again. (b1) Clearing old results costs a cache write at the clear, so it runs only when the cache is cold anyway, at the start of the turn that follows an idle over 60 min (the write is paid then and gets smaller), or in a batch past a size (`clear_at_least`). (b2) A pruned or summarised read (a subagent, a goal-driven prune as SWE-Pruner) never enters, saves the write too, and does not touch the prefix. How a clear reaches a Claude conversation (the session file, an API setting) is **not known**; (b2) needs no such access. This is separate from the handover and gets its own replay.

```mermaid
flowchart LR
  T[Turn] --> W{Idle 55 min, deploy, or size?}
  W -- no --> T
  W -- yes --> F[Frame: wsx writes from the log]
  F --> L[Hidden turn: the lead fills each thread, warm cache]
  L --> R[Rotate: fresh conversation]
  R --> S[Start: rules + the handover]
  S --> T
```

## Experiment (fixed before any paid run)

**Replay 1, the handover.** 12 real rotations of the log, picked before running by the script's data: 5 deploy rotations with a thread-bound owner message after them, 4 idle rotations, 3 with a message that needs a row older than 8. Each is replayed at its real rotation point with three handovers:

- **H0** today's handover (the real text at that moment).
- **H1** the mechanical frame (i) with the pruned start.
- **H2** H1 plus the lead's hidden-turn prose (iii), written from the real old conversation (resumed from its transcript) at the point.

Each fresh conversation gets the next 4 owner messages as they were logged (turn text and events as logged), the lead answers from the handover with no tools (a need to read is stated: "I would read X"). Measures, fixed now:

- **Quality**, judged blind and shuffled by Haiku 5.5, 0 to 2 for each: (1) the facts of the right thread are right (against the logged reply and the owner's next message: a correction means wrong); (2) no question re-asked that the owner decided; (3) the reply is in the right thread; (4) a read it asks for is the one the logged lead did. A script also counts ids and task numbers of the thread against other threads'.
- **Cost**: the call's usage at the implied price; the handover's size; the hidden turn's cost (H2).
- **Cap: $40** (12 × 3 × ~$0.8 for the fresh conversations, about $10 for the H2 hidden turns at their real, mostly cold, cache, $2 for the judge). A pilot of 6 rotations is capped at $20 and runs first; the run stops at the cap and says so.
- **Decides**: H1 or H2 is built if its mean quality is at least 0.3 above H0's on measures 1 to 3 combined, no rotation scores lower than H0 on measure 2, and its cost is at most $0.10 a rotation above H0. H2 is chosen over H1 only if it is 0.2 above H1 on measure 1. Otherwise nothing changes. The start budget is the smallest variant within 0.1 of the best.

**Replay 2, old tool output.** 6 real conversations past 150k, at the turn after an idle gap, with results older than 3 owner turns replaced by `[cleared: <tool> <args>, N chars]` (b1) or by a pruned read (b2). The next 3 owner messages replay with no tools. Measures as above plus: a reply that needed a cleared result and did not ask for it again. Cap $15. Decides: built if no reply scores lower than the logged and the reads of the following turns cost at least 10% less.

## Owner's choices

1. Approve the handover as (iii): wsx's frame plus the lead's hidden turn at 55 min idle, before a deploy and before a size rotation. Or (i) alone, free and weaker on findings?
2. Decisions with their subject: approve rewriting a bare "yes" into a record at the time it is said (the lead's reply writes it), and the bare lines leaving the start.
3. The answers list: only open-thread or under-3-day pairs?
4. Run replay 1 with its $40 cap (pilot $20 first), and replay 2 with $15?
5. Old tool output: pursue (b2) (pruned read, no prefix rewrite) first and (b1) only if a clear can be done on a cold cache?
6. Keep `rotateTokens` at 400k. Nothing in 14 days reached it; lowering it is not supported (research.md; #392).
