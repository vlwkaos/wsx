# TUI parity with the web client: audit, key model, plan

Goal (owner, 12-15): the TUI's chat mode (`wsx chat`: Home, a chat, its threads) shows and does what the web does today; the web's designs are decided, the TUI follows them in the terminal's way. Wide (`chat.wide_columns`, 110): the chat list is a left sidebar. Narrow: one screen at a time. The web does not change; nothing here is a screen or behaviour the web lacks.

Audited: `docs/web-client.md`, `web-client-chat.md`, `web-client-tasks.md`, `web-client-interaction.md`, the 250 commits of `git log v0.43.0..main -- crates/wsx-web/web`, against `crates/wsx/src` (`ui/task_chat.rs`, `task_chat.rs`, `home.rs`, `ui/home.rs`, `task_new_chat.rs`, `ui/input.rs`, `event.rs`).

Most of the web's chat model already reaches the TUI, because both draw the same wsx-core `ChatRow` (`chat::read_for`): bubbles, `✓`/`✔` message marks (`ui/task_chat.rs:798`), talk cards (`:1070`), `about` thread cards (`:911`), post levels (`:773`), stand-ins (`task_chat.rs:100`), thread bars with the working mark (`:674`), the `replying` line (`:633`), Home's goal line (`home.rs:1292`), Dismiss `x` (`home.rs:1061`), Close `d` (`home.rs:1076`), folders, Activity, the Threads list with each thread's newest line (`ui/task_chat.rs:188`). The rows below are what is **missing or different**. Pictures: `render.mjs` draws them from `tui.html` (mocks of the planned screens, at 120x40 and 60x30; the "before" ones from today's `hints()`).

## Decisions

