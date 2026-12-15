# TUI chat mode keys: two modes, hints in session mode's form

Goal (owner, 12-15, wsx 8047, 8052): `wsx chat` (Home, a chat, a thread, the task beside a chat, the sidebar, sheets) is mode-based, not modifier-based, and its footer reads like session mode's: `(x)word`, the key inside the word, the first letter where it is free.

Status: **built** (`crates/wsx/src/keys.rs`; tests `keys::tests` and, in `app/tests.rs`, `the_footer_names_the_mode_and_writes_hints_as_the_key_in_the_word`, `esc_walks_out_one_level_at_a_time`, `the_chats_keys_act_on_the_selected_card_and_the_old_ones_are_gone`, `write_types_every_key_and_a_backslash_enter_is_a_new_line`, `home_acts_by_the_letters_of_its_words`, `the_media_list_ends_in_a_load_more_line_the_cursor_reaches`). Where the build differs from the plan below: plain messages are not cursor stops (the stops are the cards and links; `r` on a plain message is not built); in the chat's footer `(esc)back` stands ahead of `(?)help`, because the release label takes the room at 60 columns and Esc is the one way out; Media's task filter reads `(F)ilter task`; `h` gives the keys back from the task beside the chat (the task stays drawn) and `l` goes in. Pictures are mocks (`tui.html`, drawn by `render.mjs`); the footer rows follow `fit_hints` (hints joined by two spaces, cut before the first that does not fit, after the mode badge).

## Pictures

| Screen | 120x40 | 60x30 |
|---|---|---|
| Normal, main chat, approval card selected | `normal-main-120x40.png` | `normal-main-60x30.png` |
| Write, main chat (the card stays lit, its buttons go) | `write-main-120x40.png` | `write-main-60x30.png` |
| Normal, task thread, approval card selected | `normal-thread-120x40.png` | `normal-thread-60x30.png` |
| Write, task thread | `write-thread-120x40.png` | `write-thread-60x30.png` |

For today's footer of the same screens see `docs/design/tui-parity/approval-before-*.png`.

## The model

