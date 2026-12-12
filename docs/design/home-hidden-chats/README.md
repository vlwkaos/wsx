# Hidden chats, Close, and the project sheet: mockups

Task 657. Owner (wsx 7737, 7738, 7739, "yes" 7747): New chat's Project field becomes a bottom sheet with search and recent projects first; Dismiss only hides a chat, Close ends it; Home gets a folded "Hidden (n)" section.
**Not built yet.** The pictures are drawn from the client's own `app.css` and components (`node docs/design/home-hidden-chats/render.mjs`, 390 px at 2x, dark; `design-lint.js`: 0 errors; the render run fails when a picture does not read as this file says). Only `mock.css` is new CSS: the Project field as a button, the sheet on the bottom, and its lists flat on the sheet.

## A chat's states

```mermaid
stateDiagram-v2
  [*] --> Open: New chat
  Open --> Hidden: Dismiss (slide on the web, x in the TUI)
  Hidden --> Open: a new message in it
  Hidden --> Open: Open (Hidden row)
  Hidden --> Open: New chat with its name
  Open --> Closed: Close
  Hidden --> Closed: Close (Hidden row)
  Closed --> Open: New chat with its name
```

| | What it does | Its name |
|---|---|---|
| Open | listed on Home | taken |
| Hidden (Dismiss) | off Home until something new arrives in it; the chat, its tasks and its agent go on | taken, but New chat with it brings this chat back instead of "already open" |
| Closed (Close) | the chat ends; its notes and log stay | free; New chat with it reopens the old one |

## Web, 390 px

| | |
|---|---|
| **a** New chat: the Project field shows the chosen project; a tap opens the sheet. Cancel and Create are small | ![a](a-new-chat-390.png) |
| **b** The project sheet, "dg" typed, on the bottom: Recent first, then the rest, "Add project…" last. Rows are `Suggestions`' one-line rows (44 px): name, chat count, age | ![b](b-project-sheet-390.png) |
| **b2** The same with the keyboard up (the visible viewport 390x420 in a 390x844 layout, as iOS leaves it): the sheet is above the keyboard | ![b2](b2-project-sheet-keyboard-390.png) |
| For comparison, Add project's list as it is today (the same `Suggestions` one-line rows, 44 px) | ![add](f-add-project-today-390.png) |
| **c** Home: "Hidden (3)" folded at the bottom, as a folder heading | ![c](c-home-hidden-folded-390.png) |
| **d** The fold open: each hidden row has Open and Close, small, in the row | ![d](d-home-hidden-open-390.png) |
| **e** New chat with `private-brain`, a hidden chat: the note says "Hidden chat" and Create reads "Bring back" | ![e](e-name-hidden-390.png) |

## TUI

| | |
|---|---|
| Home, Hidden folded (`▸ Hidden (3)`, like a folder) | ![](tui-home-folded.png) |
| Hidden open: `Enter` opens, `d` closes (the same confirm as Close chat); the fold uses the keys folders already use (`←` `→`, Space) | ![](tui-home-open.png) |
| New chat: `project:` is a line with a list under it, typing filters, recent first; Enter picks | ![](tui-new-chat.png) |
| New chat with a hidden chat's name: Enter brings it back | ![](tui-new-chat-hidden-name.png) |

## What the build does

- **Project order**: by each project's newest chat message (`last_unix_ms`, already in the store), the open project first.
- **Sheet**: `Suggestions` (chat.js) with `inline` (Add project's one-line rows, 44 px) and the search box of Add project (projects.js), no label over it (the title says Project). Headings "Recent" and "All" only while both have matches. "Add project…" is the last row, in the accent colour. The project's path is not shown: Home names projects by name. The sheet is placed as `.task-sheet[data-fit]` is (`inset: var(--viewport-top, 0) 0 auto`, `margin-top: var(--viewport-height, 100dvh)`, `translateY(-100%)`), so it sits on the visible bottom, not the layout viewport's, and drops the safe-area padding under `body[data-keyboard]`; at most 85% high, the list scrolling inside.
- **Hidden rows** are a `div.row-link` (no link): Open and Close (`button-sm`: 28 px drawn, 44 px to tap) share the row with its two lines. The heading says "Hidden", so a row does not repeat it; its time is the last message's, as on every Home row. Close is undone by New chat with the name, so the web asks no confirm; the TUI keeps the confirm `d` has today.
- **Server**: `chats::create` of a hidden name clears the dismissal and returns the same chat (a goal typed is written); `name_problem` gets the listed names only. A new `open` call clears the dismissal for the Hidden row's Open; Close is the existing `close`.
- **Proof at build**: an integration test that dismisses a chat, creates the same name, and finds the same chat open and listed.