| | Choice | Why |
|---|---|---|
| Shared reads | The Deploy sheet's read (`deploy_view`, today in `wsx-web/src/tasks.rs`) moves to wsx-core and the web calls it; the TUI calls it too | One read, two clients. It is public because two crates use it, not to share lines. `commit_lines` and `read_deploys` are already public. |
| Working state | The TUI's own `host status` (`task_chat.rs` `check`, `Read.status`) is the web's `chat/host` read: wsxd's chat-host status (`running`, `busy`, `activity`). | No second notion of busy. The log's end, Home rows and bars read `ChatScreen::busy`. |
| Text editor | Extend our `InputState`, no new dependency | Below. |
| `#n` | In the chat, the deploy note and Home a `#n` opens that task's **thread**, as the web's `taskLink` does (today the TUI opens the task beside the chat, `Target::Task`, `task_chat.rs:1637`). | One rule for what `#n` opens. The beside-the-chat task view stays reachable from the thread's root card (Enter). **Owner may veto.** |
| Hidden (n) | Not built: the web has it as a design only (`docs/design/home-hidden-chats`, "Not built yet"; no code in `crates/wsx-web/web`). | Parity with the web as it is. The TUI follows when the web lands. |
| Tests | Key paths in `app/tests.rs`; render tests in `ui/task_chat.rs`/`ui/home.rs` with `TestBackend` that assert what the **model holds is drawn** (every target of `targets()` has a hit box, the selected target's action line names every key of its table entries, the working row exists iff `busy`), not strings, rows or colours. | AGENTS.md "Test placement" forbids exact screen content. |

## Audit

Web code is in `crates/wsx-web/web/`. "Test": where the proof goes (`T` = `app/tests.rs` key path, `R` = `TestBackend` render test against the model, `M` = model/unit test of the editor or a pure function, `C` = wsx-core `tests/`).

### Chat log

| # | Web feature | Web code | TUI today | Change | Test |
|---|---|---|---|---|---|
| 1 | **Deploy note**: one line, each `#n` opens that task's thread, its time (ending `›`) opens the Deploy sheet | `bubbles.js` `Note`, `deploy.js` `DeployNote` | `ui/task_chat.rs:613` `deploy_end_line` draws text only; `ChatRow::deploy` (`DeployEnd`) is never read; no link | The note draws `✓ deployed 7f1d963c · #668 #671 live · 14:09 ›`; each `#n` and the time are targets (`Target::Thread("task-n")`, new `Target::Deploy(key)`). Picture `chat-working`. | T: cursor to `#668`, Enter opens `task-668`; to the time, Enter opens the sheet. R: both are targets. |
| 2 | **Deploy sheet**: Put live (tasks), Output (failed run), Commits (`since..commit`, 50) | `deploy.js` `DeployPage`; `tasks.rs:2976` `deploy_view` | missing | A sheet layer: `Put live` rows open their threads, `Commits`, `Output`. Reads through the moved `deploy_view`. Picture `deploy-sheet`. | C: `deploy_view` in wsx-core (the web's `deploy.test.mjs` keeps passing). T: Enter on a task opens its thread; Esc closes only the sheet. R: lists the model's tasks and commits. |
| 3 | **Working in the log**: the typing mark with the lead's last line at the end (`activity`), a mark in the thread being answered | `bubbles.js` `Typing`, `Dots`; `tasks.js:880`; `threads.js:139` (`reading`) | Only the header's 2nd line `{spinner} X (lead) is working: …` (`ui/task_chat.rs:596`); the log shows nothing; a thread's log shows nothing | One line at the log's end while `busy`: `⠹ Lemur is working: <activity>` (`reading` decides the main chat or a thread; `replying_line` already covers "answering in a thread"). The header line stays for notices only. Picture `chat-working`. | R: the line exists iff `busy` and is the last line; in a thread only when `thread::reading` names it. T: it follows the end and does not take the cursor. |
| 4 | The animation | `app.css` typing dots, `DeployLine` pulse | The spinner turns on `Read::Animation` (`app/events.rs:294`, `animation_ms`) only while something works | Reuse it for item 3 and 5; no new timer. Idle cost is measured (below). | M: the tick runs only while `busy` or a deploy shows. |
| 5 | **Running deploy line** over the composer, its prompt pulses | `bubbles.js` `DeployLine` | In the key bar's right end (`ui/mod.rs:935` `status_deploy`) | One line over the input: `> deploying 7f1d963c · 7m`, the `>` pulses (spinner clock). The key bar drops it. Picture `chat-working`. | R: the line exists iff `deploying`; the key bar has none. |
| 6 | Failing turns: the owner's untaken messages are bubbles **in time order** with the waiting mark, beside the error replies | `threads.js` `pageRows`, `b0ee2635` | Error replies (`level`) are drawn; an untaken message is one `waiting` line at the log's end (`ui/task_chat.rs:725`) | Draw it as the owner's bubble at its time with `✓`, no special line. | R: a queued row is a bubble between its neighbours by time. |
| 7 | A sent message is a pending bubble ("Sending…") until the log has it | `threads.js` `pageRows` `sent` | `acting: "Sending…"` in the header | The pending text shows as a bubble at the end. | T: after send, before the read, the last row is the pending one. |
| 8 | A look's pictures in its thread as a plain message | `bubbles.js` `Pictures` | Paths appended to the text (`task_chat.rs:1329`), not links | Each path is a target (`Target::Image`, exists): Enter opens the file in the system viewer. No pixels: the terminal's way. | T: Enter on a picture opens its file. |
| 9 | Talk cards, folded, from/to, opened as bubbles | `bubbles.js` `TalkLine` | Present (`ui/task_chat.rs:1070`, `Target::More`; test `an_opened_talk_reads_name_colon_text…`) | none | exists |
| 10 | The lead's pointer card / `about` card to a thread | `bubbles.js` `Bubble` (`card`, `linked`) | `about` card present (`:911`); a pointer is its quote line (`Target::Quote`), Enter opens the thread | none (behaviour equal) | exists |
| 11 | Message checks ✓ sent, ✔ read; stand-in mark; post level word | `bubbles.js` `MessageMark` | Present (`:798`, `:773`, `task_chat.rs:100`) | none | exists |
| 12 | Every lead reply that says something is a bubble | `bubbles.js` `conversation` | Same `ChatRow` kinds (`Message`, `Note`, `Line`, `Need`, `Ask`) are all drawn | none (checked: no row kind is skipped in `row_lines`) | exists |
| 13 | **Opening a chat**: a "New" line over the first unread reply; else where the reader left it; per device, 200 chats | `lib.js` `keepRead`, `useFollowEnd` | Always opens at the newest (`scroll = 0`); no read mark, no place | A per-chat store in the TUI's state (`session_state.rs`, the newest 200 chats): the newest reply seen and the first row in view. Chat opens at `── New ──` or where it was left. Picture `chat-scrolled`. | M: the store; T: reopen lands on the kept row; a new reply gets the line. |
| 14 | **Scroll stays** when lines arrive; "↓ n new" while replies below were not read; only Jump / own send go to the end | `lib.js` `useFollowEnd`, "Following the end" | `scroll` counts lines up from the newest (`task_chat.rs:512`) and `apply` (`:831`) does not adjust it: new lines shift a reader who scrolled up | When `scroll > 0` and rows are added below, add their line count to `scroll`; `↓ 3 new · G` line over the input; own send and `G` go to the end. Picture `chat-scrolled`. | T: add rows with `scroll > 0`, the same row stays; own send resets. |
| 15 | Reply (and Copy) on any message; Reply opens its thread with the composer | `reply.js` `useReply` | `r` only on an ask card (`task_chat.rs:1589`) | On a selected message: `[r Reply]` opens its thread composing; `[c Copy]` copies its text (OSC 52 clipboard write; `tui.rs` and `app/run_loop.rs` mention a clipboard path, to reuse if it is one). | T: `r` on a message opens its thread with focus on compose. |
| 16 | Opening a thread: at the first bubble that asks, or at the named message, marked | `threads.js` `ThreadPage` | `open_thread` scrolls to the newest (`task_chat.rs:930`); a quote jump marks and centers (`:1680`) | A thread with an open ask opens with the ask in view. | T: opening a task thread with an ask puts it on screen. |
| 17 | Back closes the innermost sheet first | `store.js` `stackUnder`, `ui.js` `useDismiss` | Esc order is a chain of `if`s in `chat_key` (`:1533`) and separate `Focus` arms | One ordered stack (below). | T: Esc pops exactly one layer for each stacked state. |
| 18 | Mouse: wheel scrolls, a tap on a row, `#n`, link, button acts | `interact.js` | Wheel and link click only (`task_chat.rs:1080`, `:1097`) | A click on any target selects it and does what Enter does; right click is Esc. | T: click on a card button presses it. |

### Home and New chat

| # | Web feature | Web code | TUI today | Change | Test |
|---|---|---|---|---|---|
| 19 | Row status line: unread message (bold), need, not applied, goal, last reply, tasks | `home-line.js` `statusLine` | `home.rs:1292` has every case but the unread message; goal is third as on the web | Add the first case (`news`), same order and words. One row shape per chat. | M: the cases of `home-line.test.mjs` as a Rust test. |
| 20 | Unread dot and bold line; read up to the time the device read | `lib.js` `unreadNews`, `home.js` `RowText` | none (an unread dot exists only on Activity, `ui/home.rs:324`) | Dot before the name, bold second line, from the store of item 13. Picture `home`. | R: a row with `news` draws the dot. |
| 21 | Working mark on a row | `home.js` `RowText` `typing` | Present (`ui/home.rs:258`) | none | exists (`a_working_lead_turns_a_spinner…`) |
| 22 | Your turn: the row's name in the attention tone | `home.js` `data-tone` | Present (`ui/home.rs:244`, `WARNING`) | none | exists |
| 23 | Trays: Threads count (attention when it is the owner's turn), Routines | `trays.js` `TRAYS` | `N for you` only | Add the Threads count beside it. | R: the count equals `thread::open_count`. |
| 24 | Dismiss, Close | `home.js` `dismiss`; `home-hidden-chats` | `x`, `d` (`home.rs:1061`, `:1076`); the keys are in the footer and `?` only | Shown on the selected row (below). | T exists; R: the selected row draws them. |
| 25 | Hidden (n) section | design only | missing, and missing on the web | **Not a gap.** | none |
| 26 | New chat asks only a name (+ agent, private); the **Project** field picks the project | `home.js` `NewChat` | `task_new_chat.rs`: name, agent, private; the project is the selected row's (`home.rs:1046`) | A first field `Project ‹ wsx ›`, `h/l` cycles, Enter opens a list, recently used first. The searchable list is the web's design (657, not built): the TUI takes the `<select>` the web has. Picture `new-chat`. | T: the chat is made in the chosen project. |
| 27 | Goal seeds from the first message | `e55ca4b0` | Done (`task_new_chat.rs` changed in that commit) | none | exists |

### Threads list

| # | Web feature | Web code | TUI today | Change | Test |
|---|---|---|---|---|---|
| 28 | One list, newest line under each thread, unread dot, your-turn in the attention tone | `tasks.js:91` `ThreadRow` | List, newest line, dot present (`ui/task_chat.rs:188`); the state word is tinted (`state_color`), the title is not | The whole row of a `YourTurn` thread takes the attention tone. Picture `threads`. | R: a your-turn row's title carries the tone, others not. |
| 29 | Live states built once per chat for Home rows, bars and the list | `home.js` `ChatRow`, `threads.js` `ThreadLink` | Three separate builders (`ui/home.rs`, `thread_bars`, `render_threads`) | Each reads `ChatRow`/`ChatCounts` fields; the shared part (state word + tone + mark) is one function used by all three. | R: the same thread shows the same word and tone in the bar and the list. |

### Input box (`ui/input.rs` `InputState`)

Today: insert, backspace, left/right only (`:59-103`); `translate_input_key` (`event.rs:429`) types a Ctrl-chord's letter (`Ctrl+A` types `a`); `Paste` flattens newlines to spaces (`text_form.rs:24` `one_line`) so a pasted paragraph becomes one line; no Ctrl+J, Home/End or word moves; the cursor and growth exist (`ui/task_chat.rs:1320`, `text::soft_wrap`, `composer_lines`).

| # | Behaviour | Keys | Change | Test |
|---|---|---|---|---|
| 30 | New line | `Ctrl+J`, `Shift+Enter` (where reported), `Alt+Enter` stays | map in `translate_input_key` | M |
| 31 | Line start/end | `Home`/`End`, `Ctrl+A`/`Ctrl+E`, `Cmd+←/→` | same | M |
| 32 | Up/Down | between rows of a multi-row draft; at the first/last row they recall/scroll as today | uses `soft_wrap` rows | M |
| 33 | By word | `Alt+←/→`, `Alt+B/F` | same | M |
| 34 | Delete | `Ctrl+W`, `Alt+Backspace` (word), `Ctrl+U` (to line start), `Ctrl+K` (to end), `Cmd+Backspace` | same | M |
| 35 | Paste | bracketed, multi-line is one insert; a form (one line) still joins it | `text_form` keeps `one_line`; the composer inserts as is | M |
| 36 | Width | wide (CJK) counted by display width; the box grows to `composer_lines`, then scrolls with the cursor row in view | exists; add the render test | R: a 3-row draft with a CJK row (picture `input`) |

One editor, used by the chat box, Find, New chat and `text_form.rs` (`TextForm` is the single trait the forms already share: the editing ops go on `InputState`, `dispatch_text_edit` maps them; no second copy).

**tui-textarea or not: not.** Assumption, not checked against the registry here (no network): it keeps `Vec<String>` lines with a row/col cursor, draws itself, and does not soft-wrap. Our composer needs soft wrap (`text::soft_wrap`) and a byte-offset cursor that `mentions::typed`, `pick`, `skill_ranges` and `InputState` consumers read. Adopting it means rewriting those and its undo/yank state we do not use. Own ops are about 100 lines over `buffer`/`cursor`.

**Terminal keys.** `Ctrl+J` arrives as `Ctrl+j` in raw mode (crossterm 0.28). `Shift+Enter` and `Cmd+…` need the kitty keyboard protocol: push `DISAMBIGUATE_ESCAPE_CODES` after `supports_keyboard_enhancement()` in `tui.rs` `enter_modes` (pop on leave), fall back to Ctrl+J / Alt+Enter / Ctrl+U/A/E when it is off. Assumption, to verify at build with a key probe in Ghostty: Ghostty may already send `Cmd+Backspace` as `Ctrl+U` and `Cmd+←/→` as `Ctrl+A/E`; then those work without the protocol.

### Interactivity and motion

| # | Item | Today | Change | Proof |
|---|---|---|---|---|
| 37 | Working mark animates | spinner exists | log end + deploy line use it | idle CPU: `scripts/tui_pty.py` runs `wsx chat` on a fixture chat with a busy host for 30 s; the child's `rusage` (`ps`/`top` cannot run here) divided by 30 s is reported with the build; the tick is `animation_ms`, redraw only when a frame changes. Target: the same as session mode with one working agent. |
| 38 | No jump of the reader | item 14 | | T |
| 39 | Wheel, click | wheel scrolls; click on links only | item 18 | T |

## Key model (one for Home, a chat, a thread, the Threads list, sheets)

Superseded by `docs/design/tui-keys/README.md` (two modes, `(x)word` hints, no Tab or `[ ]`, one table in `keys.rs`); the rules below are what that plan started from.

Rules:

1. **One cursor per screen** over what a pointer could tap: a message, a card, a `#n`, a link, a picture, a thread bar, a button's card, a list row. `j`/`k`/`↑`/`↓` move it; the view follows it; the wheel and `PgUp`/`PgDn` only scroll. `g`/`G` (`Home`/`End` outside the draft) go first/newest.
2. **Enter / click** does what a tap does there (open the thread, `#n`, link, file, sheet). **Esc / Backspace / right click** goes back one level, innermost first: confirm → draft (kept) → sheet (Deploy, file, media, Threads, help) → find → quote jump → thread → chat → Home → quit.
3. **A selected item shows its own actions on itself**, like the web's buttons: an approval card shows `[n Deny] [y Approve]`, an ask `[1 …] [r Reply] [d Dismiss]`, a task to land `[L Land]` or `[L Close]`, a private chat's changes `[A Apply] [D Drop]`, a Home row `[x Dismiss] [g Folder] [d Close]`, a message `[r Reply] [c Copy]`. Nothing acts on an item that is not selected; the letter is on the button. The existing `y/n` confirm line stays for the destructive ones.
4. **Tab, `[` `]` and the link cursor go away** (links are cursor stops; `1`-`6` stay as the letters on an ask's choices). `n`/`N` are find's only while a find is on.
5. **Footer: at most five** keys: `j/k move · Enter open · Esc back · i write · ? keys` (Home: `n new chat` for `i write`, `q quit` for `Esc back`). `?` opens the help sheet of this screen, grouped by what the keys do (picture `help`).
6. **One table.** A `const KEYS: &[Key]` per screen holds `{keys, when, act, group, help}`; the handler looks the pressed key up in it, the footer takes the entries flagged `foot`, the help sheet and the card buttons print `group`/`help`. A test fails when an entry has no help line or when a `match` arm handles a key outside the table. So hints, help and handling cannot drift.

Keys today → after (chat mode):

| Key today | Does today | After |
|---|---|---|
| `j`/`k`, `↑`/`↓` | scroll a line | move the cursor (view follows) |
| `Tab`/`Shift+Tab` | hidden selection over cards (approval, ask, copy, task, unread) | gone: cards are cursor stops |
| `[` `]` | third cursor over links | gone: links are cursor stops |
| `Enter` | write, or open link, or open card | open what is under the cursor |
| `i` | write | write (unchanged) |
| `y` `n` | approve / deny, only if a card is secretly selected | on a selected approval card, printed on it |
| `r` `d` | reply / dismiss on a secretly selected ask | on a selected ask (and `r` on any message) |
| `A` `D` `L` | apply, drop, land | on the selected copy/task card, printed on it |
| `1`-`6` | choose in a thread | printed on the ask's choices |
| `/`, `n` `N` | find, matches | unchanged, listed in `?` |
| `m`, `T`, `S` | media, threads, shell | unchanged, listed in `?` |
| `g` `G` | oldest / newest | first / newest stop |
| `Esc` | chain of `if`s | the stack above |
| `?` | static text (`help.rs` `CHATS`) | generated from the table |

Session-mode keys (`event.rs:474` `translate_key`) it meets: shared and kept as is: `j k h l`, `Enter`, `Space`, `?`, `q`, `x` (dismiss), `/` (search/find), `S` shell, `L` land, `y` confirm, `R`/`g` (Home rename/folder on `R`, `g` already differ). **Conflicts** (same letter, other meaning; modes never share a screen, so they stay and `?` lists them): `i` (session: next idle; chat: write), `n`/`N` (next attention; New chat on Home, find), `d` (delete; Close on Home, Dismiss on an ask), `m` (move; media), `T` (groups; Threads), `r` (alias; reply), `a`/`A` (next active; `A` apply), `[` `]` (jump project; removed in chat mode), `g` (assign group; folder on Home, newest in chat). No change proposed: renaming would break session muscle memory for a mode that has its own `?`.

## Web features left out, and why

| Web | Why not in a terminal |
|---|---|
| Push notifications, service worker, PWA install (`sw.js`, "PWA and push") | A terminal has no background page; the TUI is open or it is not. wsx's own notices (`ui/notice.rs`) cover it. |
| Pinch zoom, image viewer pan/swipe (`interact.js` `pointers`) | A terminal cannot zoom pixels. A picture opens in the system viewer (item 8). |
| Slide-to-Dismiss, long press for the folder sheet (`slide`, `press`) | Touch gestures. The same actions are keys on the selected row (`x`, `g`). |
| Drag a sheet down to close | Esc and right click do it. |
| Themes, fonts, CSS motion tokens (`web-themes.md`) | The TUI has its own palette (`ui/theme.rs`); motion is the spinner clock. |
| Camera/attach button, voice | Terminal attaches by paste or drop (`attach::from_paste`, present). |
| Hidden (n), searchable project sheet | Not built on the web yet (items 25, 26). |

## Pictures

120x40 (wide, with the sidebar) and 60x30 (narrow). Mocks of the planned screens, rendered by `render.mjs`.

| Screen | 120x40 | 60x30 |
|---|---|---|
| Main chat: working line, deploy note links, running deploy over the input | `chat-working-120x40.png` | `chat-working-60x30.png` |
| Approval selected, main chat, **before** | `approval-before-main-120x40.png` | `approval-before-main-60x30.png` |
| Approval selected, main chat, **after** | `approval-after-main-120x40.png` | `approval-after-main-60x30.png` |
| Approval selected, thread, **before** | `approval-before-thread-120x40.png` | `approval-before-thread-60x30.png` |
| Approval selected, thread, **after** | `approval-after-thread-120x40.png` | `approval-after-thread-60x30.png` |
| `?` help sheet | `help-120x40.png` | `help-60x30.png` |
| Deploy sheet | `deploy-sheet-120x40.png` | `deploy-sheet-60x30.png` |
| Home (unread dot, working, your turn, goal, row actions) | `home-120x40.png` | `home-60x30.png` |
| New chat with Project | `new-chat-120x40.png` | `new-chat-60x30.png` |
| Threads list | `threads-120x40.png` | `threads-60x30.png` |
| Input box, 3 lines with a CJK line | `input-120x40.png` | `input-60x30.png` |
| Scrolled reader: New line, `↓ 3 new` | `chat-scrolled-120x40.png` | `chat-scrolled-60x30.png` |

## Built so far

| Item | State |
| --- | --- |
| 1 deploy note `#n` and time as targets | built (reached by `[`/`]` and Enter or a click, the links the plan removes; the plan's one-cursor key model is not built): app test `a_deploy_note_opens_its_tasks_and_its_sheet_from_the_drawn_screen`; `deploy_end_line`, `links`, test `a_deploy_note_opens_the_tasks_it_put_live_and_the_commits_it_shipped` |
| 2 Deploy sheet | built in the file view (`open_deploy`); `deploy_view` moved to wsx-core, the web calls it |
| 3 working line at the log end | built: `ChatScreen::working`; the header says working only where the log does not (once), the layout is redrawn when the lead's step changes (`set_activity`); tests `the_log_ends_with_a_working_line_where_the_lead_holds_a_message`, app `the_chat_ends_with_the_working_line_and_a_running_deploy_stands_over_the_message_line` |
| 5 running deploy line over the input | built: `deploy_line`; the key bar no longer carries it |
| 30-35 editor: new line, Home/End, `^a` `^e`, words, delete, paste of lines | built for every text field through `dispatch_text_edit` (`TextForm::edit`, `input::edit_text`: the chat's message line and find, the forms, New chat's name, the session-mode prompt); session mode's search has no cursor, so only the deleting keys (`^w`, `^u`) work there and the moves do nothing; the paste keeps its lines in the message line only (the other fields are one line); test `the_editing_keys_work_in_the_find_and_in_a_form` |
| 32 Up/Down by drawn row | built: `InputState::move_row` over `soft_wrap` rows at the box's width, the column in display cells; Up on the first drawn row recalls history; test `up_and_down_in_the_message_line_walk_history_after_the_wrapped_rows_of_the_draft` |
| Owner's 8033: the box empties at send, a refused send gives words, quote and files back; prompt history (Up/Down) | built, tests `enter_empties_the_box_and_a_refused_send_gives_it_all_back`, `up_and_down_walk_the_owners_messages_and_keep_the_draft`, `up_and_down_move_between_the_lines_of_a_multi_line_text` |
| 28 your-turn thread row | the state word already has the attention tone (`state_color`); no change |
| Not built (left for a next step): 4, 6, 7, 8, 13-20, 23, 24-27, 29, the generated `?` and key table | see the audit table above |

Prompt history is a TUI feature the web's composer lacks: a web gap, not built there.

## Build order (steps 2 and 3)

1. wsx-core: `deploy_view` moved (item 2); the web calls it.
2. The key table and cursor (rules 1-6), `?` generated; Tab, `[` `]` removed; Esc stack (items 17, 18, 24).
3. The editor on `InputState` and the key mapping (30-36).
4. Chat log: working line, deploy line, deploy note and sheet, pending/queued bubbles, scroll hold, New line, Reply/Copy, picture targets (1-8, 13-16).
5. Home and lists: status line `news`, unread dot, Threads tone, project field, shared state function (19, 20, 23, 26, 28, 29).
6. Docs: a "TUI" column or section in each of `web-client-chat.md`, `web-client-tasks.md` naming the counterpart of each feature, and `docs/tasks.md` "TUI" for the key model.