1. **Two modes**, named by the footer's badge as session mode names its own (`status_regions` in `ui/mod.rs`; today `CHAT`/`LEAD`/`TASK`/`CHATS`/`HOME`/`ACTIVITY`/`ROUTINES`): `NORMAL`, where letters act, and `WRITE`, where every key types (the message line, find, New chat's name, a form field). `w`, `i` or Enter on the message line enters Write; Esc leaves it. Sheets, lists, the confirm line and the task beside the chat are Normal. The chat's lead or not is in the heading, not the badge.
2. **Esc is the one way out, innermost first:** Write → Normal (draft kept) → the open sheet, thread, kept find or task beside the chat → the chat list (the sidebar at a wide terminal) → Home → quit. Enter or `l` goes back in; `h` is Esc's twin one level only (on Home it folds). `^g`, `tab: task`, `tab: chats` and `tab: chat` go.
3. **One cursor.** `j`/`k` (arrows, wheel) move over what a tap could hit: a message, a card, a `#n`, a link, a thread bar, a button's card, a list row, a `Load more` row. Enter does what a tap does. `Tab` as "next card" and `[ ]` as "next link" go; a kept find makes the matches the stops (`n`/`N` go, they clash with Home's `n`). `PgUp`/`PgDn` and the wheel only scroll; `Home`/`End` go to the oldest and the newest.
4. **Hints** are `(x)word`, `(enter)open`, `(esc)back`, `(?)help`; no `Key: word`, no `^x`. The selected item's own actions come first, then `(w)rite`, `(?)help`, `(esc)back`, `(j/k)move`, then the rest: a narrow footer drops from the end. A letter is the first of its word where free on that screen; the less used of two takes another letter of its word, shown in place (`(D)rop`, `(L)and`).
5. **Modifiers only edit inside Write**, each with a plain path: `^a ^e` / Home End, `⌥←→` / arrows, `^w ⌥⌫ ^u ^k` / Backspace and Delete held, `⌥Enter` `^j` new line / a line ending in `\` then Enter (new). No action outside Write needs one.
6. **One table owns keys, hints and help.** The current tree has no such table (`docs/design/tui-parity` item "generated `?` and key table" is not built; the handlers are `match` arms in `task_chat.rs` `chat_key`/`threads_key`/`media_key`, `chat_view.rs` `task_key`, `home.rs` `key`/`rail_key`, and the hints are strings in `ui/task_chat.rs` `hints`, `ui/chat_view.rs` `detail_hints`, `ui/mod.rs` `chat_view_status`, the text in `ui/help.rs` `CHATS`). Build: one `const KEYS: &[Key]` per screen `{keys, when, word, help, foot}`; the handler looks the key up in it, the footer takes `foot` entries in order, `?` prints `help`. A test fails when a handled key has no table entry, help line or hint word.

## Letters, one meaning each across chat mode

| Letter | Means | Where |
|---|---|---|
| `w` (`i`, Enter) | write | chat, thread, Home sidebar (Enter) |
| `f` (`/`) | find | chat, thread |
| `r` | reply | a message or an ask |
| `a` | the item's yes: approve, apply, answer | approval, private chat's changes, a task to answer |
| `d` | the item's no: deny, dismiss | approval, ask, Home row |
| `D` | drop (destructive, capital) | private chat's changes |
| `c` | close | Home chat row, a task to close |
| `L` / `H` | land / hand back (as session mode) | task card, thread, task beside the chat |
| `m` `t` `s` | media, threads, shell | chat, thread, task beside the chat |
| `n` `e` `g` `u` | new chat, edit name/lead/agent, group (the folder), usage | Home |
| `o` `f` `F` | open file outside, filter kind, filter task | Media sheet |
| `1`-`6` | choose in an ask | thread |
| `y` `n` | yes, no | only on a confirm line (one-key prompt; Enter is yes, Esc no) |
| `j k h l g G` `PgUp PgDn` | move, out, in, first, newest; scroll | everywhere |

Clashes with session mode (never on one screen; `?` in each mode lists its own): `a` (session: next active), `d` (delete), `c` (none), `e` (edit: same), `f` (none), `g` (assign group: Home's folder, same idea), `i` (next idle: write is `w`, `i` its alias), `m` (move), `n`/`N` (next attention), `r` (alias), `s` (add session; `S` shell), `t` (none; `T` groups), `u` (add routine), `x` (dismiss: Home's dismiss moves to `d`), `[`/`]` (jump project: gone here). Chat mode keeps its own letters; session muscle memory is untouched because the modes never share a screen.

## Tables: key today → key after

Footer shows the first row group in order; `(esc)back` is `(esc)quit` on Home, `(esc)clear` while a find is kept.

### Home (the list; the sidebar at a wide terminal shares these keys)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `j k ↑ ↓` | same | `(j/k)move` | move over chat rows |
| `Enter` | `Enter`, `l` | `(enter)open` | open the chat |
| `n` | same | `(n)ew chat` | New chat in the row's project (name only; the first message seeds the goal) |
| `d` | `c` | `(c)lose` | close the chat (`y` confirms; log and notes stay); with changes not applied: `(A)pply`, `(D)rop`, `(esc)cancel` (table `UNAPPLIED`) |
| `x` | `d` | `(d)ismiss` | dismiss the row; a new message lists it again |
| `R` | `e` | `(e)dit` | rename chat and lead, agent |
| `g` | same | `(g)roup` | put the chat in a folder |
| `h Space` | `h Left Space` | none (in `?`) | fold the row's folder (Space folds or opens it); `l` and `→` open it, as Enter does |
| `u` | same | `(u)sage` | usage of every project; its sheet: `(u)tokens` cost or tokens, `(a)gent` the next agent, `(esc)back` (`q` too); table `USAGE` |
| `Tab` | same | `(tab)switch` | Home, Activity, Routines (a screen switch, not a focus move; stays) |
| `?` | same | `(?)help` | the sheet |
| `Esc` `q` | same | `(esc)quit` | quit (Activity and Routines: Home) |
| Routines: `r` `e` | `r`, `Space` | `(r)un` `(space)on/off` | run now; turn on or off (session mode's Routines keys) |

Badge: `NORMAL` (today `HOME`, `ACTIVITY`, `ROUTINES`: the screen's name is already drawn in its tab row).

### Chat (main chat or another chat, the message cursor in the log)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `i` `Enter` | `w` `i` `Enter` | `(w)rite` | enter Write (Enter on a message with a thread opens it) |
| `y` / `n` on an approval | `a` / `d` | `(a)pprove` `(d)eny` | asks `(y)es (n)o` first, as today |
| `r` / `d` on an ask | `r` / `d` | `(r)eply` `(d)ismiss` | reply in its thread; dismiss |
| `r` on a message | `r` | `(r)eply` | reply in the message's thread (tui-parity audit) |
| `A` / `D` on a copy card | `a` / `D` | `(a)pply` `(D)rop` | apply or drop a private chat's changes (confirm line) |
| `L` on a task to land or close | `L` / `c` | `(L)and` `(c)lose` | land it; close it |
| `Enter` on a card, `#n`, link, thread bar | same | `(enter)open` | open what a tap opens |
| `Tab` `Shift+Tab` | gone | | cards are cursor stops |
| `[` `]` | gone | | links are cursor stops |
| `j k ↑ ↓` | same, by stop | `(j/k)move` | move the cursor; the view follows |
| `PgUp PgDn` wheel | same | none | scroll a page / lines |
| `g` `G` | `Home` `End` / `G` | none (in `?`) | oldest loaded / newest (`g` goes to Home's group) |
| `/` then `n` `N` | `f` (`/`); `j`/`k` over matches | `(f)ind` | find: Enter keeps it, Esc clears it |
| `m` | same | `(m)edia` | Media sheet |
| `T` | `t` | `(t)hreads` | Threads list |
| `S` | `s` | `(s)hell` | shell in the main checkout |
| `^g` | `Esc` (walks out) | | gone |
| `Esc` | same | `(esc)back` | the walk-out of model rule 2 |
| `?` | same | `(?)help` | the sheet, generated from the table |
| `PgUp` in Write | same | | scrolls the chat too, as today |

### Thread (a thread of the chat, or a task's thread)

Chat's table, plus:

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `1`-`6` | same | `(1-3)choose` | send that choice of the open ask |
| `L` on a land ask | `L` | `(L)and` | opens the task beside the chat with its question |
| `Esc` | same | `(esc)back` | closes the thread (a kept find first) |

Badge `NORMAL`; the heading says `› Thread`.

### Task beside the chat (keys on it, from `Enter`/`l` on a `#n`/task card; wide: drawn beside, narrow: fills the pane)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `j k` | same | `(j/k)move` | scroll |
| `L` | `L` / `c` | `(L)and` / `(c)lose` | land, close (confirm line) |
| `H` | `H` | `(H)and back` | hand back |
| `a` | `r` | `(r)eply` | the chat's message line with `#n` in it (the web's Answer) |
| `S` | `s` | `(s)hell` | shell in the task's working copy |
| `Tab` (`tab: chats`, `tab: chat`) | `Esc` | `(esc)back` | close the task, the chat has the keys again |
| `Esc` | same | | one level: the task closes |
| `y` `n` | `y` `n` | `(y)es` `(n)o` | the confirm line only |

