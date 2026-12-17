# Sent or received between two leads (task 638)

_The pictures this page showed are in the threads of tasks #638 and #650._

_Changed in #707 (wsx 8611): one card for each exchange, `with <chat> · <n> messages · <first>–<last>`; both directions join and each message says its way under it. The text below is the first design._

A message between this chat's lead and another chat's lead says which way it went. The owner picked option A (wsx
7533, "showing from / to is good"), with the direction in words: each direction is its own card, headed
`from <chat> · <n> messages` when that chat wrote and `to <chat> · <n> messages` when this lead did, with the other chat's
name in its peer colour. "Talked to" is gone. A run splits where the direction changes. The folded card's preview
names its writer in the writer's colour. Opened, each message is the same `Name: text` line with the whole text, no
bubble and no `(lead)` label in the card (task 650, after wsx 7633, "the folded one is just cleaner"). Every lead has
one of the five peer colours from its project, this chat's own lead too (Beaver is violet here, in the card and in its
own bubbles); the owner's accent is the owner's only.

The case is iam-studio's main chat: Rowan (wsx's lead) wrote to Beaver (this chat's lead), then Beaver wrote to wsx.

| | folded | opened |
|---|---|---|
| web 390 px, dark | folded-dark-390.png | opened-dark-390.png |
| web 390 px, light | folded-light-390.png | opened-light-390.png |
| TUI 80 columns | tui-folded-80.png | tui-opened-80.png |

## Where it lives

| | |
|---|---|
| the tag and the split | wsx-core `task::chat` `talk` (`from`/`to` by who wrote) and `push_row` (a run joins only when the chat and the tag match); test `crates/wsx-core/tests/chat_rows_talk.rs` |
| web | `TalkLine` and `TalkSaid` in `bubbles.js` (head, count, `Name: text` folded and opened), `leadColor` (the project id modulo five), the talk rules in `app.css` |
| TUI | `muted_lines` in `ui/task_chat.rs`: the head with the name in the peer colour, opened messages as `Name: text`, `theme::Leads` for every name (a peer chat resolves to its project, as the web's `chatPlace`) |

`python3 -B docs/design/peer-talk/capture.py` builds wsx, stages the two projects under `.work/pt` and takes the
pictures again: the web by real presses (`capture.mjs`, which fails when a head is not `from wsx · 1 message` /
`to wsx · 1 message`, when the page says `Talked to`, when the two writers share a colour, or when the design lint
errors) and the TUI by keys (`]` steps to a card's Show, Enter opens it), whose screen `check_tui` asserts: both heads with their count, no `Talked to`, the names in the peer colour (the lead's own in its colour, not the accent), each message as `Name: text`. Chrome needs `--no-sandbox` inside the task
boundary; `capture.py` writes the wrapper itself.

Before (task 638's opened card, nested bubbles under `Name (lead)` labels, Beaver plain text):
before-opened-dark-390.png before-tui-opened-80.png

The typing mark and the Threads list (task 650): `docs/design/thread-list/built/before-chat-replying-390.png` (three dots in
the header, the thread bar and the replying line) against `chat-replying-390.png` (one dot); `before-threads-390.png`
against `threads-390.png` (an unread row is told by weight, not by a dot).
