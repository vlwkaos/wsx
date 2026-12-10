# A press leaves its result where it was pressed (#634)

Mockups for the owner's look; nothing is built. `*-today-*` are real presses at 3e9371ff, `*-new-*` are drawings
over them, in `built/` (web 390 px, TUI 80 columns). Redraw: `python3 -B docs/design/approve-feedback/capture.py`.

## Today (demo project)

- An approval asked in the main chat has Deny/Approve one step away, in the reply's thread behind the
  `Your turn · 1 reply` bar (`a-today-thread`). The tag above that bar opens the Threads list instead (`a-today-tap`).
  Assuming: the owner's case (kaos a5) is this one; it was not reproduced on the owner's data.
- After Approve or Land the buttons and the ask go; nothing on that bubble says what happened (`b-today`, `c-today`,
  `d-today`).
- A To check Pass stays as `Passed` in its thread, but in the To check sheet the row vanishes (`e-sheet-today`).
- TUI: `y`/`n` already work from the chat; the result is a line at the top of the screen, by request id
  (`tui-b-today`).

## Proposed

| Press | While it runs | Stays on the same bubble |
|---|---|---|
| Approve | Approving… | `Approved run: <command> · 22:19` |
| (the run fails) | | `… · failed (exit 1)` in the failure colour, the last output line |
| Deny | Denying… | `Denied run: <command> · 22:19` |
| Land, Close | Landing…, Closing… | `Landed #1 · 22:19`, or why not, in the failure colour |
| Pass, Fail, Reply | | `Passed · 22:19`; the To check sheet keeps the row until it is closed |
| Dismiss, a choice (not drawn) | | `Dismissed · 22:19`, `You chose: <words> · 22:19` |

The line names the command, not `a5`: wsx's approval labels never show ids (`owner::approval_label`).

```mermaid
stateDiagram-v2
    Asked --> Pressed: press (button shows …ing)
    Pressed --> Asked: request fails (error under the buttons)
    Pressed --> Decided: Decision line in approvals.jsonl
    Decided --> Ran: Ran line (approved run ends, exit code)
    Decided --> [*]: line stays on the bubble
    Ran --> [*]
```

## Build (after the OK and after #630 lands)

- wsx-core: a reply's row carries its decided requests as well as the pending ones, worded by
  `owner::decision_words`; an answered ask keeps its row with the outcome. The line comes from stored data.
- Web: Deny/Approve on the bubble; `NeedTags`, the tags' `showNeed`, the main chat approval's second copy in the
  reply's thread and the toast suppression rule in `task-api.js` go.
- TUI: the same lines under the bubble; the heading drops the ids (`Your turn: a1`).
- Verified by: `.mjs` tests (a press leaves its outcome line; a main chat approval has its buttons on its bubble)
  and a TUI test of the same.
