# Owner search: Home and a chat's Find use the leads' search

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/owner-search` names it)._

Owner (wsx 7547, 7629): the search the leads use (`wsx chat search`) for the owner too, on Home and inside a chat, connected to the chat UX. This is the design; nothing is built. Pictures are in this folder (`mockups.mjs` draws them: `CHROME_BIN=<chrome with --no-sandbox in a sandbox> node docs/design/owner-search/mockups.mjs`).

## The design in one page

| Where | What the owner does | What shows |
|---|---|---|
| Home | types in one field above the Chats list | the list becomes ranked hits from every chat; chips cut them: **Your turn**, **Chat: …**, **Tasks**, **Decisions** |
| A hit | taps it | by kind ("Tapping a hit" below): a message opens its thread or the main chat at that message, scrolled and marked; a task opens its thread; a decision opens a sheet with the line |
| In a chat | taps the existing search icon | the Find bar, and under it the ranked hits of this chat (chip **All chats** widens it); in-place marks stay |
| A hit in a chat | **Quote**, only on a hit that carries `quote` | the composer gets the leads' `> message <id>` line |
| Composer | types `#words` (today: tasks by title) | the list also shows this project's message hits; picking a task or message inserts its `reference` (`wsx#612`, `wsx:7590`) |

Pictures, web 390 px dark (the first is the one to judge) and the same four in the TUI at 80 columns:

| Home with results | A chat's Find | The hit opened | `#` pick in the composer |
|---|---|---|---|
| web-home-results-390.png | web-chat-find-390.png | web-hit-opened-390.png | web-composer-pick-390.png |
| tui-home-results-80.png | tui-chat-find-80.png | tui-hit-opened-80.png | tui-composer-pick-80.png |

The words are the same on every picture (`land button`): the same four hits in the same order, so what changes from screen to screen is the screen, not the data.

### A hit

`chat · thread` in bold (the main chat is only its name; inside one chat only the thread), who (owner, lead, a chat) or a kind label (`decision`, `task`), the excerpt of at most two lines with the matched words marked, the time on the right. Same marks as Find today (`::highlight(find)`; the current one filled). The count line says `4 hits in 3 chats · 41 ms`, so a slow search shows itself.

### Tapping a hit

A hit's `kind` decides, because only messages and replies have an `id` (`line_hit`, `backend.rs:250-258`):

| Kind | Carries | Tap does |
|---|---|---|
| `message`, `reply` | `id`, `chat`, new `thread` | opens that thread (or the main chat) at the message through `around=<id>`, scrolled and marked |
| `task`, `result`, `history` | `task` (reference `<project>#<n>`) | opens the task's thread `task-<n>` in the chat that started it (the build sets `chat` and `thread` on the hit); the marked words are in the story rows there |
| `decision`, `memo` | no `id`; reference is the file (`<project>:notes/decisions.md`), the line is the hit's `text` | opens a sheet over the results with the whole line, who and when; if the line names a task (`- #612: …`, which the index already reads into `task`) the sheet has an **Open #612** button. Back closes the sheet to the same results. It does not jump into the file: no web page shows `notes/`, and the line is all there is to show |

Not pictured: the decision sheet (a sheet with the line and one button). The Decisions chip is `kind` in `decision`, the Tasks chip `kind` in `task`, `result`, `history`.

### Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Idle: Home / chat open
  Idle --> Typing: a key
  Typing --> Results: 250 ms pause, GET api/search
  Results --> Typing: a key (the old hits stay until the new ones come)
  Results --> Opened: tap a hit (a message: around=<id>; a task: its thread; a decision: a sheet)
  Opened --> Results: back (the query and hits are kept)
  Opened --> Composer: Quote
  Results --> Idle: clear or Esc
  Opened --> Idle: close the bar (marks go)
