# Private chats: mockups and the leak paths

Task 597. Owner (wsx chat): "private mode … only runs on local", "without sending request outside"; approved as plan 1.
Built as shown (see "Built" at the end); the pictures are the mockups the build followed.
Vet notes: `model-roles-private-vet.md` (task chats notes).

## The pictures

`render.mjs` draws the web ones from the client's own `app.css` and markup (`node docs/design/private-chats/render.mjs`, light and dark, 390 px at 2x and 1280 px, `design-lint.js`: 0 errors). Only the lock mark and the switch's words are new.

| Screen | 390 px | 1280 px |
|---|---|---|
| Home: the private row has a lock and "Private" after its name | ![](home-390-dark.png) | ![](home-1280-dark.png) |
| New chat, local agent chosen: *Private* switch on | ![](new-390-dark.png) | ![](new-1280-dark.png) |
| New chat, a remote agent: the switch is off and says why | ![](remote-390-dark.png) | ![](remote-1280-dark.png) |
| The chat: the heading carries the mark, a status line says where the text stays | ![](chat-390-dark.png) | ![](chat-1280-dark.png) |

Light: the same names with `-light`. TUI (`tui.html`, one picture, 80 columns): ![](tui-80.png)

- **Private is a switch in New chat** (web sheet; TUI form line `private:`, `Space` toggles). It is under *Agent*, because it follows it: on a remote agent (Claude, or a Pi entry whose endpoint is not on this Mac) it is off and disabled, with "Needs a local agent". Picking a local agent turns it on by default; the owner may turn it off before Create. After Create there is no switch: the flag never goes off.
- **The mark** is a lock and the word *Private* (web), `private` (TUI), on the chat's Home row after its name, in the chat's bar, in the TUI chat's heading. Not a colour alone.
- The owner reads and writes a private chat as any chat; the only difference is the mark and the status line "Private: this chat's text stays on this Mac".

## Leak paths (found in the code, with file:line)

The flag `private` lives in `chat.json` (`ChatFile`, `crates/wsx-core/src/task/chats.rs:294`), set by `chats::create` (`:567`). Four callers pass it: `task_new_chat.rs:150` (TUI), `task/cmd/chat.rs:318` (CLI), `task/owner.rs:277`, `wsx-web/src/tasks.rs:936`. Each row below is closed at its one owner, which asks `chats`.

| # | Leak | Where it happens today | Closed at |
|---|---|---|---|
| 1 | `wsx chat search` and `memory recall` find a private line | the digest takes every chat: `memory/index.rs:366` (`catch_up_chats` over `chats::all`); the corpus search `memory/ir.rs:179`, `memory/backend.rs:594`; the CLI `task/cmd/chat.rs:181` | `catch_up_chats` skips a private chat; nothing of it is ever a doc |
| 2 | `wsx chat read --chat <private>`, `chat list`, `chat goal` by a Claude chat | `task/cmd/chat.rs:119` (reads any chat of the project), `chats::rows` `:762` (goal) | the CLI refuses a private chat unless the actor is the owner or that chat (`chats` owns the test) |
| 3 | The ledger and Home lines a Claude lead reads | `wsx-core/src/task/ledger.rs:185` (`open_rows`: `goal`, `last_reply`, `title`), `:195` (needs of every chat); `needs.rs:182`, `:251` (`chat::asking` lines) | a private chat is a row `{name, private}` in a ledger or summary a Claude agent reads; the owner's web and TUI keep the full row |
| 4 | Private agent: `wsx chat say --to <chat>` / `--from-chat -p <project>` | broker `task/broker.rs:371-411` (`reach`), cap `Notify` `task/args.rs:580` | `Policy::of` (`wsx-core/src/task/policy.rs:334`) cuts a private chat's role: no `Notify` to a chat, so `say` is refused with a reason |
| 5 | Private agent: `wsx memory add` | `broker.rs:320-361` (`run_memory`, `memory_pin`); cap `Remember` | same cut: no `Remember` |
| 6 | Private agent opens a task: the goal and every later line go to a Claude worker | `task new` is open to every chat (`policy.rs` `Chat` caps are `ALL`) | same cut: no task verbs, no `chat new`, no `project` commands |
| 7 | A Claude chat says to a private chat and the private chat's reply lands in the sender's log (a message between chats is a peer bubble in the other's log) | `broker.rs:395` (`say --to`) | `reach` refuses a `--to` that names a private chat |
| 8 | Stand-in: a limited private agent's text goes to a remote agent in `tasks.chats.standIns` | `chat_runner.rs:1380` (`held_until`), `:1418` (`stand_in`), `agent.rs:358` (`fallback`), `:383` | for a private chat the list is filtered to local entries; the local-model floor (`floor.rs`) always qualifies |
| 9 | Egress: loopback allowed on every port, so a local forwarder is reachable | `task/boundary.rs:441-446` (`allow network-outbound (remote ip "localhost:*")`), docs/tasks.md:236 | a private chat's profile allows `localhost:<model port>` only (port from the agent's `baseUrl`, `boundary.rs:247-290`, `remote_host` `:556`); no proxy |
| 10 | Web push: the push text of a need or an alert passes through the push service (APNs / FCM), outside this Mac | `wsx-web/src/tasks.rs:1642` (`flush_alerts`), `:1748` (`flush_needs`), `events.rs:488` | a private chat's item pushes as "A private chat needs you", no name, no words |
| 11 | A Claude agent reads the chat's files: a trusted profile denies only secrets | `boundary.rs:182` (`deny_read = secrets`); chat folder, Pi's session store | the profile adds the folders of the private chats existing at launch to `deny_read` (gap: a private chat created while a Claude agent already runs; see question 3) |
| 12 | Retrospect and daily routines read the main chat's log | `scripts/retrospect.py:209`, `:275` (home folder log) | a private chat is never the project's main chat (create and `chat main` refuse it), so no routine reads it |
| 13 | Attachments | `wsx-core/src/task/media.rs:128` (Media over `chats::all`) | the owner's web Media keeps them; any path that serves a Claude agent skips a private chat (same test as #2) |
| 14 | The owner quotes or forwards a private line into a Claude chat (`@`, `#`, Reply, paste) | the composer | the owner's own act: not blocked. A one-line note is offered, see question 4 |

