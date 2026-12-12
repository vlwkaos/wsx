# Sent or received between two leads (task 638)

A message between this chat's lead and another chat's lead says which way it went. The owner picked option A (wsx
7533, "showing from / to is good"), with the direction in words: each direction is its own card, headed
`from <chat> · <n> messages` when that chat wrote and `to <chat> · <n> messages` when this lead did, with the other chat's
name in its peer colour. "Talked to" is gone. A run splits where the direction changes. The folded card's preview
names its writer in the writer's colour (the other chat's lead in its peer colour, this lead in the manager colour).
Opened, each message is a bubble under its writer's name.

The case is iam-studio's main chat: Rowan (wsx's lead) wrote to Beaver (this chat's lead), then Beaver wrote to wsx.

| | folded | opened |
|---|---|---|
| web 390 px, dark | ![](built/folded-dark-390.png) | ![](built/opened-dark-390.png) |
| web 390 px, light | ![](built/folded-light-390.png) | ![](built/opened-light-390.png) |
| TUI 80 columns | ![](built/tui-folded-80.png) | ![](built/tui-opened-80.png) |

## Where it lives

| | |
|---|---|
| the tag and the split | wsx-core `task::chat` `talk` (`from`/`to` by who wrote) and `push_row` (a run joins only when the chat and the tag match); test `crates/wsx-core/tests/chat_rows_talk.rs` |
| web | `TalkLine` in `bubbles.js` (head, count, writer-first preview, `Frame` bubbles), the talk rules in `app.css` |
| TUI | `muted_lines` in `ui/task_chat.rs`: the head with the name in the peer colour, opened messages under their names |

`python3 -B docs/design/peer-talk/capture.py` builds wsx, stages the two projects under `.work/pt` and takes the
pictures again: the web by real presses (`capture.mjs`, which fails when a head is not `from wsx · 1 message` /
`to wsx · 1 message`, when the page says `Talked to`, when the two writers share a colour, or when the design lint
errors) and the TUI by keys (`]` steps to a card's Show, Enter opens it), whose screen `check_tui` asserts: both heads with their count, no `Talked to`, the names in the peer colour (the lead's own in its colour), each message under its writer. Chrome needs `--no-sandbox` inside the task
boundary; `capture.py` writes the wrapper itself.