```

State lives in the page, not on the server (build decides the store; `openOverlay`/route state in `store.js` are the candidates): back from an opened hit returns to the same query and chips. Ends at: clear the field, close the bar, or leave Home.

## What moves in the code (no second copy)

The ranking is already in `wsx-core`: `memory::backend::lines`, `Engines::configured`, `index::Target` (wsx-web already depends only on core). `wsx chat search` (`crates/wsx/src/task/cmd/chat.rs` `search`) only builds the targets from the config and prints. So:

| Moves from the CLI into wsx-core | Why |
|---|---|
| building `Vec<Target>` from the config (project or `--all`) | the web needs the same list; today it is a closure in `search` |
| the answer as JSON incl. `ms` (`serde_json::to_value(&found)` + `ms`) | one shape for the CLI `--json` and `GET api/search` |

What the hit lacks today and the build adds **in core** (the CLI gains it too):

- `thread` (`message-<id>`, `reply-<id>` or `task-<n>`, `chat_host::Thread`'s text form): `Doc` has none; the web needs it to open the thread. The id of a message resolves it from the chat log.
- `text` and `marks`: today `line` is `first_line(&doc.text)`. A hit needs the excerpt around the first match and the character ranges of the matched words in it. The ranges are computed in Rust with the engine's own tokenizer (`each_token`: CJK bigrams, lower-casing), so the browser does not re-implement tokenising.
- `terms`: the typed words as the engine cut them, so `find.js` marks the loaded text with the same words.
- filters beside `only` (task): `chat`, `kinds` (the chips; `Kind` already names them) and `your_turn` (hits whose thread is `ThreadState::YourTurn`, `task/thread.rs`).

The ranking itself is not touched: BM25 over the digests (or `ir` when `memory.engine` says so). Each project is a separate collection under `ir`; `--all` merges by score, as today.

**One difference to decide in the build:** the engine matches whole words (`button` does not find `buttons`), while Find today matches any text typed. For a field that fills as you type that would feel broken, so the pictures assume the **last typed word also matches as a prefix** (`butt` finds `buttons`; the whole token is marked). `land` does not find `lands`. This needs a prefix pass in `rank` for the last term; cheap, and the CLI gets it too.

### Opening a hit

Reuses the quote tap (`reply.js` `quote-jump`, `GET api/tasks/<id>/chat?around=<id>`, `Around(id, before)` in `docs/tasks.md` "Log window"): it already opens the thread or the main chat at a message of any age. The one addition: the search words ride along, so the Find bar opens on them with the opened message as the current match.

### Find in a chat: one control

The icon and bar stay. The typed words go to the same call as Home (scoped to this chat, `All chats` chip to widen) and the hits list shows under the log; the marks of the loaded text stay (`terms`). Tapping a hit uses `around`. `↑`/`↓` step the hits in the order the list shows (ranked), the count is `n/m` of that list. That drops today's `Find(words)` read (`?find=` and `Window::Find` in `task/chat.rs`): `around` loads any hit, so the whole-log "from the oldest match" read goes, a net removal. What it costs: ↑ no longer means "older" (ranked, not by time); a time order is one chip away if the owner wants it.

### Chat link

- **Quote** on a hit: puts the line the leads use (`QUOTE_REF` + id: `> message 7590`) in the composer; sending it is the existing quote path (the reader gets a tap to the original). It shows only on a hit that carries `quote`: `line_hit` sets it for a message or reply in the project's **main chat** when that project is the asker's own (`backend.rs:278-283`). A hit from another chat or project (Home, or Find with **All chats**) has none and shows no Quote button, and neither do tasks and decisions. The pictures show it only where it applies (this chat's Find, the opened wsx hit). Widening it (a quote line that names a chat or project) is a change to `QUOTE_REF`'s reader, not part of this design.
- **`#words`** in the composer: `#` already opens a list of this project's tasks (`LIST_LABELS` in `tasks.js`: `#` Tasks, `@` Chats, `/` Skills). It gains the same call's hits under the tasks, **messages only** (three at most, this project's, as the list is), and picking a task or a message inserts its `reference` (`wsx#612`, `wsx:7590`). Decisions are not offered: a decision's `reference` is the whole file (`wsx:notes/decisions.md`), not the line the pick shows, so it would insert something other than what was picked. A task found by what was said in it, not only by its title, comes with it. `@` and `/` stay as they are.

The one real choice: **Quote only** (smallest) or **Quote + `#`** (the fourth picture). Recommended: both; `#` is the same call and an existing list, no new endpoint.

### Left as it is, and docs the build changes

- A session's chat finds in the timeline the server reads (`docs/web-client-chat.md` "Find"), not in a chat log. Assuming the engine indexes chat logs and tasks only (not verified), that Find keeps today's in-place read; the hits list is for chats.
- The build updates `docs/tasks.md` "Search" (it says the web and the TUI have no search box), `docs/web-client-chat.md` "Find" and `docs/web-client.md` (Home), and drops the `?find=` words there.

## Captions of the pictures

1. **Home with results** (web, TUI): `land button` over every chat; four hits (a message in a thread, a lead message, a decision, a task); the hits of other projects carry no Quote.
2. **A chat's Find** (web, TUI): the hits of wsx's main chat under the log, the first one marked in place; Quote on each, because they are main-chat messages of the asker's project.
3. **The hit opened** (web, TUI): the thread opened at the owner's message, marked as the current match, with Quote in the bar.
4. **`#` pick** (web, TUI): `#land` in the composer lists two tasks and one message of this project; the quote line above the input came from Quote.

The TUI pictures are drawn as text at 14 px with the font's own line height, so box lines join as in a terminal (the earlier gaps in the `│` sides were the picture's 20 px lines, not the characters).

## How it is verified

- **Same words, same hits.** One Rust test builds a fixture store (two projects, a thread, a task, a decision), runs `wsx chat search --all --json <words>` as a process and calls the web's `GET api/search` handler in process, and asserts the same `reference` list in the same order, plus the same `marks`. It lives where both are reachable (the `wsx` crate, which depends on `wsx-web`). The words include a prefix (`butt`) and a Korean word (CJK bigrams).
- **The web half in a browser:** a node test on `find.js` that the marks of `terms` land on the same words as `marks` of the excerpt.
- **Design lint** on the four web screens at 390 px (the mockups here already pass it: 0 errors).

### Latency

Measured today, on this machine, a debug build, 3 runs each, process start included:

| Command | Time | Note |
|---|---|---|
| `wsx memory search --kind message --limit 10 --json "owner search"` run in `~/ws/wsx` | 120, 129, 134 ms | the wsx project's transcript index |
| the same in `~/ws/iam-studio` | 84, 94, 99 ms | answered by the same wsx project (same 6477-byte answer): a worker's search is scoped to its own project, so this is **not** iam-studio's log |

`wsx chat search` itself refuses a worker ("not for the worker role"), and `--all` over wsx and iam-studio cannot be timed from a task. The build step measures it where the owner's role runs it (`ms` is in `wsx chat search --all --json`), on both real logs, before and after.

Targets, on the owner's real wsx and iam-studio logs, release build, warm index:

| Search | Target |
|---|---|
| one chat or one project | answer in 150 ms |
| `--all` (every registered project) | answer in 300 ms; the typing pause (250 ms) is on top, so the list is up in about half a second |
| first search after a log changed (digest catch-up) | 1 s, and the count line says so while it is still working |

If `--all` misses 300 ms the fallback is the already-built index per project searched in parallel, not a lower quality.

## Not decided here

- The `#` pick (above) is the one choice offered.
- Whether ranked or newest-first is the default order of a chat's Find list (ranked is recommended: it is what the owner asked for, "ranked hits list, then jump").
