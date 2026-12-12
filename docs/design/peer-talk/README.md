# Sent or received between two leads (task 638)

A message between this chat's lead and another chat's lead must say at a glance which way it went. Today both
directions have the card head `Talked to wsx`, and one card holds both (wsx-core `talk_row` in `task/chat.rs`,
`TalkLine` in `bubbles.js`). The case below is iam-studio's main chat: Rowan (wsx's lead) wrote to Beaver (this
chat's lead), then Beaver wrote to wsx.

Colours today: the other chat's name has one of four `color-peer-N`, chosen by its project (`peerColor`). This chat's
lead is the manager colour, plain text, so on the web only the other chat's name carries colour. The TUI already gives
the peer gold and this lead teal. The pictures add no token.

**Pick: A.** It keeps the owner's 11-22 fold (the other chat's name in its colour, an arrow, `<n> messages`, "Talked
to" gone) and adds the direction: the arrow, and one card per direction instead of one card for a run of both. Opened,
each message is a real bubble under its writer's name (Rowan in the peer colour, Beaver in the manager colour). B shows
every message and says its way in a tag, but it drops the fold: a long exchange with another chat fills the log with
bubbles when one line each would do.

| | A: a card per direction (recommended) | B: bubbles, no card |
|---|---|---|
| Folded | `← wsx · 1 message` (received), `→ wsx · 1 message` (sent); the preview starts with the writer's name in its colour | none |
| Opened | each message a bubble, its writer's name over it | always: `from wsx` / `to wsx` tag in the box, writer's name over it |
| Long exchange | one line per run | one bubble per message |
| Change | `talk_row`: the tag per direction and runs split by direction (`push_row` joins by peer and direction); `TalkLine`: preview always names its writer, opened messages as `Frame` bubbles (a small CSS rule for bubbles inside the card, `MOCK_CSS` in `capture.mjs`); TUI `muted_lines` the same | no card: a talk row becomes message rows with a `from`/`to` tag; `RowKind::Talk` and `TalkLine` go |

| picture | A | B |
|---|---|---|
| web 390 px, dark | ![](built/a-folded-dark-390.png) ![](built/a-opened-dark-390.png) | ![](built/b-bubbles-dark-390.png) |
| web 390 px, light | ![](built/a-folded-light-390.png) ![](built/a-opened-light-390.png) | ![](built/b-bubbles-light-390.png) |
| TUI 80 columns | ![](built/tui-a-folded-80.png) ![](built/tui-a-opened-80.png) | ![](built/tui-b-bubbles-80.png) |

A's web pictures show the cards folded, then opened. Not decided here: whether a talk row that mixes directions in
one run (the other chat wrote twice, then this lead answered) splits at each change. The pictures assume it does.

## Pictures again

Chrome needs `--no-sandbox` inside the task boundary, so give `CHROME_BIN` a wrapper that adds it:

```sh
printf '#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n' > .work/chrome-nosandbox
chmod +x .work/chrome-nosandbox
WSX_TEST_WORK=$PWD/.work CHROME_BIN=$PWD/.work/chrome-nosandbox node docs/design/peer-talk/capture.mjs
```

`capture.mjs` builds the pages from the real `app.css` and `themes/default/theme.toml`, runs the design lint on the
dark web pages, and fails when a card head lacks its arrow, Rowan and Beaver share a colour, or a page scrolls
sideways. The TUI lines are checked to fit 80 columns.
