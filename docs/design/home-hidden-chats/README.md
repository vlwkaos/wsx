# Hidden chats, Close, and the project sheet: mockups

Task 657. Owner (wsx 7737, 7738, 7739, "yes" 7747): New chat's Project field becomes a bottom sheet with search and recent projects first; Dismiss only hides a chat, Close ends it; Home gets a folded "Hidden (n)" section.
**Not built yet.** The pictures are drawn from the client's own `app.css` and components (`node docs/design/home-hidden-chats/render.mjs`, 390 px at 2x, dark; `design-lint.js`: 0 errors). Only `mock.css` is new CSS: the Project field as a button, and the sheet's lists flat on the sheet.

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
| **a** New chat: the Project field shows the chosen project; a tap opens the sheet | ![a](a-new-chat-390.png) |
| **b** The project sheet, "dg" typed: Recent first, then the rest, "Add project…" last. Rows are the composer's `@` rows (`Suggestions`): name and age, then the chat count and the path | ![b](b-project-sheet-390.png) |
| For comparison, the composer's `@` list as it is today (the same `Suggestions` rows, 60 px two-line) | ![@ list](f-at-list-today-390.png) |
| **c** Home: "Hidden (3)" folded at the bottom, as a folder heading | ![c](c-home-hidden-folded-390.png) |
| **d** The fold open: each hidden row has Open and Close, small, in the row | ![d](d-home-hidden-open-390.png) |
| **e** New chat with `private-brain`, a hidden chat: the note says it comes back, and Create reads "Bring back" | ![e](e-name-hidden-390.png) |

## TUI

| | |
|---|---|
| Home, Hidden folded (`▸ Hidden (3)`, like a folder) | ![](tui-home-folded.png) |
| Hidden open: `Enter` opens, `d` closes for good (the same confirm as Close chat); the fold uses the keys folders already use (`←` `→`, Space) | ![](tui-home-open.png) |
| New chat: `project:` is a line with a list under it, typing filters, recent first | ![](tui-new-chat.png) |
| New chat with a hidden chat's name: Enter brings it back | ![](tui-new-chat-hidden-name.png) |

## What the build does

- **Project order**: by each project's newest chat message (`last_unix_ms`, already in the store), the open project first.
- **Sheet**: `Suggestions` (chat.js) as it is, with the search box of Add project (projects.js); a heading "Recent" and "All projects" only while both have matches; "Add project…" is a row with no second line. Two-line rows are 60 px, the one-line row 44 px: the `@` list's own heights.
- **Hidden rows** are a `div.row-link` (no link): Open and Close share the row with its two lines. The heading says "Hidden", so a row does not repeat it; its time is the last message's, as on every Home row. Close is undone by New chat with the name, so the web asks no confirm; the TUI keeps the confirm `d` has today.
- **Server**: `chats::create` of a hidden name clears the dismissal and returns the same chat (a goal typed is written); `name_problem` gets the listed names only. A new `open` call clears the dismissal for the Hidden row's Open; Close is the existing `close`.
- **Proof at build**: an integration test that dismisses a chat, creates the same name, and finds the same chat open and listed.
