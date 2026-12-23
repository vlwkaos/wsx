# Web client workstreams

The web side of the unified workstreams ([design/unified-workstreams.md](design/unified-workstreams.md)): the Front, work chats, epics and proposals of a project, with Settings > Models and Usage. The old task and chat screens (Home rows per chat, Threads, For you, looks, task pages, `api/tasks/*`, `api/chats/*`) are gone. The server reads and changes the workstream store through `wsx_core::workstream` (`crates/wsx-web/src/workstreams.rs`); the browser only names a numeric project id, a workstream, epic, proposal or item id and its text. Every route checks the chat panel, the capability and the grant: reads need `task_view`, changes also `task_act` and the shared message rate limit. A project outside the grant answers 404.

| Route | Needs | Answer |
|---|---|---|
| `GET api/workstreams` | `task_view` | `{projects}`: one summary per granted project for Home: `front` (the project has a stored Front), `project`, `name`, `project_id`, `workstreams`, `active` and `active_title` (the work chat running now), `queue`, `proposals` (waiting for an owner action), `stopped`, `last_message` (`{author, body, created_ms}`) and `last_at_ms` |
| `GET api/workstreams/<project>[?workstream=\|companion=][&rev=][&limit=][&chats=all]` | `task_view` | the conversation: the Front, or one work chat (`workstream`) or epic (`companion`), with its messages (the newest 200, `limit` raises it, `messages_more` counts the rest), proposals, queue, settings, the chats list (the 30 newest parked ones, `chats=all` for the archive and search) and `stopped`. `rev` is the page's last reply's: while the file, the stop, the window and the view are the same the answer is `{unchanged: true}` with no state |
| `GET api/workstreams/<project>/skills` | `task_view` | `{skills}`: the owner's skills, read once per project as a composer opens, for the `/` list and the skill words |
| `POST api/workstreams/<project>/say` | `task_act` | the owner's message to the Front, an epic or a work chat (`text`, `workstream`, `companion`, `thread`, `tags`, `files`, `attachments`); it also ends a project stop ([tasks.md](tasks.md) "Stop all") |
| `POST api/workstreams/<project>/peer` | `task_act` | one peer message between two conversations (`from`, `from_companion`, `to`, `to_companion`, `text`, `attachments`) |
| `POST api/workstreams/<project>/workstreams`, `.../companions` | `task_act` | a new work chat (`title`, `goal`, `adapter`, `model`, `effort`, `level`, `private`) or epic |
| `POST api/workstreams/<project>/model` | `task_act` | switch a conversation's model (`workstream` or `companion`, `adapter`, `model`, `effort`, `level`); the cache is kept when the pair is unchanged |
| `POST api/workstreams/<project>/lanes` | `task_act` | `{lanes?, worker?}`: how many work chats run at once and the model a new one starts with |
| `POST api/workstreams/<project>/items/<item>/route\|backlog\|pin` | `task_act` | route a queued item to a workstream, park it in a group, pin it |
| `POST api/workstreams/<project>/proposals/<proposal>/land\|retry\|review` | `task_act` | land a ready proposal (or record its pull request URL), run it again, accept or reject it at a reviewer `level` |
| `POST api/workstreams/<project>/messages/<message>/retry` | `task_act` | send a failed message again |
| `GET api/workstreams/<project>/proposals/<proposal>/evidence/<index>` | `task_view` | a proposal's evidence file |
| `GET api/workstreams/<project>/routines` | `task_view` | `{routines, counts, error?}` (at most 100) from wsxd's scheduler, without starting it: `name`, `enabled`, `trigger` (cron or `event:<kind>`), `running`, `next_run_epoch`, `agent` (an agent routine) and its `workstream`, `last_status`, `last_exit`, `last_finished_epoch`; `{routines: [], error}` when the scheduler does not answer |
| `POST api/workstreams/<project>/routines/<name>/<run\|enable\|disable>` | `task_act` | starts the routine now or turns it on or off; answers the list. 400 other verb, 409 `routine_refused` when the scheduler refuses |
| `GET api/models`, `PUT api/models/favorites`, `PUT api/models/roles` | `task_view`, `task_act` | "Models" |
| `POST\|GET api/harness/login/opencode`, `POST .../cancel` | `task_act`, `task_view` | OpenCode's device sign-in |
| `GET api/usage[?days&subscription]` | `task_view` | the spend of every granted project, with Claude's limit windows ("Usage") |

- A change answers `{project, project_id, state, message?, item?, proposal?, workstream?, warning?}`, with the new state of the conversation the page names in `view` or `companion_view`, so the page draws the result without a second read.
- The page polls the overview while it is open and sends `rev` back; idle polls wait longer than active ones. The server keeps each project's last read state while its file is unchanged (`crates/wsx/tests/web_workstream_poll.rs`).
- Attachments of a message are hashes of files uploaded to the site's media store ([web-client.md](web-client.md) "Media").

