# The lead's usage limit: what the owner sees, scenario by scenario

Owner (wsx 8140, 8142, 8151, 12-15): when the lead hits its limit, say plainly who answers and that messages wait. Pictures in `built/` are of the built code, none hand-drawn: the web ones are the real page (`python3 -B docs/design/stand-in-mark/capture.py`: an isolated wsx serving a staged chat, 390 and 1280 px, with the client's own composer and chrome); the TUI ones are the real `ui::task_chat::render` on a `TestBackend` (81 columns is the chat pane beside the Home sidebar at 120 wide, and 60x30; `tui_dump.rs` is the throwaway test that dumps the cells, `tui-render.mjs` draws them). The key-hint footer is the app's, not the chat pane's, so it is not in the TUI pictures.

| # | Owner sees | Web | TUI | Derived in wsx-core |
|---|---|---|---|---|
| 1 | The limit starts | One line over the composer (the `DeployLine` place): "Claude is limited until 14:00 · a local stand-in answers meanwhile"; header line 2 "Rowan (lead) · limited until 14:00". The log keeps the start as a note. | Same line over the input; status row under the title | `paused_until`, plus the agent name on the `limit` entry (new, optional) |
| 2 | Writes while limited | Under the owner's bubble: "12:05 · ◷ waits for the lead · limited until 14:00", in main or thread. Main chat's replying line: "⏸ Rowan · waits in thread “#680” · until 14:00" | `◷ waits for the lead · …` under the text; `↳ ◷ Rowan · waits in thread …` | `MessageState::Held` (Waiting while the newest hold entry is a `limit` with a time), `ThreadState::Held`, `Replying.held` |
| 3 | The stand-in answers | Name line "Stand-in · lfm3-1.7b", muted, hairline bubble, no icon | `Stand-in · lfm3-1.7b  12:06` muted line, no "not checked" prefix | `ChatRow.name` from `usage.model`; one reply per batch |
| 4 | Push | Title "Stand-in · lfm3-1.7b" | - | `alert_push` title from the row's name |
| 5 | Claude returns | "Claude is back" note; each superseded stand-in reply is one folded line "Stand-in · lfm3-1.7b · answered by the lead · 14:01 ›" (tap opens it) | same, Enter opens | `ChatRow.superseded_by` (a stand-in reply whose answered messages a lead reply now answers) |

## Why the same block repeated (8108-8136)
Assuming (the log is outside the boundary): `chat_runner::stand_in` runs once per owner message that arrives, 10 s apart at best, and its prompt carries the earlier stand-in replies in "last exchanges" and "say the limit in your reply". The model copies both, so each message got its own near-copy. The reply is unmarked, so `compose_reply` writes the text in the newest message's place and an empty pointer in every other place.

## Plan
- **Batching** (`chat_runner.rs`, not `STAND_IN`): a stand-in run waits until no owner message is newer than a settle time, takes every held message without a stand-in answer (`provisional_to`), lists each under `> message <id>` in the call's own text, so `compose_reply` splits the one reply per place; the limit sentence leaves the prompt (the line says it). Wording of `STAND_IN` stays with kaos #12.
- **wsx-core**: `MessageState::Held`, `ThreadState::Held`, `Replying.held`, `ChatRow.superseded_by`, stand-in `name`, a "Claude is back" row for `limit` with no time; limit note words. Tests in `crates/wsx-core/tests/chat_threads.rs`: held in main and thread, cleared by the next turn and by `limit` none; superseded after the lead's answer. `crates/wsx/tests/chat_held_turn.rs`: one reply per stand-in run.
- **Web**: `bubbles.js` draws name, held line, fold, pinned line; `tasks.js` header word; node tests. **TUI**: `ui/task_chat.rs`, `task_chat.rs` `shown_text`; render tests. **Push**: `wsx-web/src/tasks.rs`.
- Remove: the `unchecked` icon mark, `shown_text`'s "Stand-in …, not checked" prefix.

## Review findings, not yet fixed (the task is held; crates/ changes wait for the owner's approval of the look)
Found by tracing the built diff (vet, direct pass; no blind reviewer could be started from this session):
1. **Regression**: `thread::is_open` (`crates/wsx-core/src/task/thread.rs`, `YourTurn | LeadWorking`) leaves out `ThreadState::Held`, so a thread whose message waits for the limit leaves the open Threads list and its pill count (`open_count`, `open_now`, `listed`), where it was `LeadWorking` before. Fix: add `Held`, with a wsx-core test beside `chat_limit.rs`.
2. **Same cause in the web**: `tasks.js` counts `threads: turns + states("lead_working")`; add `states("held")`. `bubbles.js` `conversation` keeps a held thread whole, which is right.
3. **Residue**: the `unchecked` icon path in `crates/wsx-web/web/lib.js` has no user left.
4. TUI replying line at 81 columns cuts its end ("· unt…"); shorten its words. TUI fold keeps the time, the web fold drops it.
5. Error holds (`stopped` plus a timed `limit`) also set `Held` and read "Rowan is limited until …" (the entry has no agent). Decide the word.
6. No integration test of the batched stand-in call (settle, one reply, `> message <id>` lines) with a fake stand-in agent.
