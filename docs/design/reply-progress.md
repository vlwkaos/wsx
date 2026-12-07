# Reply and progress (task 604: built)

Decided by the lead from the owner's words (6685: the main chat piles up too fast and reads as verbose): after a turn the progress lines are hidden, with no muted line under the reply; they stay in the log as `Agent` events. The typing bubble leaves out the lead's name only when the lead's own bubble is the chat's last row, with no other speaker's row between (`leadSpeaksLast` in `web/bubbles.js`, tested in `tests/typing.test.mjs`: joined, and not joined after an owner message, also one still sending). The mockup shows both: "turn done" (the owner wrote after the reply: name stays) and "lead's bubble is the last row" (joined).

Mockups: [web 390 px dark](reply-progress/web-390-dark.png), [light](reply-progress/web-390-light.png), [TUI 80 columns](reply-progress/tui-80.png); sources `web.html`, `tui.html`, `mock.css`, `render.mjs`.
Counts: `analysis/analyze.py` (it reads the owner's chat logs and Claude's session transcripts, not run by any check).

## Cause, one level deeper

`turn_text` (`crates/wsx/src/task/agent.rs`) joins every text block of a turn; claude (`claude.rs` `Turns::said`) and pi (`pi.rs` `said`) both call it, so one fix serves both adapters. wsx has no codex adapter. Workers: `TurnResult.text` is also a worker's summary/`say`, so the same function feeds them; the rule below is safe there too (a worker's last block stays).

**Progress is already stored.** Every text block and tool step the agent writes is also logged live as `ChatEvent::Agent { text }` (`on_agent`, chat_runner.rs), clipped to 200 characters (`LINE_CHARS`; it was 160 before this change). They are not in the chat (`in_chat`), but the log has them. So no new `progress` list: nothing is deleted when the reply drops them from its text. Only the clip must not lose words (below).

## Which blocks are progress (write time)

A text block is progress when all of:
1. a tool call follows it in the same turn;
2. it is one line of at most 200 characters (`quiet_reply`'s limit, so one constant);
3. it holds no `> message <id>` marker line (#572 keeps its markers).

The last text block is never progress. The reply is the other blocks joined with a blank line. A turn whose blocks are all progress keeps its last one as the reply.
The progress line is clipped to 200 in `Agent` (was 160), so an Agent event holds the whole line; a long answer before a tool call (several lines or over 200 characters, the #206 case) is not progress and stays in the reply.

### Test on real turns (264 of the last 400 replies matched to their session transcripts)
Last 200 replies of each chat; 173 of iam-studio and 91 of wsx matched (the rest: transcript gone or another session).

| | iam-studio | wsx |
|---|---|---|
| replies with more than one text block | 50 | 44 |
| changed by "block before a tool call is progress" | 50 | 44 |
| changed by the rule above | 50 | 44 |
| answer text dropped (a block before a tool that was an answer) | 0 | 0 |

So 94 of 264 matched replies would change (36%); the two rules differ on none of them, because every such block in these logs is one line. A line of 161-200 characters is progress here (11 of them, e.g. "Found it: YouTube now sends an 18 KB response header block ...", "Disk is critically low (1 GB) ..."): they are findings, but the reply that follows says them again. Every block the rule drops is one line; the longest are 14 blocks of 150-200 characters, all findings or plans, none an answer. No reply lost an answer; the rule's cost is a one-line finding before a tool call that is not repeated in the reply: it stays in the log (`Agent`).
Cut tried and rejected: "every block before a tool call" (rule A). It matches the data too, but would drop #206's answer written before a tool call, so the one-line shape is the guard.

## Old logs

Old replies stay as written. A read-time cut was built and removed: text alone cannot say where progress ends (a first-line rule would change 205 of 400 replies and be wrong on 62 of 263), and the log's own lines match only by clipped text, a heuristic run on every read. Write time (`turn_text`) is the fix.

## Two folds, one text

`turn_events` quiet (`quiet_reply(&text)` in `on_result`) judges the written reply, which was "progress + answer" (two lines, so never quiet): the lead's own work after events showed as a bubble. With the reply alone it is judged right. `chat::reply_row` (muted line, first sentence, memo #594) reads the stored text, which is now the reply alone for new turns; both folds see the same text.

## Where progress shows

| | now | proposed |
|---|---|---|
| bubble of a finished reply | progress glued on top | answer only; progress hidden in the chat, kept in the log (`wsx chat read`, search) |
| live, web | three dots under a repeated label | the latest progress line (one muted line, clipped) and the dots; a tool step is not shown |
| live, TUI | `Beaver (lead) is working: Bash git commit -m ...` (last step, also a command) | the latest progress line; a command only until the first line |
| label | `Beaver` again under the lead's last bubble | no label only when the chat's last row is the same lead's bubble; an owner message between keeps it |

Why hidden after the turn, not one muted line: the reply already says the outcome, and rule task-asks-one-flow says not to retell the same in two places. A folded line must say something useful; "Three blank lines before def store; trimming to two" is not useful to the owner once the commit is reported.

## Built
- `agent.rs`: `turn_text(blocks: &[Block], fallback)` with `Block { text, tool_after }`, filled by `note_blocks` for claude and pi.
- `chat_host.rs`: `ChatEvent::Agent { text, said }`; `last_line` and `activity`; `progress_line` and `LINE_CHARS`.
- `bubbles.js`: `Typing` shows the line, and no name when `leadSpeaksLast`.
- Tests: `turn_text` for #206, #572 and this capture (`stream_tests.rs`), `chat_activity.rs`, `typing.test.mjs`.