# Home

`crates/wsx-web/web/workstreams.js` (`WorkstreamHome`), `#/` with `task_view`.

- One two-line row per project that holds a conversation (a Front message, a chat or work under way); a registered project without one is not listed. A row opens the project's Front (`#/w/<project>`).
- Line 1: the project's name, the trays (a working dot while a chat runs, the proposals waiting for the owner, the open queue items) and the time of the newest message. Line 2: `Working in #<n> <title>` (`Stopped in ...` while the project is stopped), else the newest message (`Name: body`), else the counts of chats and queued items, else "No messages yet".
- Projects quiet for 14 days, with nothing running, waiting or queued, fold behind *Show quiet projects · N*.
- The top row's *+* (with `task_act`) opens *New chat*: a list of the granted projects, each opening its Front, where work chats and epics are made.
- The summaries are read every 15 s.

# Routes

| Route | Screen |
|---|---|
| `#/w/<project>` | the project's Front |
| `#/w/<project>/ws/<id>` | a work chat |
| `#/w/<project>/companion/<id>` | an epic's conversation |
| `#/w/<project>/epic` | the Front with the New epic form open |
| `#/settings/models`, `#/settings/usage` | Settings > Models and Usage (`task_view`) |

An older `#/c/<chat>` link opens Home, and `#/p/<project>` (with `task_view`) opens the project's Front; `#/p/<project>/files/<path>` and `#/p/<project>/sessions` stay ([web-client.md](web-client.md) "Screens").

# Project screen

One screen (`WorkstreamScreen`) serves the Front, a work chat and an epic, with the chat design system ([web-client-chat.md](web-client-chat.md)): bubbles, composer, attachments, replies, mention picker and model picker.

- **Front and chats.** The project screen opens the Front. Each created chat is a separate workstream with its own title, goal, model and context. Epics the owner opened appear in their own section, and open a synchronous conversation whose queue holds only its owned workstreams. The header names the project and, when one is open, the chat or epic; bubbles carry no `(lead)` suffix. The Front speaks as **Front** in a color from the project id (`leadColor`); a chat's speaker uses the same palette from its workstream id. The header shows the short model name, and the full adapter, model and effort in its title and the Model sheet. A tap on the header opens the chat's info: its model (*Change* opens Model), its context, and on the Front the work lanes ("Work lanes").
- **Chats sheet** (the header's icon): the Front, epics, recent chats (or search results), a *New chat* and *New epic* form, and the archive folded away. The queue is in the same sheet only when items wait, scoped to the open conversation's namespace. New chat, New epic and model switching are also in the `⋯` menu.
- **Work lanes.** `settings.lanes` (1 to 8, default 2) is how many work chats run at once; the Front's header shows `running/lanes`. The *Work lanes* sheet also sets the model a new chat starts with. Fewer lanes than run now stops nothing.
- **Mentions.** `@` in a composer picks the Front or another chat. Sending posts one peer message between those conversations (`api/workstreams/<project>/peer`); a workstream target queues it and the Front records it. A peer message draws as an exchange card, "From <chat>" or "To <chat>", the other chat's name in its color, at most three lines until a tap opens the rest.
- **Composer.** Shared with the session chat ([web-client-chat.md](web-client-chat.md) "Composer"). The draft is kept per project and conversation. `@` lists the Front and the other chats; `/` lists the owner's skills (`GET api/workstreams/<project>/skills`), a pick puts `/<name> `; a skill word is in the accent colour. A device without `task_act` has no composer.
- **Transcript.** Background events and system notices fold into one quiet activity line; long updates fold their details; an alert line marks a turn wsx ended and why. The open chat shows a typing bubble with the elapsed time while a batch works, and a replying link while another chat works from the Front. *Show earlier* raises the message window.
- **Waits.** A conversation that waits on its account shows a line over the composer (`WaitLine`): the account, limit, failed sign-in or spent daily budget, when it resumes, and *Use another model* or *Sign in*. A message sent meanwhile stays queued ([design/unified-workstreams.md](design/unified-workstreams.md) "Changes while a turn runs").
- **A project stop** (`wsx project stop`) is in the overview's `stopped`; the Home row says "Stopped in ...".

## Proposals

A worker batch ends in a proposal, drawn as a card in its conversation with the actions its state has and a sheet for the details (`ProposalCard`, `ProposalSheet`): the summary (`What changed`, `Verification`, `Left open`), the host's checks (command, exit, time, output), the files, the evidence (images, videos and diagrams served from `workstreams/data/<project>/evidence/<proposal>/` by `.../evidence/<index>`), the skills the worker read and the knowledge it proposes. The card has *Details*, and by state: *Land* on a `ready` proposal (`proposals/<id>/land` with target `main`), *Retry* on a `failed` one, *Accept* and *Reject* on one `pending_review` (`proposals/<id>/review` at the proposal's `required_level`) and an *Open PR* link on one whose pull request is open. A landed proposal writes its knowledge to the project's memory ([design/unified-workstreams.md](design/unified-workstreams.md) "Web curation"). A failed message has *Retry* (`messages/<id>/retry`).

