# Home's folder headings

A folder's heading on Home was a full 44 px row with an uppercase, bold label. It is now a small
muted label in the label size, in regular case, with the fold arrow at the label's size. The rows
under it and the fold behaviour are unchanged; the change is CSS only (`.folder-head` and
`.folder-toggle` in `crates/wsx-web/web/app.css`).

The heading is drawn 24 px high in the list: one 12 px line and 4 px each side. The button's box is
32 px high (padding, taken back by a negative margin), so the tap area costs no visible space. It
is not 44 px: that would reach 10 px into the chat rows above and below and take their taps. The
design lint's touch rule asks 44, so `button.folder-toggle` has a reasoned entry in
`scripts/design-lint-keep.json`.

Measured from the page (`getBoundingClientRect` of `.folder-head`; `built/*-measure.json`):

| | heading row | button (tap area) | label |
|---|---|---|---|
| before | 44 px | 44 px | 12 px, weight 600, uppercase |
| after | 24 px | 32 px | 12 px, weight 400, as typed |

Web Home at 390 px with two folders (Later folded, with its unread dot) and chats of no folder:

| | before | after |
|---|---|---|
| dark | ![](built/before-dark.png) | ![](built/after-dark.png) |
| light | ![](built/before-light.png) | ![](built/after-light.png) |

`python3 -B docs/design/folder-head/capture.py <label>` builds the fixture in `.work/fh`, takes
`built/<label>-dark.png`, `-light.png` and `-measure.json` from the build in `target/debug`, and
runs the design lint (0 errors in both schemes). Before was taken with the previous `app.css`.
