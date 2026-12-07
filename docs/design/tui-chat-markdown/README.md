# TUI chat mode: mouse, markdown, parity with the web (task 598)

How chat mode behaves is `docs/tasks.md` "TUI". This file keeps the decisions, what is left and
the pictures. **built-\*** are real captures of `wsx chat` from a fixture wsx in a private PTY
(`cargo build -p wsx -p wsx-daemon && python3 -B docs/design/tui-chat-markdown/capture.py`);
**today-\*** are the same screens before the build.

## Decisions

1. The wide layout starts at a setting: `[chat] wide_columns` in the global file, default 110.
2. A web link shows its address on the status line, and the terminal opens it through OSC 8
   (`hyperlink.rs`, only on terminals that read it); wsx itself opens no web address.
3. Unread marks are one store with the web: the per-thread read mark #602 builds, not a cache file
   of the TUI's own. #602 has not landed, so they are not built.
4. Parity with the web is the goal; push is phone-only and left out.

## Not built

| Item | Why |
|---|---|
| Attachments, paste as file | The media store has one writer. `wsx web serve` holds its index in memory, writes `index.json` whole and, on open, deletes every file the index does not list (`wsx-web/src/media.rs`), so a TUI that wrote there would lose entries and break an upload in progress. **To decide: who owns the store** (below). Until then a path typed or dragged into the message line reaches the agent as text |
| Unread marks | waits on #602 (decision 3) |
| Inline images | a proposal (below); the image line opens the file |

The store's owner, one of:

| Choice | Cost |
|---|---|
| a. the store takes a file lock and reads the index again around each write (recommended) | a change in `wsx-web`'s store only; the TUI calls `ingest` and `prompt_line` as the web's chat does. A machine with several sites needs one named for the TUI |
| b. `wsxd` owns the store | the web and the TUI both ask the daemon: a protocol change |
| c. the TUI uploads to the running web server | needs the server running and a device paired for the TUI |

## Pictures

| | 80 columns | 160 columns |
|---|---|---|
| markdown, today | ![](today-markdown-80.png) | ![](today-markdown-160.png) |
| markdown | ![](built-markdown-80.png) | ![](built-markdown-160.png) |
| Home, today | | ![](today-home-160.png) |
| Home (a sidebar at 160) | ![](built-home-80.png) | ![](built-home-160.png) |
| message line, today | ![](today-compose-80.png) | ![](today-compose-160.png) |
| message line wraps | ![](built-compose-80.png) | ![](built-compose-160.png) |
| events, today | ![](today-events-80.png) | ![](today-events-160.png) |
| events | ![](built-events-80.png) | ![](built-events-160.png) |
| folders | ![](built-folders-80.png) | ![](built-folders-160.png) |
| a folder folded | ![](built-folded-80.png) | ![](built-folded-160.png) |
| the `@` list | ![](built-lists-80.png) | ![](built-lists-160.png) |
| a working lead, its row | ![](built-busy-home-80.png) | ![](built-busy-home-160.png) |
| a working lead, its chat | ![](built-busy-chat-80.png) | ![](built-busy-chat-160.png) |

The working lead is a stand-in on the chat host's socket that answers `busy`: the task's boundary
starts no host.

## How the parts are built

- **Mouse**: one map from a point to a region, filled while the frame is drawn
  (`chat_areas::Areas::at`). Session mode's mouse code is untouched.
- **Markdown**: one renderer for a message and the overview (`ui/chat_markdown.rs`,
  pulldown-cmark); `ui/chat_table.rs` lays out the columns. Link columns are screen cells.
- **Working mark**: session mode's spinner on #606's animation clock, no timer of its own.
- **Long chats**: each row's lines are kept; the view and `chat.window_margin` rows more are laid
  out, and older entries are paged in from the log with `Window::Around`.
- **Task lines**: an event row shows `wsx_core::task`'s `Token` words; #589's threads group them.

## Inline images

What works where (checked in code; not tried in a live Ghostty from the task's sandbox):

| Where | Kitty graphics / iTerm2 / sixel | Result |
|---|---|---|
| `wsx chat` in Ghostty, directly | Ghostty draws Kitty graphics. A crate such as `ratatui-image` detects the protocol by a query at start (it must read the terminal's answer before the first frame) | possible |
| `wsx chat` in a wsx session pane | wsx redraws the pane from `libghostty-vt`'s cells. The binding declares Kitty graphics storage (`wsx-terminal/src/ghostty/bindings.rs`) but nothing outside the bindings calls it, and the stream to the outer terminal carries cells, not image data | not passed through |
| Elsewhere (ssh, tmux, Terminal.app) | varies; tmux needs passthrough | detection only by query |

Detection cannot be reliable in both places, so inline images stay a proposal.

## Parity with the web (`docs/web-client-tasks.md`, `web-client-chat.md`)

| Area | Web has | TUI has |
|---|---|---|
| Home rows | name, tray counts, time, unread mark, typing dots, accent while it asks | the same but the unread mark (#602) |
| Folders | headings, fold, a sheet to set one | headings, fold, `g` sets one; what is folded is not kept after `wsx chat` ends |
| For you | a row on Home, a page with a band per chat | a tab with the same items |
| Chat transcript | markdown, tables, mermaid, quotes, links, threads, events | the same |
| Working / typing | dots on the row and in the chat | the spinner on the row and on the status line |
| Composer lists | `#` tasks, `@` chats, `/` skills | the same three |
| Input | wraps to six lines | wraps to `chat.composer_lines` |
| Attachments, paste as file | yes | no (above) |
| Approvals, To check, questions | buttons, captures viewer | keys; captures open in the system viewer |
| Task sheet | state, chain, owner actions | beside the chat |
| Media | tiles, viewer | a list; `o` opens the file |
| Find | bar with a count, every match | `/`, `n` `N`, the count |
| Overview, usage | pages | `o`, `u` |
| New, close, dismiss, rename | sheets, `⋯` | `n`, `d`, `x`, `R` |
| Routines | a tray and a list | the Routines screen |
| Queue, Send again, Stop | the session chat's | not the lead chat's |
| Push notifications | service worker | does not fit: no browser |
