# Home's folder headings

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/folder-head` names it)._

A folder's heading on Home was a full 44 px row with an uppercase, bold label. It is now a small
muted label in the label size, in regular case, with the fold arrow at the label's size. The rows
under it and the fold behaviour are unchanged; the change is CSS only (`.folder-head` and
`.folder-toggle` in `crates/wsx-web/web/app.css`).

The heading is drawn 24 px high in the list: one 12 px line and 4 px each side (28 px for a heading
right after another heading, the case of a folded folder: the two do not overlap). The button's box is
32 px high (padding, taken back by a negative margin), so the tap area costs no visible space. The
heading sits above the rows it overlaps (`z-index: 1`), so all 32 px reach the button; without it the
4 px below the label fell under the next row. It
is not 44 px: that would reach 10 px into the chat rows above and below and take their taps. The
design lint's touch rule asks 44, so `button.folder-toggle` has a reasoned entry in
`scripts/design-lint-keep.json`.

Measured from the page (`getBoundingClientRect` of `.folder-head`; `built/*-measure.json`):

| | heading row | button (tap area) | label |
|---|---|---|---|
| before | 44 px | 44 px | 12 px, weight 600, uppercase |
| after | 24 px (28 px after another heading) | 32 px | 12 px, weight 400, as typed |

`capture.mjs` also hit-tests each heading with `document.elementFromPoint` 1 px inside the button's top
and bottom edge, at the label's x, and fails when either lands outside the button (`tapTop`,
`tapBottom` in `after-measure.json`: true for all three headings, both schemes). Without the
`z-index` the bottom test fails on Work.

Web Home at 390 px with two folders (Later folded, with its unread dot) and chats of no folder:

| | before | after |
|---|---|---|
| dark | before-dark.png | after-dark.png |
| light | before-light.png | after-light.png |

`python3 -B docs/design/folder-head/capture.py <label>` builds the fixture in `.work/fh`, takes
`built/<label>-dark.png`, `-light.png` and `-measure.json` from the build in `target/debug`, and
runs the design lint (0 errors in both schemes). Before was taken with the previous `app.css`.
