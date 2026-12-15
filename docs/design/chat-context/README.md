# Chat context: what the lead needs, and what fills it

Status: design and measurement, 2026-12-15. No product code. Owner ask: wsx 8061, 8063 ("design one for dynamic context management"; earlier: search-based context focusing). Every number comes from `python3 -B scripts/chat-context-measure.py all` (no model call, read-only, this machine's chat logs and lead transcripts, last 14 days, 24 chats). Models and prices: the dollar figures use the price the logged `usage.cost_micro_usd` implies (least squares: cache read $0.21, cache write $8.23, input+output $17.28 per million tokens), not a price list.

History this builds on: #392 memory eval (records in the start gave no gain; a 150k rotation plus recall lost quality), #494 thread context (option (a) below, accepted on the condition that threads are rebuilt well; never built, #550 deleted threads), `manager-idle-written-handover` (ships only if a replay beats today's clip), and #630 (each log entry stores its place, so a thread's rows are read by key, not found by search).

## What fills a lead's context

73 lead conversations of 3 or more turns (281 one- or two-turn sessions left out), 1,090 turn texts. Characters; an image counts as 1.5k tokens.

| Source | Share | Note |
|---|---:|---|
| Tool results | 55.7% | Bash 87%, Read 10% |
| Lead's tool calls | 17.9% | |
| wsx events in the turn text | 5.2% | 1,547 chars per later turn with memory records and ledger |
| Start: decisions, owner's answers, context notes, handover | 11.0% | first call 27k tokens (p90 31k) |
| Lead's own text | 4.0% | |
| wsx memory records, ledger, the rest | 5.0% | |
| Owner's words | 1.2% | |

The lead's own tool use is 74% of what it carries; wsx's additions after the start are 10%. Growth is 11k tokens a turn (p90 21k). The 5de3d989 split agrees (tool results 55%, tool calls 20%).

| Per turn and start (24 chats, 1,014 replies, $322) | Value |
|---|---|
| Ordinary turn | $0.16; writes 5k, reads 242k tokens; 3 model calls (p90 14) |
| First turn of a conversation | $0.39; writes 33k; 9.3% of all cost |
| Cost split | cache writes 48%, cache reads 38% |
| Context | median 97k, p90 185k, largest ended conversation 360k |
| Conversation length | 10 replies (p90 31) |

| What ends a conversation | Count |
|---|---:|
| Instructions changed (a deploy) | 75 |
| Idle over 60 min | 22 |
| Past `rotateTokens` | 2 (124k, 130k; non-Claude limit 150k) |

The 400k limit was reached 0 times. **The rotation that happens is the deploy one**, and the lead is then left with notes and 8 rows.

| Thread use | Value |
|---|---|
| Owner messages in a thread | 128 of 545 (23.5%): task 97, reply 30 |
| Place differs from the previous owner message | 25.7% |
| Turn's place differs from the last turn's | 18.2% |
| After a rotation: messages with a quote or thread | 103 of 541 |
| Of those, needing a row older than the handover's 8 | 36 (35%) |
| Lead's own `thread_read` after a rotation | 112; 45 on a thread with rows from before it |

## Options

Cost is the arithmetic of the last section of the script over the numbers above: an upper bound, not a measurement.

| | Lifecycle | Cache cost | What the evidence says |
|---|---|---|---|
| (a) per-thread block in the turn text, from stored places | Added to a turn whose message has a thread or quote: the thread's rows read by key (root, quoted row, the thread's rows newest first; 1,500 tokens; open owner asks never cut; the cut names its read). Ends with the turn: nothing is stored in the conversation twice. No trigger | after the cached prefix, so no write of the prefix again; about $1 over 14 days | Covers the 35% of bound messages that need an older row after a rotation. Small, safe |
| (b) tool output out of the conversation (a subagent reads and returns a summary; or a read keeps its head and a path) | When a Bash or Read result passes a size, the lead gets the summary and a path to the full text. Ends with the conversation | removes writes and reads: up to $87 of $322 if half of the tool tokens go (minus the summarising calls) | The biggest lever: tool results and calls are 74% of context. Risk: a summary loses the line the lead needed |
| (c) smaller `rotateTokens` with a written handover and per-thread blocks | A hidden turn writes the handover before a rotation at 150k | 30 of the 60 ended conversations passed 150k; each would end once more: +$7 in starts | Not supported: 400k is reached 0 times, half of all conversations pass 150k, and #392 lost quality at 150k. The handover is worth having for the 75 deploy rotations, not for a smaller limit |
| (d) smaller start: decisions and answers read on demand | Start block 11% of context drops to a pointer and the notes' index | at most $14.6 over 14 days (4.5%) | Small; the first turn costs $0.39 against $0.16 and happens 60 times. Quality risk: #392 found records in the start gave no gain, which argues the start can shrink, but the decisions are the owner's rules |

## Recommendation

1. **(a) first**: it fixes a measured miss (35% of bound messages after a rotation, 45 `thread_read` calls) for about $1 in 14 days, and it is read by key, so the owner's condition from #494 (search rebuilds the thread) is met without search.
2. **(b) next, measured by the same replay**: it is where the money is, and it is the only option that attacks what grows the context.
3. **Handover, not a lower limit**: write the handover (c, without the smaller limit) only for the 75 deploy rotations, and only if the replay below shows it beats today's clip.
4. **(d) last**: small saving, rule text moves out of sight.

## Experiment (fixed before any run)

12 real past turns from the logs, picked by the script's rotation and switch data before anything runs: 4 first turns after a rotation (messages with a thread or quote needing a row older than the handover), 4 thread switches (place differs from the previous turn), 4 old-thread questions (the lead later did a `thread_read` on that thread). The first replay compares two arms, one conversation each, on the logged turn text and the real start block at that moment:

- **A, today**: start block, handover of the last 8 rows, the logged turn text.
- **B, (a)**: A plus the thread block built from the log by key at that moment.

Quality, blind and shuffled: a judge model scores 0 to 2 whether the reply uses the right thread's facts, given the logged reply, the owner's next message (a correction means the reply was wrong) and the thread's rows. A count says how many ids and task numbers in the reply belong to the thread and how many to another thread. Cost: `usage` of each call at the implied price above, and the tokens the block adds.

- **Spend cap: $20** for the replay and the judge (about 24 calls at $0.40 plus the judge); the run stops at the cap and says so.
- **Decides**: B is built if its mean score on the switch and old-thread turns is at least 0.3 above A's, it is not worse on any rotation turn, it uses no more other-thread facts than A, and its cost is at most $0.05 more a turn. Else nothing is built. (b) gets its own replay in the same manner, on whole conversations: the cost of the summaries against the saving, and the same score on the old-thread turns.

## Owner's choices

1. Build (a) after the replay, as the recommendation says, or build it without the replay since it costs about $1 in 14 days?
2. Run (b)'s replay next? It has the saving and the quality risk.
3. Write a handover for deploy rotations (75 in 14 days), or keep the clip of the last 8 rows?
4. Keep `rotateTokens` at 400k (it was reached 0 times) or lower it for chats outside Claude?
5. The replay's spend cap of $20.
