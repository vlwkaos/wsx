# Fold the items under the terminal chat with `-`

Built (wsx 6885, agreed in wsx 6913); the contract is [tasks.md](../../tasks.md) "TUI". The `now-*` pictures are from before it, the `proposal-*` ones from the build.

## What was under the chat

The block is `item_lines` (`crates/wsx/src/ui/task_chat.rs`), nothing else. Fixture: one working task, one ready, one that asks, 12 To check items on five landed tasks.

- The working task is **not** in it.
- It lists one `asks you` row per task that waits for you; a landed task with To check items is such a row (`check 3 things`). Approvals, approved actions waiting for a land and open questions are rows too.
- The To check items themselves show only in their task's thread.

| 80 columns | 160 columns |
|---|---|
| ![](now-chat-80.png) | ![](now-chat-160.png) |

In a task's thread: ![](now-thread-80.png)

## Folded and open

| | 80 columns | 160 columns |
|---|---|---|
| open (`(-)fold`) | ![](proposal-unfolded-80.png) | ![](proposal-unfolded-160.png) |
| folded (`(-)show`) | ![](proposal-folded-80.png) | ![](proposal-folded-160.png) |

In a task's thread, folded: ![](proposal-thread-folded-80.png)

```mermaid
stateDiagram-v2
  [*] --> Open: first time a chat opens
  Open --> Folded: "-" (chat has the keys)
  Folded --> Open: "-", a click on the line, or a link to a To check item
  Folded --> [*]: wsx chat ends
  Open --> [*]: wsx chat ends
```

- The line: `▸ 2 ask you · 12 to check  (-) show`, then `approvals` and `wait to land` when there are any; a part with 0 is left out. `to check` counts items, as the heading does.
- It is in the attention colour while something needs you; muted when only approved actions wait for a land.
- Folded, no key acts on a hidden row: `p` `f` `r` `y` `n` `d` `Tab` and `Enter` on an item do nothing to it.
- In the message line and the find, `-` types a dash. Session mode's `-` (split) is another mode.
- Remembered per chat (its threads too) until `wsx chat` ends; no file. Starts open.

**Web:** it has no such block. The same things are behind the *For you* pill by the message box, closed until tapped ([web-client-tasks.md](../../web-client-tasks.md) "Project screen"). Nothing to change there.

## Verified

`a_dash_folds_the_chats_items_to_their_counts` (`app/tests.rs`): the count line replaces the rows, `y` and `Tab` act on nothing, `-` in the message line types a dash, the chat keeps its fold, a click shows the items. `render.mjs proposal` presses the same keys in a real PTY and reopens the chat.

Pictures: `cargo build -p wsx -p wsx-daemon && node docs/design/tui-items-fold/render.mjs proposal`. `now` needs a build from before the fold (f3d86b06).
