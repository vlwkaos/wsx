# TUI refresh: one clock

Every screen of the TUI (session mode, chat mode's Home, a chat, panels, the review) reads its sources again on one clock, `crates/wsx/src/refresh.rs` (`Refresh`). Its intervals are the `[refresh]` table ([configuration](../../configuration.md) "Refresh").

## Cause

| Symptom | First wrong state | Where |
|---|---|---|
| The chat's lead switched between "working" and "not running; a message starts it" while its host stayed busy | a status call that timed out (2 s) was taken as "no host" | `task_chat.rs` `check`/`apply` (`.ok()` on `call_socket`) |
| After `j`/`k` the preview showed the new session 0.5 s late | the preview, plugin view and selected git state were read only on the 500 ms timer, never on a move | `app/events.rs` `tick` (`fast_timer`) |
| Each screen had its own clock | `CHECK_INTERVAL` in `home.rs`, `chat_view.rs`, `task_chat.rs`; `USAGE_INTERVAL`; `panel_view.rs` `RUNNING_POLL`/`RETRY`/`REDRAW`; `review.rs` 3 s; `tui.rs` `PROBE_INTERVAL`; app `Timer` ×4 | deleted; `Refresh` replaces them |

Session dots showed no false flip in the recorded run: their only owner is wsxd's snapshot, applied in revision order.

## Measurements

`python3 -B docs/design/tui-refresh/measure.py --bin <dir>`: 20 projects with 2 idle sessions each, 3 fake agents that report working and done every 3 s, and a chat of 3000 messages whose host is a stand-in answering busy, every second answer after 2.5 s. One run each on the same Mac; raw numbers in `before.json` and `after.json`.

| | Before | After |
|---|---|---|
| Session mode, key to frame (`j k l h`, 120 keys), median / p95 | 3.0 / 9.0 ms | 4.5 / 9.7 ms |
| Session mode, key to the new session's preview, median / p95 | 518 / 623 ms | 15 / 30 ms |
| Chat mode, key to frame (`j k` on Home and in the chat, 40 keys), median / p95 | 4.7 / 25.4 ms | 3.3 / 10.4 ms |
| Lead state A→B→A with no change of the host's state (20 s) | 11 | 0 |
| Session dot A→B→A with no change of the agent's report (3 agents, 20 s) | 0 | 0 |

The frame itself was never slow; the lag was the preview's wait for its timer.

## Design

```mermaid
flowchart TD
  D[drain answers: wsxd events, reads, terminal stream] --> R{needs_redraw or a mode check?}
  R -->|yes| F[draw one frame]
  R -->|no| W
  F --> W["wait for input: answer_ms while a terminal streams or within answer_window_ms of a key, else tick_ms"]
  W -->|input| K[handle every queued input, up to input_batch: a key only moves state and sets needs_redraw]
  W -->|timeout| T
  K --> T["tick: a new selection asks Read::Selection now; Refresh::pass gives this pass's Due"]
  T --> S[each screen polls with Due and starts its read off the UI thread]
  S --> D
```

- One owner per shown state: the lead's working or not running is the host's; a late answer is no news. A session dot is wsxd's.
- A read starts on its interval or at once when asked (`Refresh::soon`): a new selection, a written store, a frame read for a selection that moved meanwhile. Only what is shown reads at once: the selected worktree's network fetch is `Read::Fetch`, which nothing asks early, so a held key starts at most one per `selection_ms`.
- Linux reads input through `/dev/tty`, which finds nothing in a zero wait, so there a frame follows each input as before.
- No key waits on I/O: every read runs on a thread and its answer comes back by channel; `crates/wsx/tests/tui_refresh.rs` holds the three checks (a late status, a host that never answers, a move onto an unseen session).
