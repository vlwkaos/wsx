# TUI chat mode: mouse, markdown, parity with the web (task 598)

## Built so far (real captures, colour)

The sidebar (the chats only, every project's), the mouse (one map of the last frame's areas) and
the markdown renderer are built; **built-\*** are real captures of this build, in a private PTY.
Not built yet: busy indicator, composer wrap, images, the windowed renderer, task row words,
unread marks, attachments, Routines in chat mode (see the task's summary).

| | 80 columns | 160 columns |
|---|---|---|
| a message with a link, bold, code, list, quote, table | ![](built-markdown-80.png) | ![](built-markdown-160.png) |
| Home | ![](built-home-80.png) | ![](built-home-160.png) |
| the message line | ![](built-compose-80.png) | ![](built-compose-160.png) |
| a chat with events | ![](built-events-80.png) | ![](built-events-160.png) |

## Plan pictures (before the build)

Pictures first; no code of the plan is built. **today-\*** are real captures of `wsx chat` in a
private PTY (`capture.py`, a fixture wsx under `.work/tui-chat-markdown`). **new-\*** are
mockups drawn by hand in the TUI's colours (`mock.py`): the renderer, the sidebar and the
indicator do not exist yet. Rerun `cargo build -p wsx -p wsx-daemon && python3 -B docs/design/tui-chat-markdown/capture.py`
to redraw all of them; after the build the new-\* ones are recaptured from the real screens.

## 1 Markdown (item 2)

One renderer (pulldown-cmark) for a message and the overview; tables are folded into it. A link
shows its text, as a link (an OSC 8 hyperlink where the terminal has it); `**bold**`, `*italic*`,
`` `code` ``, headings, lists, quotes and fenced code are drawn, not shown as written.

| | 80 columns | 160 columns |
|---|---|---|
| today | ![](today-markdown-80.png) | ![](today-markdown-160.png) |
| new | ![](new-markdown-80.png) | ![](new-markdown-160.png) |

## 2 The message line wraps (item 5)

Soft-wrapped to the width, growing up to the composer limit (`COMPOSER_LINES`, 5 today; a setting
after the build, per the no-fixed-numbers rule); the cursor moves by wrapped line (`↑` `↓`); the
find line and the New chat form wrap the same way. Today the line stays one row and scrolls sideways.

| | 80 columns | 160 columns |
|---|---|---|
| today | ![](today-compose-80.png) | ![](today-compose-160.png) |
| new, three lines | ![](new-compose-80.png) | ![](new-compose-160.png) |

## 3 Working indicator (item 4)

The web reads `chats[].busy` (+ `lead`, the typing name) and draws dots before the row's line
(`home.js` `RowText`); the TUI already reads the same `busy` (`task_chat.rs` `busy`, from the chat
host's status) for the status line. Home and For you rows get the same bit from the ledger's `chats`
rows (`chats::open_rows`, the field the web reads): no second source. The mark is a braille spinner
(one frame per 100 ms) drawn only while some visible row is busy; the redraw tick runs only then.
The chat's status line starts with it: `⠹ Thistle (lead) is working: editing …`.

| | 80 columns | 160 columns |
|---|---|---|
| Home row | ![](new-busy-home-80.png) | ![](new-busy-home-160.png) |
| in the chat | ![](new-busy-chat-80.png) | ![](new-busy-chat-160.png) |

(Today Home shows nothing for a busy chat, and the chat's status line has no motion.)

## 4 Wide layout (item 6)

From a width that is a setting (proposed `chat.wideColumns`, default 110) chat mode is two panes
like session mode and the web at 1280 px: the chat list at the left (Home, `Tab` for For you), the
selected row's chat live at the right while `j`/`k` move; `Enter` or a click gives the keys to the
chat, `Esc` back to the list. The chat view's rail (`Region::Rail`) and the Home list become this
one sidebar: the chats only, every project's open chats newest first (name, its project when the name does not say it, marks `!N` asks you, `●` unread, the spinner working), no project heading and no Lead row. A task opens beside the chat as now (the chat gets the middle). Narrower: today's
one-screen flow (the 80-column Home above stays as it is).

The divider is one straight, full-height line from the tabs row to the footer. In the build the
sidebar is one ratatui area of fixed width with its own full-height border, never per-row padding.

| 160 columns | |
|---|---|
| row 1 selected | ![](new-wide-a-160.png) |
| `j`: row 2 selected, the preview changed | ![](new-wide-b-160.png) |
| a task beside the chat | ![](new-wide-task-160.png) |
| today's Home at 160 | ![](today-home-160.png) |

## 5 Images (item 7)

`o` in the media page and `Enter` or a click on an image line in the transcript open the file in
the system viewer (`open` on macOS, `xdg-open` on Linux), through one helper.

| | 80 columns | 160 columns |
|---|---|---|
| the image line | ![](new-image-80.png) | ![](new-image-160.png) |

Inline pixels, what works where (checked in code; not tried in a live Ghostty from this sandbox):

| Where | Kitty graphics / iTerm2 / sixel | Result |
|---|---|---|
| `wsx chat` in Ghostty, directly | Ghostty draws Kitty graphics. A crate such as `ratatui-image` detects the protocol by a query at start (needs a read of the terminal's answer before the first frame) | possible |
| `wsx chat` in a wsx session pane | wsx redraws the pane from `libghostty-vt`'s cells. The binding declares Kitty graphics storage (`wsx-terminal/src/ghostty/bindings.rs`) but nothing outside the bindings calls it (grep `kitty` in crates), and the stream the client sends the outer terminal carries cells, not APC image data | not passed through |
| Elsewhere (ssh, tmux, Terminal.app) | varies; tmux needs passthrough | detection only by query |

Detection cannot be reliable in both places, so inline images stay a proposal; the clickable
line is what is built.

## 6 Task lines (item 9)

Today an event reads `#12 working` (`token_spans`: task and state word). The web's task chip is a
state dot (pulsing while the worker's turn runs, `live`) and its row line is `status.label ·
flow.phrase · agent` (`task-words.js` `rowLine`). The TUI row takes the same words from the same
owner (`wsx_core::task::status`, `flow`); where a task is live the glyph moves like the spinner.
Folding several event lines of a task into one row is #589's (threads, rule a+c+t): it has not
landed (no thread code in the web or the TUI), so the row text has one owner (a function over a
`Token`) and #589 changes only the grouping. The picture shows one row per event line.

| | 80 columns | 160 columns |
|---|---|---|
| today | ![](today-events-80.png) | ![](today-events-160.png) |
| new | ![](new-events-80.png) | ![](new-events-160.png) |

## 7 Mouse (item 1)

One map from a mouse event to a region, filled during render from the areas drawn last frame
(like `ChatView::width`); the wheel scrolls the region under the pointer; a click selects the
row, gives that region the keys, opens a link as `Enter` does, and a click on a Home row opens
that chat. Session mode's mouse code is untouched. Mouse-to-region is also the base of the sidebar
(4) and the image click (5).

## 8 One windowed renderer (item 8)

```mermaid
flowchart LR
    R[rows of the read] --> L[layout per row: cache by row key + width]
    L --> H[row heights, cumulative]
    S[scroll position] --> V[rows in view + margin]
    H --> V
    V --> F[frame lines]
    S -- top of loaded --> P[page older entries in: Window::Around]
```

A link step or a find mark re-lays only its rows. A frame lays out the rows in view plus a margin
(setting, proposed `chat.windowMargin`), with the page size a setting too (`chat.pageRows`).
Scrolling to the top of what is loaded pages older entries in with the reader `wsx chat read`
and the web use (no second reader), keeping the view still. Find still reaches every match
through `Window::Find`. Verified by a test on a generated 20,000-message chat: layout count after
a scroll and after a link step is at most the rows in view plus the margin, and the times of the
first frame and a scroll are printed.

## 9 Parity audit: web (`docs/web-client-tasks.md`, `web-client-chat.md`) and the TUI

| Area | Web has | TUI has today | Plan |
|---|---|---|---|
| Home rows | name, tray counts, time, unread (accent mark, bold line), typing dots, accent while it asks | name, `…N !N ✓N`, time, accent while it asks, line 2 | build: busy mark (3); unread mark and bold line, the TUI keeping its own read marks in its cache (the web's are per device); trays stay the `…N !N ✓N` marks |
| Folders | headings per folder, fold, a sheet to set one (`chats_home::folder`) | `docs/tasks.md` says the TUI lists the sections; `ui/home.rs` never calls `chats_home::sections` | build: headings and folds in the list; `f` sets one (a one-line form) |
| For you | row on top of Home, a page with a band per chat | the For you tab, same items, `Enter` opens the chat at the item | none |
| Chat transcript | markdown, tables, mermaid, quotes, links, talk lines, events | tables, mermaid, quotes, `#N` and session links, talk lines, events as `#N state` | build: markdown (1), task rows (6), windowed (8) |
| Working / typing | dots on the row and in the chat | a status line without motion | build (3) |
| Composer lists | `#` tasks, `@` chats, `/` skills above the field (`/api/tasks/<p>/mentions`) | none; `a` on a task sets `#<n> ` | build: the same three lists. The list the web reads is built in `wsx-web/src/tasks.rs` (`mentions`); it moves into `wsx-core` so both read one |
| Input | wraps to six lines | one line, sideways | build: wraps (2) |
| Attachments, paste as file | attach, paste uploads, pasted text over 30 lines attached | a bracketed paste is typed text | does not fit: the upload store is the web server's media store, which `wsx-core` cannot read (`task/media.rs` header) and no upload op exists outside `wsx-web` |
| Approvals, To check, questions | buttons, captures viewer | `y` `n`, `p` `f` `r` `x`, `r` `d` | none; captures open through the image line (5) |
| Task sheet | State, Waits on, chain, owner actions | the same beside the chat | none |
| Media | tiles, viewer | list, text detail | build: `o` opens (5) |
| Find | bar, `n/m` count, every match | `/`, `n` `N`, `Window::Find` | none |
| Overview, usage | page, usage | `o`, `u` | markdown renderer (1) |
| New, close, dismiss | sheet, `⋯`, slide | `n`, `d`, `x` | none |
| Rename chat | `⋯` Rename | CLI only | build: `R` (a one-line form, `wsx chat rename`) |
| Routines | tray and a list | in session mode's tree only | not built: the mode is the command and there is no switch between modes (rule tui-modes-by-command); a routine form is session mode's |
| Queue, Send again, Stop | the session chat's | the lead chat's `waiting` line | not in scope: those are the session chat's, not the lead chat's |
| Push notifications | service worker | none | does not fit: no browser; a terminal bell on a new need is cheap and left out until asked |
| Threads (rule a+c+t) | not built in the web either | not built | #589's |
| Mouse | all of it | none in chat mode | build (7) |

## Questions for the owner

1. **Wide width.** Proposed default 110 columns for the two panes (`chat.wideColumns`, a lead-settable key like #571's reclaim key). Right?
2. **A web link** (`[text](https://…)`): the text shows as a link and `[`/`]` step to it, but `Enter` and a click only show the address on the status line and leave opening to the terminal's OSC 8 (a private chat must send nothing out through wsx, #597). Open it with the system viewer too?
3. **Unread marks** in the TUI are per `wsx chat` install (a cache file), not shared with the web's per-device marks. Fine?
4. **Not built:** attachments, Routines, push, session-chat queue. Any of them wanted anyway?
