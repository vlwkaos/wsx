# Where a running deploy shows (owner wsx 7594)

**Decided (owner wsx 7594, 7622): A, drawn as the terminal's prompt line, not a pill**: `> deploying a4538f1 · 2m` between two hairlines, no side borders, over the text box. Built; its captures are in [../deploy-running/](../deploy-running/README.md). The mockups below are the options as asked.

> "deploying indicator can move to bottom area I think floating above text box or sth or inside chat transcript"

This replaces the 12-10 rule (`docs/design/deploy-running/`): a running deploy no longer takes the
second line of the chat's top bar. The top bar keeps only the lead's state (`typing`, `stopped`) and
otherwise the model, as in every capture below. Two options; nothing here ships.

## A. A pill above the text box, the end as one transcript line (recommended)

While the deploy runs, a small pill floats just above the text box: `Deploying a4538f1 · 2m`. When
the run ends the pill is gone and one line stays in the transcript: `#640 live` or `deploy failed`.

| web 390 px, keyboard closed | keyboard open | ended: live | ended: failed |
|---|---|---|---|
| ![](built/web-a-deploying-390.png) | ![](built/web-a-deploying-keyboard-390.png) | ![](built/web-a-live-390.png) | ![](built/web-a-failed-390.png) |

| TUI 80 columns, deploying | live | failed |
|---|---|---|
| ![](built/tui-a-deploying-80.png) | ![](built/tui-a-live-80.png) | ![](built/tui-a-failed-80.png) |

## B. Only in the transcript, one line that changes in place

The last line of the transcript says `Deploying a4538f1 · 2m` and turns into `#640 live` or
`deploy failed` where it stands.

| web 390 px, keyboard closed | keyboard open | later messages (keyboard open) | live | failed |
|---|---|---|---|---|
| ![](built/web-b-deploying-390.png) | ![](built/web-b-deploying-keyboard-390.png) | ![](built/web-b-scrolled-keyboard-390.png) | ![](built/web-b-live-390.png) | ![](built/web-b-failed-390.png) |

| TUI 80 columns, deploying | live | failed |
|---|---|---|
| ![](built/tui-b-deploying-80.png) | ![](built/tui-b-live-80.png) | ![](built/tui-b-failed-80.png) |

## Recommendation: A

- **It stays in view.** The pill sits against the text box, which is where the eyes are while
  chatting, with the keyboard open or closed. B's line is part of the transcript: once the owner
  and the lead go on talking it scrolls away (the "later messages" capture), and a deploy takes
  minutes.
- **Nothing moves.** The pill has its own row above the box, so it adds one row only while a deploy
  runs. B inserts a line that later changes under the reader, and a failure turns in place into a
  line the owner may have scrolled past.
- **The end is kept, apart from the state.** A shows the run as a state (the pill) and leaves one
  line when it is over, in order with what was said around it. B has only the one line, so a failure
  that turns in place can be missed by an owner who scrolled past it.

B costs less (no pill row, no new element above the box); choose it if one more row above the box
is too much on a phone.

## Lifecycle

```mermaid
stateDiagram-v2
    [*] --> running: deploying.json written (overview.deploying set)
    running --> live: run recorded, exit 0: pill leaves, "#640 live" line
    running --> failed: run recorded, non-zero exit: pill leaves, "deploy failed" line
    running --> gone: process killed, file stale: pill leaves, no line
    live --> [*]
    failed --> [*]
    gone --> [*]
```

## What a build changes (A)

The data is unchanged: `overview.deploying` (`crates/wsx-web/src/tasks.rs`) and `chat.deploying`
(TUI) already carry the running deploy; only where it is drawn moves.

| File | Change |
|---|---|
| `crates/wsx-web/web/tasks.js` | stop passing `overview.deploying` to `managerState` (~l.812) and drop `deployingShown` / the `data-run` on `.bar-state` (~l.848); draw the pill row above the composer; keep the `useNow` ticker (~l.700) |
| `crates/wsx-web/web/bubbles.js` | `managerState` loses its running-deploy argument; `deployWords` feeds the pill; a `StatusLine` form for the end line |
| `crates/wsx-web/web/app.css` | `.pill-row`, `.pill`; drop the `.bar-title:has(.bar-state[data-run])` rule (~l.371) |
| `crates/wsx-web/src/tasks.rs` | the end line: a deploy that is recorded writes `#<n> live` / `deploy failed` as an events line (the watch already sees the end, ~l.1878) |
| `crates/wsx/src/task_chat.rs` | `deploy_words` stays; `ChatScreen.deploying` is drawn by the input, not the header |
| `crates/wsx/src/ui/task_chat.rs` | header words (~l.589-620) drop the deploy; a one-row pill above the input box |
| `crates/wsx-web/tests/typing.test.mjs` | `managerState` cases without the deploy |
| `crates/wsx/tests/web_chat_scope.rs` | the deploy end line in the transcript; the existing start/kill test stays |
| `docs/web-client-tasks.md` (l.71), `docs/tasks.md` (l.841) | top row text and "the open chat's second header line reads deploying ..."; where the running deploy and its end show |
| `docs/design/deploy-running/` | marked superseded (its capture asserts the header word) |

B changes the same files except the pill row, `.pill` styles and the TUI input row; the line is a
transcript entry that `tasks.rs` rewrites at the end.

## Regenerate

The pictures are drawn from `mock.html` (web) and `tui.html` (TUI, 80 columns), which copy the
client's tokens and are not the client. `node docs/design/deploy-indicator/render.mjs` writes
`built/` and runs `scripts/design-lint.js` on each web screen (0 errors). Chrome's own sandbox
cannot start inside a task's boundary: point `CHROME_BIN` at a script that runs Chrome with
`--no-sandbox`.