# Routines

The Routines pill (`Pills` in `workstreams.js`) shows beside the Proposals pill while the project has any routine; its count is the enabled ones; `aria-label` "3 of 4 routines on, 1 failed" or "... 1 found something". A failed, cancelled, interrupted or did-not-start last run of an enabled routine turns it danger; a run that found something (`--findings-exit`, [tasks.md](tasks.md) "Routines") attention. The list is read when the chat opens and from each action's answer.

Rows: a tone dot for the last run, the name, the schedule in words with *On* or *Off*, then the last run ("failed (exit 1) 5h ago", "never run"), and for an agent routine the chat it posts into (`chat #<n>` or `Front`). With `task_act`: *Turn off*/*Turn on* and *Run now* (`POST api/workstreams/<project>/routines/<name>/<verb>`; a refusal shows under the row). The web has no add, edit or delete and shows no command (`wsx routine` and the TUI do). A scheduler that does not answer shows its error over the list.

# Usage

Each project keeps a usage ledger, `workstreams/runtime/<project-id>/usage.jsonl` (`wsx_core::usage::Ledger`): one JSON line per agent turn, written by `turn_support::spend_wait` after every Front, companion, checkpoint and worker turn, whatever it cost: `{at_ms, role: lead|worker, workstream?, companion?, adapter, model, subscription, cost_micro_usd, input_tokens, cache_read_tokens, cache_creation_tokens, output_tokens}`. `model` is the one the adapter reported (else the configured one); `subscription` is whose plan or key paid (`provider::subscription`: `claude` for the Claude adapter, else the provider of a `provider/model`, so OpenCode Go through Pi or OpenCode is one, else the adapter). An append runs under the ledger's lock and keeps it bounded: when the first line is older than 40 days (`KEEP_DAYS`) or does not parse, or the file is over 8 MiB (`MAX_BYTES`, some 900 turns a day over 30 days), the lines of the 40 days are written again first, the oldest dropped down to 6 MiB; a trim that fails never costs the new line. A Front, companion or worker turn that ended in the account's limit or a failed sign-in writes no line; a lead's checkpoint turn always does. A ledger that does not read leaves its project out of the sums.

Settings > Usage (`#/settings/usage`, `Usage` in `usage.js`, with `task_view`) shows every granted project summed: `GET api/usage?days&subscription` answers `wsx_core::usage::report`, the one place usage is summed: `days` (1, 7 the default, or 30; clamped to 1..31), `total`, `lead`, `workers` (`{cost_micro_usd, input_tokens, cache_read_tokens, cache_creation_tokens, output_tokens, turns}`), `series` (the stacked parts: the dearest models, at most 7, the last `other` when more spent), `daily` (newest first, one per local day of the period, a day without turns too, each `{day_ms, cost, tokens}` in `series` order), `models` (each harness and model, dearest first, `{adapter, model, subscription, lead, workers}`), `projects` (`{name, cost_micro_usd}`, dearest first, none that spent nothing), `subscriptions` (the tabs, `{id, label}` by label: every subscription of the period whatever the filter, and `claude` while it has a limit record) and `limits`. It is read on open and at each choice.

On the screen, top to bottom: the subscription choice (*All*, then one per subscription), Claude's limit meters (with *All* or *Claude*), the period (*Today*, *7 days*, *30 days*) and measure (*Cost*, *Tokens*: all four kinds summed) choices, the totals (the measure, Lead, Workers, Turns), the legend (each model's amount and share), one bar per day stacked by model on one scale (not for Today), the table *Per harness and model* (Lead, Workers, total, with the harness and turns under the model) and, with more than one project, *Cost per project*. It fits 390 px without sideways scrolling.

`limits` is Claude's newest `rate_limit_info` (`agent::rate_limit("claude")`, `workstreams/runtime/agents/claude.rate.json`, written by `agent::note_rate_limit` at each Claude turn wsx runs, dropped after 8 days) as `[{subscription, as_of_ms, status, windows: [{kind, status, utilization, resets_ms}]}]`, each window that has not reset. A meter per window (5 hours, 7 days) shows the used share (`-` without `utilization`), `resets <time>`, `warning` or `rejected` as a colored word, and "As of <time>": the record changes only when wsx runs a Claude turn. The *Claude* tab without a record says so. No other adapter reports a limit. The record is the machine's, not a project's: every device with `task_view` sees it.

# Models

Settings > Models (`#/settings/models`, `Models` in `models.js`, with `task_view`; editing with `task_act` on a site that manages projects) is where the owner keeps the models the pickers offer. `GET api/models` answers `{favorites, suggestions, harnesses}`:

- `favorites`: the global `[[agents]]` entries with adapter `claude`, `opencode` or `pi` and a model, in file order, at most 32: `{name, adapter, model, effort, tags, level, hint, signed_in}`. Entries without a chat adapter or a model (a session's agent) are not listed and never changed ([configuration](configuration.md) "Models").
- `suggestions`: wsx's presets that are not favorites yet (`models::PRESETS`: the OpenCode Go DeepSeek V4.1 Flash and Muse Ember 1.1, Claude Opus, Sonnet and Haiku), `{name, label, adapter, model, hint, signed_in}`.
- `harnesses`: Claude, OpenCode and Pi, `{adapter, label, signed_in, sign_in}`: whether a sign-in is found on this machine (an environment key, Claude's credential file, OpenCode's database; `null` for Pi, which signs in per provider and shows it on each model) and how to sign in. OpenCode signs in on the page through the device flow (`POST api/harness/login/opencode`, polled `GET`, `POST .../cancel`); Claude and Pi with `/login` in a terminal.

`PUT api/models/favorites` (`task_act`, the message budget, and a site that manages projects, as adding a project: the `[[agents]]` are every profile's, so a profile or path grant answers 403) takes the whole ordered list `{expected, favorites: [{name, adapter, model, effort?, tags, level?}]}` and answers as `GET`. `expected` is the favorites' names as the page read them; when the file holds others the save is refused (409 `favorites_changed`) and the page reads the list again, so a page with an older list never drops what another one added. Tags are trimmed, lowercased and deduplicated; the list is refused (400 `favorites_invalid`, the file unchanged) past 32 entries, for an adapter other than the three, or when an entry breaks the `[[agents]]` rules (`validate_agents`: name, a name twice, the name of an entry that is not a favorite, at most 8 tags of 1 to 24 lowercase letters, digits or `-`, level 1 to 5). An entry whose name the file holds keeps its other keys (`command`, `may`, `budget_usd_per_day`, `extension`); a new one runs `command = [adapter]`. The entries that are not favorites keep their places and the favorites fill the favorites' places in the new order, so the order is also the agents' order of preference. A config that does not parse lists no favorites and refuses the save (409 `config_invalid`); a list the page could not read shows its error and no editing, and a site that does not manage projects shows the list read-only and says why. OpenCode's sign-in needs only `task_act`.

The page opens with *Roles* ([design](design/unified-workstreams.md) "Roles"): Front, Planner and Worker as numbered steps on one line, Advisor and Stand-in under them, each row its job in a few words and the favorite that does it with its level as five bars, or the job's default; a tap opens a sheet of the favorites (`PUT api/models/roles`). Then the favorites (name, model, effort, sign-in, level and tags; move up, move down, *Edit* for tags and level, remove), then *Add*: each suggestion with *Add* and a custom harness, model and effort, and last the harnesses and their sign-in. Every change saves the whole list at once. The suggested tags are `plan` (smart, for planning and the Front), `work` (worker level), `fast` and `local` (the stand-in is a role, not a tag); more are typed. *Remove* asks first: the entry leaves the config with any task settings it has. A new favorite's level starts at 5 for an Opus model, 4 for a Sonnet and 3 for any other, and the page says it is the owner's rating, not a benchmark score.

Every model picker (the Model sheet, New work chat, New epic and the chat info's *Next new chat's model*) lists the favorites in order with their level and tags, or the suggestions while there is none; a model with no sign-in found is muted, and *Manage models* closes the sheet and opens Settings > Models. A picked favorite sends its effort and its level (`POST api/workstreams/<project>/model`, `.../workstreams`, `.../companions`, `.../lanes` `worker`), so a chat records the level it starts on (`AgentSpec.level`, `required_level`) and work by a lower level waits for review.

# Notifications

The switches, what pushes, text, timing and presence are in [web-client.md](web-client.md) "Notifications". The server observes the workstream store, its proposals and the routines' runs (`workstream_notify.rs`).

# TUI counterparts

The TUI has no chat mode. The Front, work chats, epics and proposals are driven from the CLI (`wsx workstream`, [design/unified-workstreams.md](design/unified-workstreams.md) "CLI") and the web.