Today `a` on this screen is Answer and on an approval card Approve is `y`: after, `a` is yes on cards and Answer takes `r`, the word the chat uses.

### Sidebar / chat list (wide terminal: the left pane when the chat has stepped back)

Same as Home. `Enter`/`l` goes into the chat (today `Enter` write), `Esc` goes to Home (today `Esc: quit`); `(tab)Activity` goes (Tab's screen switch stays on Home only).

### Threads list (`t`)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `j k` | same | `(j/k)move` | move |
| `Enter` | `Enter`, `l` | `(enter)open` | open the thread; on the last line (`Past threads`) show the past ones |
| `Esc` | same | `(esc)back` | back to the chat |

### Media sheet (`m`)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `j k`, `g G` | `j k`, `Home End` `G` | `(j/k)move` | move |
| `Enter` | `Enter`, `l` | `(enter)details` | the item's details, then Esc back |
| `o` | same | `(o)pen` | the file in its app |
| `v` | `f` | `(f)ilter` | next kind (all, image, audio, ...) |
| `t` | `F` | `(F)ilter task` | next task; `t` is the chat's Threads |
| `n` more | `Enter` on the last row `Load more` | `(enter)details` | next page (one cursor) |
| `Esc` | same | `(esc)back` | back to the chat |

### File view (a file or the Deploy sheet)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `j k`, `g G` | `j k`, `Home End` `G` | `(j/k)scroll` | scroll, top, end |
| `Esc` | same | `(esc)back` | close |

### Confirm lines (approve, deny, land, apply, drop, hand back, close chat)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `y` `Enter` | same | `(y)es` | do it |
| `n` `Esc` | same | `(n)o` `(esc)cancel` | cancel |

### Help sheet (`?`)

Lists every key of the screen it opened over, grouped by what it does (move, open, write, find, on a selected card), printed from the screen's `KEYS`. `j/k`, `PgUp/PgDn`, `Home/End` scroll; Esc closes.

### Write (the message line, find, New chat's name, a form field)

| Key today | Key after | Hint | Does |
|---|---|---|---|
| `Enter` | same | `(enter)send` | send (find: keep, back to Normal with the matches as stops) |
| `Esc` | same | `(esc)back` | close an open `# @ /` list first, then Normal; the draft stays |
| `⌥Enter` `⇧Enter` `^j` | same, plus `\` `Enter` | `(⌥enter)new line` | new line |
| `↑ ↓` | same | `(↑/↓)history` | earlier messages; between drawn rows of a longer text |
| `Tab`, `Enter` on a list | same | `(tab)pick` (only while a list shows) | pick `# @ /` entry |
| `Home End ^a ^e`, `⌥← ⌥→` | same | none (in `?`) | line start/end; by word |
| `^w ⌥⌫ ^u ^k` | same | none (in `?`) | delete word before, line before, line after |
| `⌫` at start | same | none | drops the last attachment |
| paste, drop a file | same | none | text (long: a file); attach |
| `?` | same | none | types a question mark |

Badge `WRITE` (a different tone from `NORMAL`, picture above). `PgUp`/`PgDn` still scroll the chat.

## Checks planned for the build

- App key-path tests (`crates/wsx/src/app/tests.rs`) per screen: each key of its table does its action; Esc walks out one level at a time from Write to quit; no table row outside Write needs a modifier.
- A test that every handled key has a table entry with a help line, and every `foot` entry a hint word whose bracketed letter is in the word.
- TestBackend render tests of the footer at 60 and 120 columns for Normal (approval selected) and Write, and Home.
- Remove: `Action::ChatRail`, the `^g` arm (`event.rs`, `dispatch.rs`), `Region` Tab cycles (`chat_view.rs` `task_key`, `dispatch.rs`), `Action::InputTab` and `step_link`/`links` stepping in `chat_key`, the `Key: word` strings, `help.rs` `CHATS`; update `docs/tasks.md` TUI section and `ui/help.rs`.

## Choices the build makes unless the owner says otherwise

- `w` is the shown key for Write, `i` and Enter stay (the owner's words) as listed aliases.
- Plain messages are cursor stops (so `r` can reply to them); Enter on one with no thread enters Write.
- A new line with no modifier is `\` then Enter.
- Media's two filters are `f` and `F`; Home's dismiss moves from `x` to `d`, its close from `d` to `c`.
