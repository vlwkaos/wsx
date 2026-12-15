# Keyboard and the chat's scroll position

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/keyboard-scroll` names it)._

Owner (wsx 7587): on the phone, when the reader has scrolled to the bottom and taps the input, the keyboard "pushes the scroll position up" and the place is hard to follow. Rule `chat-scroll-stable`: no jump on the keyboard opening.

## Root cause

`useFollowEnd` (crates/wsx-web/web/lib.js) kept the first row that starts in view (`mark`, the anchor) at its distance from the top of the screen (`settle`). The keyboard shrinks the log **from the bottom** (main.js `followViewport` pins the body to the visual viewport: `--viewport-height`, `--viewport-top`), so the top row stayed and the rows at the bottom edge went under the keyboard: a reader in the middle had r35 at the bottom edge, with the keyboard up r30. A reader within 80 px of the end was already kept at the end (`atEnd`), so the newest row stayed above the composer.

Fix, at that one owner: the anchor also stores the log's bottom edge (measured from the body's top, like the row), and `settle` moves the anchor's wanted place by however far that edge moved. The since line above the log moves only the top edge (no change); the keyboard or the reservoir below it lifts the row at the bottom edge with the box, and closing sets it down again. No change to `followViewport`, app.css or chat.js.

## Proof

The test (crates/wsx-web/tests/follow.test.mjs, run by interact.rs under nextest: "a box that shrinks from the bottom keeps the row at its bottom edge, and gives it back", and one for the reader at the end).

Before the fix:

```
not ok 9 - a box that shrinks from the bottom keeps the row at its bottom edge, and gives it back
  expected: 5600
  actual: 5500
# pass 11
# fail 1
```

After:

```
# pass 12
# fail 0
```

The same in WebKit (Playwright webkit-2388, macOS; `keyboard.mjs`): the real app.css, `useFollowEnd` and `followViewport`, with `window.visualViewport` stepped the way iOS does (height 760, 700, 600, 480 and offsetTop 0, 40, 140, 320, `resize` and `scroll` after each, plus the window's scroll). A Mac has no soft keyboard, so the real iOS timing is for the owner to try on the phone. Run: `PLAYWRIGHT_DIR=<dir with playwright> node keyboard.mjs`; `WSX_LIB=<old lib.js>` runs the page with another lib.js.

Before (lib.js at HEAD before the fix):

```
ok   at the end: bottom row r39 (64 px above) -> keyboard up r39 (64 px, box 436) -> closed r39 (64 px)
ok   40 px up: bottom row r39 (24 px above) -> keyboard up r39 (64 px, box 436) -> closed r39 (64 px)
FAIL in the middle: bottom row r35 (-48 px above) -> keyboard up r30 (-8 px, box 436) -> closed r35 (-48 px)
```

After:

```
ok   at the end: bottom row r39 (64 px above) -> keyboard up r39 (64 px, box 436) -> closed r39 (64 px)
ok   40 px up: bottom row r39 (24 px above) -> keyboard up r39 (64 px, box 436) -> closed r39 (64 px)
ok   in the middle: bottom row r35 (-48 px above) -> keyboard up r35 (-48 px, box 436) -> closed r35 (-48 px)
```

Rule kept: a reader within 80 px of the end follows the end (the "40 px up" line: 24 px above the bottom becomes the end's 64).

## Captures

The part of the page above the keyboard (the visual viewport, 390 x 480) for the reader in the middle, whose bottom row before the tap was row 35 (`CAPTURE=<prefix> node keyboard.mjs`; the other readers are saved too):

| Before the fix | After the fix |
|---|---|
| before bottom row 30: rows 31 to 35 went under the keyboard | after bottom row 35: the row that was at the bottom edge still is |

Also `before-at-the-end.png`, `after-at-the-end.png`, `before-40-px-up.png`, `after-40-px-up.png`.