"Local agent" has one definition, moved to `wsx-core` so `chats::create` can refuse a non-local one: the Pi model's provider `baseUrl` (or the floor's) is on loopback (`boundary.rs` `models_json_url` and `remote_host` today). Not local: Claude, any remote `baseUrl`.

## Build plan (after the owner's pick)

1. `chats`: `ChatFile.private`, `create(…, private)`, `is_private(dir)`; `create` refuses a non-local agent; `set_main` and a first chat refuse it (a project's first chat stays main, so a private chat is never first). One test file in `wsx-core/tests`.
2. Memory and CLI (#1, #2, #13), ledger and needs (#3), push (#10), each reading `chats::is_private`.
3. `policy.rs` cut and `broker.rs` refusal reason (#4–#7); `agent::stand_in` and `chat_runner` (#8); `boundary.rs` and `egress` (#9, #11).
4. Screens: web sheet and Home row and bar, TUI form line, Home row and heading; docs (tasks.md, web-client-tasks.md, memory.md).

Proof, one integration test per path in `crates/wsx/tests` or `wsx-core/tests`: a Claude chat's `chat search` and `memory recall` do not find a private line; the private agent's `say --to` and `memory add` are refused with the reason; its stand-in is never remote; its profile refuses a loopback port other than the model's (`boundary-profile` output for a private chat); then `wsx task check-run` on the final head.

## Questions for the owner

1. **A private chat opens no tasks.** A task's goal and every line go to a Claude worker, so the private agent may only talk to you (read the ledger, recall memory, answer). Is that right, or should it open tasks on a local worker? Assumed: no tasks.
2. **Never the main chat.** A project's first chat is its main chat today; a private chat is never first or main (the lead stays Claude). Assumed.
3. **Claude agents and the chat's files (#11).** A trusted Claude agent reads any file but secrets, so it could `cat` a private chat's log. I would deny the folders of private chats in its profile at launch; a chat made after a Claude agent started stays readable by it until its next launch. Accept, or restart Claude hosts when a private chat is created?
4. **Your own paste.** Quoting a private line into a Claude chat is yours to do; wsx will not block it. A one-line note when you quote from a private chat into another chat: wanted?

## Answers and what was built

The owner's answers: 1 yes (a private chat opens no tasks), 2 yes (never the main chat), 3 "maybe yes, but mark the files a private agent creates or edits", 4 not built.

**Row 15, files the private agent creates or edits** (the lean pick): it writes **only inside its own chat folder**, which every other agent's profile denies to read. Nothing it makes is in the repo or the main checkout, so there is no path to record and no file to mark in the web and TUI file views, and no commit of such a file exists. Why not the recorded paths: they need the tool calls or the boundary's log, a list that every Claude profile reads at launch, and a mark in two file views; the folder rule is one profile line (`Boundary::private`, `deny_read` of `chats::private_dirs`) and it holds for what the agent does by hand through `bash` too. The cost: the private agent cannot edit the project in place; it says what to change and the owner moves it out. Closed with it: its `TMPDIR` and its Pi conversations are in the folder (`tmp/`, `sessions/`), no project overview, no listed volume, no adapter folder is writable for it.

Differences from the pictures: the chat's bar has the lock and *Private* (its tooltip is "Private: this chat's text stays on this Mac"); the status line inside the log is not drawn. The switch's words are as drawn.

| Leak | Closed at | Proof |
|---|---|---|
| 1 search, recall | `memory::index::catch_up_chats` | `private_chat.rs` `another_chat_finds_no_line_of_a_private_chat` |
| 2 read, ledger, goal, 3 | `cmd/chat.rs` `chat`, `ledger::for_agent` | `a_claude_agent_reads_nothing_of_a_private_chat` |
| 4 5 6 say, memory add, tasks | `Policy::private`, `broker::reach` | `a_private_agent_sends_nothing_and_writes_only_its_own_folder`, `policy::tests` |
| 7 a Claude chat's say to it | `broker::reach` | `a_claude_agent_reads_nothing_of_a_private_chat` |
| 8 stand-in | `agent::fallback`, `agent::stand_in` | `agent::tests::a_private_chats_stand_in_runs_on_this_mac` |
| 9 egress | `Boundary::profile` | `a_private_agent_sends_nothing_and_writes_only_its_own_folder` (a real loopback port) |
| 10 push | `wsx-web` `wrote`, `watch_overview` | |
| 11 15 files | `Boundary::new` (`deny_read`), `Boundary::private` | the two tests above |
