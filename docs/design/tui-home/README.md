# TUI lead mode: Home, For you, Sessions

Status: pictures, waiting for the owner's pick. No product code changed.

Today the TUI reaches a chat only by Workspace → pick a project → `t` (that project's Tasks view,
mostly spend lines and a list of tasks and chats) → `m` or a *Chats* row. The web starts from chats:
Home lists the open chats of every project, For you gathers what waits, Sessions is a tab. The TUI
gets the same three screens.

## Today (real captures)

| | 80 columns | 160 columns |
|---|---|---|
| Workspace (session mode) | ![](today-sessions-80.png) | ![](today-sessions-160.png) |
| `t`: one project's Tasks view | ![](today-tasks-80.png) | ![](today-tasks-160.png) |
| `m`: the project's lead chat | ![](today-chat-80.png) | ![](today-chat-160.png) |

## Proposed (drawn over the same fixture, in the TUI's colours)

Home, For you and the chat's tasks are drawn, not run: no product code exists for them. Sessions
and the chat are the real captures above with the changed rows redrawn.

| | 80 columns | 160 columns |
|---|---|---|
| Home | ![](home-80.png) | ![](home-160.png) |
| For you | ![](for-you-80.png) | ![](for-you-160.png) |
| Sessions | ![](sessions-80.png) | ![](sessions-160.png) |
| A chat (Home's row opened) | ![](chat-80.png) | ![](chat-160.png) |
| `t` in a chat: its tasks | ![](chat-tasks-80.png) | ![](chat-tasks-160.png) |

## Moving between them

```mermaid
flowchart LR
    W[Sessions = Workspace] -- t --> H[Home]
    H -- t --> W
    H -- Tab --> F[For you]
    F -- Tab --> W
    W -- Tab --> H
    H -- Enter --> C[Chat]
    F -- Enter, at the item --> C
    C -- Esc --> H
    C -- t --> T[the chat's tasks]
    T -- Enter --> D[Task detail]
    D -- Esc --> T
    T -- Esc --> C
```

| Where | Key | Does |
|---|---|---|
| Workspace | `t` | Home (the key stays the one that opens lead mode) |
| Home, For you, Sessions | `Tab` / `Shift+Tab` | next / previous of the three |
| Home | `j` `k`, `Enter` | move; open the chat of the row |
| Home | `n`, `x`, `d` | new chat (the form asks the project); dismiss the row; close the chat |
| Home | `u` | usage: the spend lines and day bars the Tasks view carries today |
| For you | `j` `k`, `Enter` | move; open the chat at the item |
| For you | row keys | `y` `n` approval, `p` `f` `r` `x` To check, `r` `d` question (as in the chat) |
| Chat | `Esc` | back to the screen it was opened from (Home or For you) |
| Chat | `t` | the chat's tasks (a column from 120 columns); `Enter` is the task's detail with `L` `a` `H` as today |
| Chat | `i`, `/`, `o`, `m`, `S`, `^g`, `[` `]`, `y` `n` … | unchanged |
| Chat | `^g` | the rail lists the open chats of every project and For you (a column from 130 columns) |

Home's rows are the web's: the chat's name (with its project when it is not the project's first
chat), the time since its newest message, tray marks (`◆` To check, `?` question, `!` approval), and
under it the unread message, else the most urgent need, else the last reply, else the goal. Newest
first, dismissed chats not listed. The For you tab counts what the web's For you row counts. The web's
top For you row is the tab here: one place, not two.

## Choices for the owner

1. **Home row**: two lines, as the web (shown, recommended), or one line (name, marks, message cut
   to the width; fits 10 more chats per screen, but at 80 columns the message is ~40 characters).
2. **Spend lines**: they leave the default screen and live under `u` on Home (shown, recommended), or
   are dropped from the TUI (the web has its Usage page).
3. **Start**: the TUI still opens on Sessions, as today; `t` enters lead mode on Home (shown,
   recommended). The alternative opens on Home and `t` goes to Sessions.

## What the build does after the pick

- One reader for Home's rows: `task::chats::open_rows` per project, plus the fields the web's
  `chat_contacts` adds today (`news`, `first`, `last_reply`; in `crates/wsx-web/src/tasks.rs`). They
  move into `wsx_core::task` beside `open_rows`, and web and TUI both call them: no second list.
- A `Home` state holds those rows (read off the UI thread, again on a store file change, as the task
  list is today) and the For you items; `Mode::Tasks` stays only as the chat screen it opens
  (`task_list.rs` keeps the chat, its rail, the task beside and the detail).
- Deleted: the per-project list (`ui/tasks.rs` list rendering, `task_list::rows`, `Section`, the
  *Chats* and *Moving*/*Waiting* sections, the day-bar paths unless `u` keeps them), the help topic
  "Tasks list" (`ui/help.rs`) in favour of Home's, and the docs/tasks.md "TUI" text that describes the
  list.
- Proof: a TUI test that opens lead mode on Home, lists chats of two projects, and opens one with
  `Enter`; then `wsx task check-run` on the final head. #593 edits `ui/task_chat.rs` and the chat's
  label too; the build rebases on it.

`capture.py` builds the fixture (two projects, four chats) and writes the images:
`cargo build -p wsx -p wsx-daemon && python3 -B docs/design/tui-home/capture.py`.
