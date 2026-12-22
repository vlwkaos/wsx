# Hosted web client

`wsx web serve [<site>]` hosts one paired web site: a remote chat with the agents of the granted projects, plus optional files and terminal panels. It is a `wsxd` client like the TUI. It never starts, stops or replaces `wsxd`. The terminal panel needs a `wsxd` that reports the capability `raw_terminal_stream` ([terminal-raw-stream.md](terminal-raw-stream.md)). Against a daemon without it the panel says that the daemon must be upgraded (`daemon_upgrade_required`); chat, files and the inbox work. Deployment commands are in [web-deploy.md](web-deploy.md).

The panels have their own contracts: the chat in [web-client-chat.md](web-client-chat.md), lead mode in [web-client-tasks.md](web-client-tasks.md), the terminal in [web-client-terminal.md](web-client-terminal.md), and how a component takes a press, a tap or a drag in [web-client-interaction.md](web-client-interaction.md). This file holds the site, its security and what the screens share.

```sh
wsx web                                # open the site that serves now in the browser (= wsx web open)
wsx web open    [<site>] [--pair] [--print]
wsx web vapid                          # print a new Web Push key pair for a site file
wsx web serve   [<site>]               # serve on 127.0.0.1:<port> until SIGINT or SIGTERM
wsx web pair    [<site>]               # print a one-time pairing code (10 minutes, one use)
wsx web devices [<site>] [--revoke <id>] [--json]
```

## Open

`wsx web` (or `wsx web open [<site>]`) opens the site's public URL (`public_origin` plus the base path) in the browser and prints it. A site serves when its loopback port answers `manifest.webmanifest` with 200 for the site's own `Host`: a server refuses every other host, so a 200 is that site and not another one on the same port. With no `<site>` it looks at every site file of the site folder: one serving site opens; with several, a terminal asks which by number, and a script gets the list and exit 1. A named site that does not serve, or no serving site, is an error that says to start it with `wsx web serve`. `--pair` adds a fresh pairing code as `#pair=<code>`, so an unpaired browser pairs with one tap (the fragment reaches no server); `--print` only prints. `WSX_BROWSER` names the opener instead of `open` (macOS) or `xdg-open`.

## Site file

`<site>` (or `--site <site>`) is a site file path, or a site name: the `id` or the file name without `.toml` of a file in the site folder, `${XDG_CONFIG_HOME:-$HOME/.config}/wsx/web/`. A value with a `/` or ending in `.toml` is a path. With no `<site>`, the only `*.toml` file of the site folder is used; with none the command says how to make one, and with two or more it lists them by id and file and asks for one. The site folder is the only place a command looks: a running server is not asked, because its state folder is named by the id being looked for. `wsx web pair` prints the site id, the site file and the URL the code is for.

One site per process. The file must be a regular file owned by the user with mode `600`. Unknown fields are refused.

A profile grant (`projects = { profile = "<name>" }`, docs/configuration.md "Profiles") reaches the projects whose `profile` in `config-v2.toml` is that name; a project without one is in `default`. The server reads the config again for each request, so a project that joins the profile is reachable at once and one that leaves it is not; an open page's project list follows on the next poll, within 2 s. A profile the config does not declare refuses the start; a config that later does not parse reaches no project. A session the site starts (`session_start`) is a login shell under the profile's `claude_config_dir`; `agent_command` is typed into it, so the pane stays when the agent quits: the chat resumes the conversation in it, and the terminal can run another agent. Where `terminal_input` is granted, the *+* starts a plain shell and opens it in the terminal panel (`POST api/sessions` with `shell: true`; without `terminal_input` it is a 403): the owner starts any agent there, and the session gets its Chat tab once that agent reports. Without `terminal_input` the *+* starts the site's agent. The `/` lists show the skills of the profile's root.

```toml
id = "owner"                              # a-z, 0-9, '-'; names the state directory and cookie
name = "wsx"                              # shown in the page and the installed app
port = 7431                               # loopback port
public_origin = "https://wsx.tailnet.ts.net"   # exact origin the browser uses
base_path = ""                            # omit for a service or alt-port site; "/app/wsx" for a sub-path
panels = ["chat", "files", "terminal"]
trace_taps = false                        # optional; true logs where a tapped notification goes ("Notifications")
theme = "default"                         # default, or the absolute path of a theme (web-themes.md)

[icon]                                    # optional; replaces the theme's icons
png_192 = "/abs/icon-192.png"
png_512 = "/abs/icon-512.png"

[access]
projects = ["/abs/path/to/project"]       # 1 to 32 absolute paths, "all" for every project wsx manages,
                                          # or { profile = "work" } for one profile's projects
capabilities = ["chat_send", "agent_write", "files_read", "files_write",
                "terminal_view", "terminal_input", "media_upload", "media_download", "push"]
agent_command = []                        # required with session_start, for example ["claude"]

[terminal]                                # optional
ligatures = true                          # false shows operators such as => as separate characters

[secrets]                                 # optional; docs/secrets.md "Web"
hide_after = 30                           # seconds a shown secret stays on screen

[media]                                   # optional; these are the defaults
max_file_bytes = 26214400
quota_bytes = 1073741824
ttl_seconds = 604800

[notify.manager]                          # optional; "A chat needs me" ("Notifications")
merge_seconds = 3                         # 1-60: delay before a push; an item answered within it is no news
[notify.agents]                           # optional; "An agent needs me"
merge_seconds = 3                         # 1-60

[push]                                    # required with the push capability; from `wsx web vapid`
subject = "mailto:you@example.com"
private_key = "<base64url>"
```

| Capability | Allows | Needs panel |
|---|---|---|
| `chat_send` | send and stop messages | chat |
| `chat_answer` | answer a blocked agent's dialog from the chat with keys; needs `chat_send` | chat |
| `agent_write` | exchanges are created as `writer` instead of `read-only` | chat |
| `session_start` | start a new session: a login shell with `agent_command` typed into it, or with `terminal_input` a plain shell | chat |
| `files_read`, `files_write` | browse, read text and open an HTML file as a page; replace an existing text file | files |
| `terminal_view` | watch a session's live terminal at the pane's own size | terminal |
| `terminal_input` | type, paste, resize the pane, take control from another wsx window; read a project's panels ([panels.md](panels.md)); with `projects = "all"`, add and remove projects ("Screens", *Projects*) | terminal |
| `media_upload`, `media_download` | attach files to a prompt; receive agent-produced files | any |
| `push` | Web Push for this device | any |
| `task_view` | read a project's tasks, reports and chat ([web-client-tasks.md](web-client-tasks.md)) | chat |
| `task_act` | talk to the lead and act on tasks; needs `task_view` | chat |
| `secrets_read` | Settings > Secrets: names, and Show and Copy behind this device's passkey ([secrets.md](secrets.md)) | any |
| `secrets_write` | set, replace and remove secrets and the sessions switch, each Save behind the passkey; reads the names too | any |

`projects` is the grant, and a project must also be in the wsx config. A session, pane, worktree or file of a project outside it answers 404, as if it did not exist; `chat::targets` and `chat::projects` are the only code that maps daemon state to the grant. With `"all"`, a project that wsx starts to manage later is reachable at once. The files API and `POST api/sessions` name the project by its wsx id (`project`), and a new session may name a worktree of that project (`worktree`); the page gets both lists in the `workspace` event.

A second site is the same binary with another file, fewer panels and fewer bits. The server enforces every bit; the page only hides what the session answer does not list. `read-only` and `writer` are the broker's cooperative labels. They do not restrict what the agent process can do.

## Security

- The server listens on `127.0.0.1` only. `Host` must equal the host of `public_origin`. `Origin` must equal `public_origin` when present, and is required on every state-changing request. API and media requests with a cross-site `Sec-Fetch-Site` are refused.
- Pairing: `wsx web pair` stores the SHA-256 of a 10-character code. The device exchanges the code for a random 256-bit credential in an `HttpOnly; SameSite=Strict` cookie with `Path=<base>/` (`Secure` for an https origin). Only the credential's SHA-256 is stored. There is no shared token.
- Unpairing: Settings > General *Unpair* (after a confirmation) runs `POST api/logout`: it revokes the calling device as `wsx web devices --revoke` does, removes its push subscription and clears its cookie.
- Pairing from a paired device: a site that grants `terminal_input` shows Settings > General *Pair a new device*. *Show a pairing code* runs `POST api/pair/code` (the same `create_pairing` as `wsx web pair`), which answers `{code, expires_in_seconds, url}`; the page shows the code and the minutes left, with *Copy link* (and *Share*) for `<url>#pair=<code>`, so no request or proxy log carries the code. `terminal_input` already gives a full shell, so a new device adds no power; without it the route answers 403 `capability_denied` (401 unpaired). The page reads `#pair=<code>` before the first screen, on a paired device too, and removes it from the address bar and history; the pairing page fills the field with it; one tap on *Pair this device* pairs.
- Limits: 240 requests, 20 messages and 6 session starts per minute per device, four open event streams per device (a page's new stream ends its older one, and a fifth ends the device's oldest) and four open terminals, 16 devices. Pairing attempts are limited to five per minute for the whole site, because the proxy hides client addresses; a tailnet member who keeps guessing can therefore delay a real pairing. A device makes 5 pairing codes per 10 minutes (a burst of 5, then one every 2 minutes); with 4 unused codes in the store the next is refused (409 `pairing_refused`), as for the CLI.
- Origin sharing: a service or alt-port site has its own browser origin. Under a sub-path, every app on the same hostname and port is the same browser origin. Script from a sibling app can call this API with the device's cookie; the `Origin` check and `SameSite` cannot tell them apart. Host a site on its own HTTPS port (alt-port root) when another app on that hostname is not trusted.
- On SIGINT or SIGTERM the server stops taking connections, gives open event streams and terminals two seconds, then ends them and exits.
- A revoke takes effect on the next request. An open event stream ends within 10 seconds and a terminal within 20, and the device's push subscription is removed.
- CSP is `default-src 'none'` with `'self'` for scripts, styles, fonts, images, media, frames, connections, the manifest and the worker. There is no inline script or style, and a theme cannot add an origin. The terminal WebSocket is covered by `connect-src 'self'`.
- A WebSocket upgrade is not covered by CORS. The terminal endpoint requires the device cookie and an `Origin` header equal to `public_origin`; a missing `Origin` is refused.
- State lives in `<wsx state dir>/web/<id>/` with owner-only modes: `devices.json`, `push.json`, `media/`.

## Base path

The default is a site at the root of its own hostname (a Tailscale Service) or port, with `base_path` omitted. A sub-path remains supported as a secondary shape. Every browser URL is relative to `<base href="<base>/">`, written at serve time, so one build serves all shapes. The manifest `id`, `scope` and `start_url`, the service worker scope and cache list, and the cookie `Path` use the same base. With a base path, each route answers with and without the prefix, because `tailscale serve --set-path` may strip it.

## Screens

The page is a set of ES modules served as written: Preact and htm are vendored in `web/vendor/` (`scripts/vendor-preact.sh`, SHA-512 pinned, MIT) and there is no build step. Routes are in the URL fragment. Long chat logs render in windows ([web-client-chat.md](web-client-chat.md) "Long chats").

| Route | Screen |
|---|---|
| `#/` | With `task_view`: Home, one row per listed chat ([web-client-tasks.md](web-client-tasks.md) "Home"). Without it: the inbox, as `#/sessions` |
| `#/sessions` | Inbox ("Sessions" with `task_view`): sessions by what they need: *Needs you* (blocked, error, exited agent), *Running* (activity and elapsed time), *Finished* (newest first, unseen marked "new"), then the other agent sessions and shells by project. With `session_start` every granted project is listed with its *+*, also with no session. An empty section is not shown. A project's worktree list has *Delete* on each worktree but the main checkout with `session_start` and `files_write`; the sheet names what it closes and loses ([tasks.md](tasks.md) "Stale worktrees"). Task workers and the lead are not listed (`session_news::is_task_session`: provider `task` or `manager`, or label `task-<n>`, `task-<n>-hand`, `task-manager`) |
| `#/projects` | Without `task_view` a tab; with it reached from Sessions (its *Projects* link). Every granted project with its session count, *Files* and a *+* (its name is "New session in <project>") where granted. The project's name opens it: its sessions, with `task_view` too (`#/p/<project>/sessions`, not the lead) |
| `#/c/<chat>[/<sheet>]` | With `task_view`: a chat, the project's lead when it is the project's main chat ([web-client-tasks.md](web-client-tasks.md) "Project screen"), with a sheet over it ([web-client-tasks.md](web-client-tasks.md) "Routes"). `#/p/<project>` (with `task_view`), `#/p/<project>/<sheet>` and `#/p/<project>/c/<chat>` replace themselves with it. `#/p/<project>` without `task_view`: the sessions, as `#/p/<project>/sessions` |
| `#/p/<project>/sessions` | One project: a heading per worktree (the main checkout first) with a *+* ("New session in <branch>") for that worktree, and its sessions as in the inbox; a worktree with no session says so |
| `#/c/<chat>/thread/task-<n>` | With `task_view`: the chat with the task's topic open at its card ([web-client-tasks.md](web-client-tasks.md) "Task in its topic"); an older `.../task/<n>` or `#/p/<project>/t/<task>` link opens it |
| `#/s/<session>/chat`, `#/s/<session>/terminal` | One session. The top row has back, the label with the state in words, and a Chat or Terminal switch with the granted panels. A shell (a session with no agent, open or exited) has no chat: it opens on the terminal, and gains the chat when an agent reports in it |
| `#/p/<project>/files[/<path>]` | The files of one project: a file, or a folder when the path ends in `/` |
| `#/machine` | The *Machine* tab, with `terminal_input` and the terminal panel: one card, *This Mac* (wsxd's built-in panel: memory, swap, load, disks), with the sections of every `scope: machine` panel of the granted projects after its own, each headed `project · section`; a failing project panel is one line, and a warn or bad level shows beside the title ([panels.md](panels.md) "Machine card"). No project is opened |
| `#/settings` | Notifications, version, this device (sections: General, UI, Usage) |

- Back in a top row, a sheet's close (Back, Escape, a tap beside it, a swipe down) and the system's back (Safari's swipe and button) are one step: `goBack` in `store.js` is `history.back()` when the page has an entry before this one. Where there is none to go to, `stackUnder` adds it, so the system's back goes where the page's would: a sheet opened from outside its chat (a Home row's thread, a notification) gets the chat beneath, and a screen opened from outside the page (a link, a notification) gets its Back's target beneath. A sheet opened from another sheet of the chat keeps that one beneath. A screen with no Back (a tab) adds nothing.
- A modal dialog (a confirmation, New chat, Add or Remove project, a Home folder, Delete worktree) and a full-screen viewer are one history entry each with the same URL (`openOverlay` in `store.js`, `history.state.overlay` one level deeper per open one), so the system's back closes the top one and the screen stays. The sheets over a chat are routes, Rename included. What Back does not close has no entry: a `⋯` or message menu, the find bar, a composer's list.
- Safari's own back skips an entry a page added with no recent tap, and the entry that added it; `history.back()` does not. So with no tap `stackUnder` adds its entry only in a window with nothing before this page, else at the next tap. A link opened after another page and swiped back before any tap leaves wsx; in a new window, the levels under the first one wait for a tap.
- Tabs, Settings sections and the Chat/Terminal switch replace the history entry; a tap on the screen of the entry before goes back to it.
- Returning through history restores a list's scroll (`store.js`, until a reload). A chat keeps its own place ([web-client-chat.md](web-client-chat.md)); the chat under a sheet stays drawn with its scroll and draft.
- A phone has a bottom tab bar: Inbox, Projects, Settings; with `task_view` Home, Sessions, Settings; with `terminal_input` and the terminal panel also Machine, before Settings. A session owns the full height and has no bar. The bar is a floating pill (`.tabbar-pill`) over the content that takes no pointer outside the pill; the page measures it into `--tabbar-space` so each top screen's last row rests above it. Tabs are `size-tab` wide, at most 4 (`MAX_TABS`, `shownTabs()`; Settings always among them), each an icon over its label, with a red count on Home (tasks that need you) and Sessions or Inbox (blocked agent sessions), the two numbers the app badge sums. The count is CSS (`data-count`) and part of the accessible name. All tabs come from `tabs()` in `store.js`, which the bar, the hidden-tab setting and Settings > UI read. The wide rail never hides one. At 900 px and wider the inbox, projects or Home is a 300 px left column with the same tabs at its top and no bar: with `task_view` it is Home on Home, a chat and a project's worktrees, the inbox on Sessions.
- A session row's first line is the project, `›` and the branch, the second the session's label and provider, then a working agent's activity, each level with one look: the project in medium weight, the branch regular after a faint `›`, the session smaller and muted. A level the heading above already names is left out. The state is a word on the right (the mark and color repeat it; a working mark pulses). A shell says `shell`, and `open` or `exited`.
- **Removing a session.** With `session_start`, a session row slides left to show *Remove* (a scroll-snap container, `.row-slide`; `interact.js` `slide`, [web-client-interaction.md](web-client-interaction.md): it opens at a quarter of the way or on a flick; Tab reaches it too). The slide is the confirmation: *Remove* sends `DELETE api/sessions/<session>`, which closes it as `wsx session delete` does (wsxd `session_close` at the snapshot's revision). The row goes when the workspace event says so; a failure is a toast. A task's worker or lead session answers 409 `task_session`.
- **Projects.** A site with `projects = "all"` and `terminal_input` (a shell already reaches any host path) shows "Add project…" in the New chat sheet's project list, and a *+* *Add project* and a slide-to-*Remove* on the Projects page; other sites show neither and answer 403 `capability_denied` (`api/session` sends `site.manage_projects`). *Add project* (`AddProject` in `projects.js`) has one field, *Name or path*, over the TUI's `p` list from `GET api/projects/suggest?q=<text>` (`wsx_core::project_search`): without `/` or `~`, git repositories a background scan found under the server's home (kept for the server's life, rescanned after 10 minutes; `scanning` while it runs), newest first when empty, else by fuzzy name; with them, that path's folders. Rows are `{path, name, git, added}` (at most 40, `more` counts the rest); `folder` (`{path, name, git, branch, worktrees, added}`) describes the folder named, and Add is on only for a git repository that is not a project yet. `POST api/projects {path}` runs `ops::register_project` and saves the config (`~/` is the server's home); a relative path is a 400; a missing path, a non-repository and a registered project a 409. *Remove* asks, with "Also halt all its sessions" off by default. `DELETE api/projects/<project>` runs `ops::unregister_project` and saves: no file, worktree, branch or task is deleted, and tasks or sessions never refuse it. With `?halt=true` every session on its worktrees closes first (`ops::halt_project_sessions`) and the answer is `{removed, halted: <count>}`; the TUI's `d` asks the same (`y`, or `H` to halt). The page lists only projects in the wsx config (`chat::projects`). Both calls then synchronize wsxd from the config; a running TUI keeps its own config copy until it reloads, and its next synchronization can undo the change.
- **Whole messages.** A message, a bubble and a compaction summary show whole ([web-client-tasks.md](web-client-tasks.md) "Project screen"). Agents are asked to fit one screen ([agent-reporting.md](agent-reporting.md) "Output style").
- Order is stable: a row's place in a section never changes because it was seen. *Finished* is sorted by `state_since_unix_ms`, newest first, then by session id; the other sections keep wsxd's session order. A row moves only when its session changes state.
- The `workspace` event gives each session its `worktree` id, `state_since_unix_ms` (when wsxd saw the agent enter its state, so a web restart keeps it; `null` without an agent or with an older wsxd) and, for a working agent, `activity`. "new" is per device: the browser keeps the last seen `state_since_unix_ms` (`localStorage`) and sets it when the session's chat opens.
- When `wsxd` is unavailable the page says so, drops the session list it had, and recovers by itself.
- `index.html` shows the mark, name and typing dots in `#app` until the first answer; the page removes it before starting the app (Preact would adopt it). Only `api/session` chooses between the app, pairing and the error page.
- A session screen is one scroll container between the top row and the composer, in one centered column of `size-prose` on a wide screen. Tool and thinking items between two messages fold into one line; the working row has the activity, elapsed time and Stop. While the agent is blocked, "Open terminal" stands in place of the composer. Following the end: [web-client-chat.md](web-client-chat.md) "Following the end"; the composer: [web-client-chat.md](web-client-chat.md) "Composer".

## Themes

`theme` selects a built-in theme or a deployer-supplied theme directory: validated tokens, optional component CSS, fonts and icons, served under content-hash URLs. The manifest colors and icons follow the theme. See [web-themes.md](web-themes.md).

## Build

- The build id is the digest of the page files (the index, the manifest and every module). The page loads its modules from `assets/<build>/`, and they import each other relatively, so a browser or proxy cache never serves an old module beside a new one. Those files are cached for good. Under another build id a module answers 404 `old_build`; the pinned fonts and the diagram library are served under any build. `assets/<name>` still answers for a page that was opened before the build path existed.
- `api/session` sends `upgrade_failed`: why the upgrade of the running `wsxd` into this build rolled back, while that daemon still runs, or `null`. The server reads it when it connects to `wsxd` and every 30 s; a change comes as a `daemon` event with `available` and `upgrade_failed`.
- `api/session` sends `build`: `version` (wsx), `commit` (the git commit the binary was built from, or `null` for a build without git), `id` and `started_unix`. Settings shows one line under "Version", `wsx <version> · <commit or page id>`, and the page files id (when a commit shows) and the start time in a closed fold "Build details". The commit is `HEAD` when the binary was built; changes not committed then are not in it, but they change the page files' id.
- The `workspace` event carries `build`, and a new event stream gets it first. When it differs from the page's own build, a small "New version · Reload" pill shows over the top of the screen until it is tapped; nothing shows while the build is the same, and Settings keeps its Reload beside the version only then. The page never reloads by itself, and a start after a deploy opens the previous build first ("First paint"), so the pill is how that page gets the new one at once. A tap asks the service worker for the new files, waits at most 3 s, and reloads at the same route; the lead and task drafts are kept on the device.

## First paint

A start of the page reaches Home's rows without waiting for the server on a second visit. The bench is `scripts/bench-startup.sh` (an isolated release build, 19 projects, Chrome behind a 70 ms RTT, 10 Mbit/s HTTP/2 link and a 4x slower CPU; it calls no model): rows painted at 618 ms warm and 1418 ms cold before, 197 ms and 773 ms after.

- **Files.** `index.html` carries a `modulepreload` link for every module `main.js` imports, at any depth (`assets.rs` `preload`, read from the `import … from "./x.js"` lines), so a phone asks for all of them at once and not one level per round trip. Text assets go out gzip-compressed when the browser accepts it (compressed once, on the first ask, `Vary: accept-encoding`; the diagram library is stored compressed only). Both are in the immutable `assets/<build>/` path.
- **Service worker.** A shell file answers from the cache and goes to the network only when the cache lacks it. Every shell file is named by its build or content, and the worker belongs to one build, so the cache is never older than the page. A new build brings a new worker with its own cache, which takes over while that first page is open. So the first start after a deploy is still the previous build, served from its own cache against the new server; its "New version · Reload" pill ("Build") loads the new one at once, and without a tap the second start does. An update arrives one start later than when the page came from the network first.
- **Last lists.** The page keeps `site`, `device`, `projects`, `sessions` and `tasks` in `localStorage` (`wsx.snapshot:<base path>`, at most every 2 s, only after `api/session` answered) and paints from it before the server answers; `api/session`, the event stream and the task reads then replace it. A different build, an unpaired device (a 401, Unpair, a revoked device) or a pairing link ignores or removes it. The first start after a deploy is the previous build, which paints its own saved lists (same build) and shows the reload pill; the second start is the new build, which finds none of its own yet and paints nothing early.

## Motion

Motion shows that something arrived, changed or left; nothing moves for its own sake. It reads `--motion-duration` and `--motion-easing` ([web-themes.md](web-themes.md)). Every rule sits in `app.css` inside `@media (prefers-reduced-motion: no-preference)`, so with `reduce` the page is the static one; script-driven motion (`motion()` in `lib.js`) is off there too. The looping animations (working pulses, typing dots) start again after every route change, a swipe back included, and every return of the page (`restartLoops` in `main.js`): WebKit can leave them standing still after an iOS swipe back or a return from the background. The top bar's Back and a swipe back are the same history step (one `popstate` and `hashchange`).

| State | Motion |
|---|---|
| Loading | First paint (`index.html`): the mark breathes (`pulse`) and the dots bounce (`typing`). After it, one placeholder (`Loading` in `lib.js`: three rows of a dot and two lines, shimmering one after the other; the words "Loading…" are for a screen reader) replaces the static line on every screen that waits for data. The content that arrives fades in. |
| Home row | Typing dots (the lead's turn runs: `busy` of `GET api/tasks/<project>`) before the status line; a pulse dot while the project has a working task; the status line fades in when its text changes. The `.count` badge pops in and again when the number changes; "N working" fades in. The list reorders with FLIP (`useFlip`): rows glide, new rows fade in, a row that goes fades out where it was. |
| Chat | The working bar slides in; a sent message eases from the muted pending color; Jump to latest fades in and out; "Uploading…" pulses. |
| Notices | A notice slides and fades in and out. A toast shows a thin bar that drains over its 4 s; the offline notice pulses slowly. |
| State words | A working session's word in the top row has a pulse dot; a tone change fades in color. |
| Image viewer | The viewer and each image it goes to fade in; a swiped image springs back. |

## Design lint

The browser checks run the design linter of the ui-view-standards skill (`scripts/design-lint.js`, a vendored copy with its hash and date in two header lines; rules in the skill's `reference/LINT.md`) through `designLint()` in `scripts/web-cdp.mjs`, at 390 × 844 (touch) and 1280 × 800, on the screens the browser checks capture, with each finite animation ended in the same step that measures. A check fails on every un-kept error and counts warnings; a finding that is intended design goes in `scripts/design-lint-keep.json` as `{rule, selector, reason}`. Each check writes `design-lint-<check>.json` into the captures folder.

## Zoom

The page never zooms: no pinch, no double tap, no zoom on a focused field.

| Means | For |
|---|---|
| `maximum-scale=1, user-scalable=no` in the viewport meta (`index.html`) | Android Chrome; `maximum-scale=1` also stops iOS's zoom on a focused field |
| `touch-action: pan-x pan-y` on `html` (`app.css`) | pinch and double-tap zoom where `touch-action` holds, iOS 13+ and Chrome |
| `gesturestart` and `gesturechange` refused (`interact.js`) | iOS Safari and the installed iOS app, which ignore `user-scalable=no` |
| fields at `--font-size-field` (16 px) on a touch screen (`app.css`) | iOS zooms on a focused field under 16 px |

The image viewer zooms its own image (pinch, the buttons, a double tap, ctrl+wheel): its stage reads pointers with `touch-action: none`, which the page's rules do not stop. The terminal's host mode scales the pane down to fit and has no zoom of its own, so on a phone it shows the whole pane small.

## Image viewer

The bar (Previous, count, Next, zoom, Share, Close) is at the top; on a touch screen (`pointer: coarse`) it is under the stage, for a thumb, with the safe area below it and above the stage (CSS `order`, no setting). A video's controls end above it.

`viewer.js`. A tap on an image opens it full screen over the page, without a navigation: a look's picture, an image attached to a message or shown in one, and a drawn diagram. A look's video, and a video attached to a message, plays there with its own controls (no autoplay, no zoom, its touches go to the controls). The image links stay real links (`a[data-view]`), so a link opened with a modifier key opens as a link does.

- The image fits the screen on a dark backdrop (a diagram keeps the page's scheme); the `<img>` is the original URL.
- Zoom: pinch, a double tap on the image (2.5×, at that point, and back), ctrl+wheel, or − and + in the bar. A drag moves a zoomed image. The page itself never zooms.
- The set is the other `data-view` links of the closest `data-gallery`: the pictures of one look, the images of one message. A swipe at 1× or ArrowLeft and ArrowRight go to the previous and next; the bar shows "1 of 2" with Previous and Next. A set of one image has no count and nowhere to go.
- × (Close), Escape, a tap beside the image at 1× and Back close it. It is an overlay with its own history entry ("Screens"), so the phone's back gesture closes it and the page and its scroll stay where they were. The focus goes back to the link.
- Share (Download on a screen that is not touch), on a look's picture: a link to `?download=1`, which the server answers as an attachment `task-<n>-<file>`. A touch screen that can share files offers the share sheet first. Other images have no download.

## Text reader

A text file a message carries (a `text/` type in its attachment, [web-client-chat.md](web-client-chat.md) "Markdown") opens full screen over the chat (`web/reader.js`), never as a page of its own: on an iPhone home-screen app a link to the file left wsx for a page with no way back.

- A `.md` or `.markdown` file is rendered as an answer is, with **Source** for its text. Any other file is one code block colored by its extension with the chat's highlight.js grammars (an `.html` file is code, never a page). Lines wrap, so nothing scrolls sideways; there are no line numbers. Above 400,000 characters the block has no colors and the reader says so.
- The bar: the file name, Share (a touch screen: the share sheet with the text already read) or Download, and Close. It closes and keeps its place as the image viewer does ("Image viewer"); an image or diagram opened from it closes alone.
- The files page reads with the same parts ("Files").

## Notices

`Notices` in `ui.js`. One notice at a time lies over the screen under the top row and takes no layout. "Connection lost. Reconnecting…" shows when the event stream stays away 5 s (`QUIET_MS` in `api.js`) until it is back. An outcome (a saved file, an add, a landing that rebased) clears itself after 4 s. A failure the owner acts on stays with *Dismiss*: an approved action that failed or did not run (`state` `failed` or `not_run`, never a run under way; only decisions given since the page loaded and not given in the chat, `owner_said`), and a failed upgrade of the running `wsxd` ([daemon-live-upgrade.md](daemon-live-upgrade.md) "A failed automatic upgrade"), once per reason. An action whose outcome the chat shows as a status line gives no notice; form errors stay beside the form.

## Live updates

A page opens one `EventSource` (`api/events`) and has no polling timer for its views, except: a panel page reads again every second while a run goes, when its `refresh` is due, or 10 s after a failure (5 s while hidden, `panels.js`); a failed chat read is retried after 2 s (`chat.js` `READ_AGAIN_MS`); and a video's compact copy is asked for ("Media"). Events: `workspace`, `history` (a saved conversation changed), `exchange`, `daemon`, `resync`, `revoked`, and with `task_view` `tasks`, `task` and `manager` ([web-client-tasks.md](web-client-tasks.md)). The server follows `wsxd` with its long-poll and states the protocol it reconnects at, so a running web server does not defer a daemon upgrade ([daemon-live-upgrade.md](daemon-live-upgrade.md)). While a page is connected it compares each transcript file's size and modification time about every two seconds.

### Settings sections

`#/settings` is *General* (notifications and the reminder, *Pair a new device* with `terminal_input`, version, this device), `#/settings/ui` is *UI* (appearance, header, bottom bar), `#/settings/models` is *Models* (harness sign-ins and favorite models, only with `task_view`; [web-client-tasks.md](web-client-tasks.md) "Models") and `#/settings/usage` is *Usage* (only with `task_view`). The sections are links under the title (`.subtabs`), so Back and a shared link work; an unknown section is General.

Every setting is kept per device (the reminder is the owner's), so titles and options are short words (*Appearance*, *Header*, *Bottom bar*, *Notifications*) and the notification switches carry hints of about five words. Errors and the iPhone Home Screen hint keep their full text.

*UI* has *Appearance* (*Dark* or *Light*, with a dark scheme), *Header* (*Top* or *Bottom*) and *Bottom bar*: one switch per tab of `tabs()`. A tab switched off leaves the bottom bar and stays off in that browser (`wsx-tabs-hidden`, a list of tab names; a stored name that is not a tab is ignored). *Machine* appears in the list only while the tab exists. While 4 tabs are on, the switches that are off are disabled and say *At most 4* (the bar never holds more; the wide rail still lists every tab). *Settings* is always shown: its switch is on and disabled, and `shownTabs()` and `applyTabs()` (`ui.js`) drop it from any stored list, so the way back to these switches stays. This is web only (the TUI has no bottom bar). The wide rail is not affected.

*Usage* is the all-projects spend ([web-client-tasks.md](web-client-tasks.md) "Usage").

### Header position

Settings > UI has *Header*: *Top* (default) or *Bottom*. The choice is kept in that browser (`wsx-bar`) and set as `data-bar="bottom"` on the page root. One rule in `app.css` moves every top bar (`.bar`: project chat, Files, session, the sheets) to the foot of its column with its rule on top; the project chat puts its bar just above the composer, and the `⋯` menu then opens upward. The page's bottom safe-area inset and the keyboard-pinned viewport keep the bar clear of the home indicator and the on-screen keyboard. Home, Sessions and Settings have a title, not a bar, and stay as they are. The tab bar is not a `.bar`: it floats over the content's foot, and a header at the foot sits above the pill, since the header belongs to a screen without the bar.

### Event stream

Events that fire while the stream is down or the page is in the background are lost, and a dead stream can look open. So the server sends `ping` every 10 s on a quiet stream, and a stream silent for 25 s opens again (`SILENT_MS`). On return (`visibilitychange`, `online`, `pageshow` from the back-forward cache) it reopens at once; a lost stream reopens after 0.25, 0.5, 1, 2, then every 5 s (`RETRY_MS`). Each open reads again what events would have changed: task overviews, the open chat and its `busy`, an open thread. A read gives up after 20 s and a chat message after 60 s; a chat read that gave up runs again when a change came during it.

The device's budget is 240 requests a minute (`Paired`, `crates/wsx-web/src/http.rs`). A read refused with 429 waits its `Retry-After` and asks again, twice at most (`api.js`); a write is not repeated.

## Media

- Before an upload the page shrinks a PNG, JPEG, WebP or HEIC image (long edge at most 2000 px, JPEG, or PNG when smaller), sending the original when that fails or is not smaller. Files show "Uploading…", a video then "Preparing…" until its compact copy is ready, and Send waits. In a session chat the draft's text, uploaded files and an undelivered message stay in the browser's storage; a project chat keeps only the text.
- Upload: one file per `PUT api/media?name=…` request body. The type comes from the content signature, never from the name: PNG, JPEG, GIF, WebP, PDF, MP4, WebM, MP3 (with or without an ID3 tag), WAV, M4A (an `ftyp` of brand `M4A `, `M4B ` or `M4P `: sound, not an MP4 video, so it gets no compact copy), or valid UTF-8 text up to 1 MiB.
- A sent attachment is added to the prompt, one line per file, the same for session chats and lead chats of every project and adapter. A file with no compact copy is `<absolute path> (<name>)`. One with a copy is `<copy> (<name>: <what it holds>) original: <absolute path> (open it only for <when>)`: the agent reads the copy and opens the original only when the copy lacks something. The page shows the file as an attachment, not as these lines.
- Compact copies are made once per upload (`crates/wsx-web/src/compact.rs`, one handler per type) by a tool from the server's `PATH`. A PDF's is made before the upload answers; a video's takes minutes, so the upload answers with `preparing: true`, and the page asks `GET api/media/<hash>` every 2 s for at most 5 minutes. A message sent before the copy is ready names the original only; a restart loses a job in progress; a second upload of the same bytes makes a missing copy. Agent-produced files get none. A missing tool, a timeout, a bad file or an unhandled type gives no copy and the upload still succeeds. The copy is named from the original's hash (`<sha256>.pdf.md`, `<sha256>.mp4.md`, `<sha256>.mp4.frames/`), counts in the quota and is removed with the original.

| Type | Tool | Copy | Limits |
|---|---|---|---|
| PDF | `pdftotext` (poppler) | Markdown: a header (`<!-- wsx: 31 pages; no text on pages 3, 7: open those in the original as images -->`), then `<!-- page:N -->` before each page. A page with fewer than 10 letters or digits is listed, never filled in (no OCR, no figures). All pages without text: no copy. | 30 s, 4 MiB of text |
| MP4, WebM | `ffprobe`, `ffmpeg`, and `whisper` (openai-whisper) | `<sha256>.mp4.md`: the duration, then for each contact sheet (`<sha256>.mp4.sheetN.jpg`, 4x3 tiles of 256 px, at most 2) a line `contact sheet 1/2 (<path>), 4x3 grid left to right, top to bottom, frames at 0:00 0:03 ...`, then the transcript (`[m:ss] text`, machine whisper `base`, first 5 min, 6000 characters at most) or `transcript: none (<why>)`. The frames are scene changes (score over 0.3, 0.5 s apart) or one frame per twelfth of the clip. whisper uses only a `base` model already in `$XDG_CACHE_HOME/whisper` (else `~/.cache/whisper`) and never downloads one. | clip at most 30 min; 60 s for the sheets, 150 s for whisper; one video at a time |
| Image | none | The page already shrinks it. | |
| Text, audio | none | Text is already compact. | |

- One grant rule (`Chat::grant` in `chat.rs`) decides which project file the server copies into this store for a message: it opens the file inside the pinned root without following symlinks, and takes it when its name is not private, it is within the size limit and its content signature is an allowed type. Private: any folder or file on the path named `.git`, `.env*`, `.ssh`, `.gnupg`, `.aws`, `.kube`, `.docker`, `.netrc`, `.npmrc`, `.pypirc`, and file names like credentials (`*secret*`, `*token*`, `*.pem`, `*.key`, `id_rsa*` and similar). Other dot-folders are ordinary. It needs `media_download`.
- Agent-produced files: the server looks for file paths in assistant messages of the saved conversation, opens them inside that session's worktree, and applies the rule to those newer than the TTL, of any allowed type. Images are shown inline.
- Files a message shows: in a chat or peer message, the main checkout files that `![alt](files/<path>)` and `[name](files/<path>)` name (`wsx_core::task::chat::linked_files`), and the files of an open task's working copy that `![alt](task/<n>/<path>)` names (`linked_task_files`; a task that is unknown, landed or closed grants nothing). Both go through `Chat::grant`. Only jpg, jpeg, png, webp, gif, mp4, webm, mp3, wav and m4a names with a picture, video or sound signature, of any age, every one the message links (no cap: a task's look shows its pictures through `captures/`). Each row `attachments` entry has `src` (what the message named) and, for a video, `poster` (the granted `.jpg` of the same name beside it). Anything else shows the alt text. They are served by `GET media/<sha256>.<ext>` with Range. A sound shows as an attachment with the browser's own player (`<audio controls preload="metadata">`, `AudioTile` in `viewer.js`): play, seek and time, in place on iPhone Safari, which needs the Range answers; a file over the store's size limit is not granted, and its link opens the Files page, which plays it from `api/file/raw`.
- The project's Media sheet ([web-client-tasks.md](web-client-tasks.md) "Media") lists these files and the look pictures again, newest first; an upload the store dropped shows "Expired".
- One owner: `wsx_core::media_store`, which `wsx web serve` and the TUI both call. `media/index.json` is the only truth: no process keeps a copy, and every write and cleanup takes `media/index.lock` and reads it again, so several processes share one store. A file no entry lists is removed once untouched for an hour (another process's upload or copy in the making is younger). An index that cannot be read fails writes and removes nothing.
- Store: `media/<sha256>.<ext>`, URL `media/<sha256>.<ext>`. Responses are `Cache-Control: private, max-age=<seconds left>, immutable`. An entry is removed when its TTL ends, or oldest first when a new file would exceed the quota. Uploading the same bytes again restarts that entry's TTL. Partly received uploads are not counted against the quota. Single-range requests are supported.

## Deploy note

A deploy's or release's end is one note in the main chat (`✓ #668 live`, `✓ deployed 7f1d963c`, `✗ deploy failed`, `docs/tasks.md` "Deploy and release") on one line like any note: each `#n` in it opens that task in its topic thread, and its time, which ends in `›`, opens the Deploy sheet (`#/c/<chat>/deploy/deployed-<id>`, `deploy.js`), found by the row's key among the chat's rows: **Put live** (each task the row carries, its title and `#n`, a link to its thread as everywhere), **Output** (a failed run's, from its deploy record) and **Commits** (short id and subject of `since..commit`, newest first, at most 50). A part with nothing in it is not drawn; a note from before the range was stored shows its tasks only.

The sheet's only read is `GET api/tasks/<project>/deploy?commit=<hex>[&since=<hex>][&at=<unix_ms>]` (`task_view`): the commits come from `git log` in the project's checkout (ids are hex, never an option), the output from the record whose `unix_ms` is `at`. The tasks and the range come from the row, not from the note's text.

## PWA and push

The manifest has 192 and 512 px PNG icons. The service worker caches the shell and serves it from the cache first, also offline; API and media requests are never cached by it. A subscription endpoint must be on one of `push.service_origins` (default: FCM, Mozilla and Apple).

- App badge: every push carries `badge`, the items that need the owner (listed blocked agent sessions plus each granted project's task `counts.needs`). The service worker sets it on push, the page whenever its data changes, and clears it at 0 (`navigator.setAppBadge` where it exists).

## Notifications

A push reaches the owner only when the owner must act, and each push is about one thread or the main chat: the title is `<chat> · <thread>` (the chat alone in the main chat, cut at 60), the body the line (cut at 160), and a tap opens that place. The Threads list is the notification center ([design/chat-places.md](design/chat-places.md)); a push is its knock. Push text is written by wsx, never by the lead. Settings has two switches per device, each saved at once; turning one on asks the browser for permission, and a refusal or a failed save keeps the switches as stored and shows the error until the next save. With both off the device has no subscription. A project's daily digest is not a switch: it is a routine of that project ([tasks.md](tasks.md) "Routines").

| Switch | Pushes when | Body | `url` (tap opens) |
|---|---|---|---|
| A chat needs me (`task_view`) | the Front, an epic or a work chat answers the owner (a Lead or worker message; one push per conversation, its newest); a proposal becomes ready to land, needs review or fails; a routine run fails or finds something (`workstream_notify.rs`, looked at every 3 s, routines every 30 s) | the reply's first line; `Ready to land: <title>`, `Needs your review: …`, `Failed: …`; `The run failed: <its last output line>` | the conversation: `#/w/<project>`, `#/w/<project>/ws/<id>`, `#/w/<project>/companion/<id>`; a routine's is the Front |
| An agent needs me | a listed session's agent needs input or stopped with an error | one push per session: `<project> › <branch>: <label>` over `Needs your input: <the question or the call it waits on>` or `Stopped with an error: <the call that failed, else the last reply>` | `#/s/<id>/chat` |

- Every push is its own notice with a `tag` that names its thread or reply (`wsx-<site>-task-<project>-<n>`, `-reply-<project>-<id>`, `-approval-…`, `-check-…`, `-remind-<project>-<n>`, `-agent-<session>`). A task's push and a reminder take `replace: true`: the later one takes the earlier one's place, and `sw.js` shows it with `renotify` so it sounds. iOS ignores `tag` (webkit.org/b/258922) and keeps both, so where two remain `sw.js` closes the older one.
- `notify.<switch>.merge_seconds` is a delay: it passes after the first new item, and an item answered within it is no news. Only a change notifies: the first sight of a session, chat or project, as at a server start, does not. A session that blocked while wsxd was away is a change from the state the server remembered, so it notifies after the reconnect. An agent that finished never pushes; the Sessions list shows it. A task becoming `ready`, `failed` or `landed`, a deploy and a release push nothing (a digest routine reports them). Pushes wait while wsxd is unavailable.
- A private chat's push says `A private chat needs you` and carries no word of it; a tap still opens the chat.
- No push goes to a device while one of its visible pages shows the place the push opens (a chat or one thread; a reply the main chat draws is also on screen there, though its push opens the thread it roots). A page opens its stream as `api/events?page=<id>` and `POST api/presence {page, places}` names what it shows by each link a push uses (`#/w/<project>` with `/ws/<id>` or `/companion/<id>`, `#/c/<chat>` with `/thread/<key>`; none when hidden or elsewhere); presence ends with the page's last stream, and a page id belongs to its device (404 otherwise).
- Tap: the thread opens scrolled to the message in the `url` and marks it for 2 s (`ThreadPage`; it waits until the sheet's dialog shows, because a closed dialog cannot scroll). The place reaches the page one way: `sw.js` `notificationclick` keeps `{hash, at}` in its cache, and the page asks for it (`askPlace`) as it starts, on becoming visible, on focus and when the worker tells it a tap happened (`{tapped: true}`, sent to a window of the page, which is then focused). An installed iOS app is suspended or closed at the tap, so a message carrying the place is lost and `openWindow` drops the hash; the worker queues the keeping and each ask, so an ask that comes while the tap is being kept gets the place, and two asks take it once. It answers only for a tap at most 30 s old, and the page sets `location.hash` (`openNotified` in `store.js`, only a `#/` route). `openWindow(scope + url)` is called only when no window exists. `WindowClient.navigate` is not used: it rejects for a window the worker does not control and is unreliable in an installed iOS app ([design/notifications](design/notifications/README.md)). Every `url` parses to a real route (`push-tap.test.mjs`, `opens_a_place` in `tasks.rs`).
- Urls by kind (`workstream_notify.rs` `conversation`; `events.rs` `agent_payload`): a reply in the Front `#/w/<project>`, in a work chat or about its proposal `#/w/<project>/ws/<id>`, in an epic `#/w/<project>/companion/<id>`, a routine run the project's Front; a session agent `#/s/<id>/chat`. Tags: `wsx-<site>-ws-<project>-<place>`, `-ws-<project>-proposal-<id>`, `-routine-<project>-<name>`, `-agent-<session>`, each with `replace: true`.
- Tap trace: with `trace_taps = true` in the site file, the worker and the page report each step of a tap to `POST api/tap-trace`, which appends a line to `tap-trace.log` in the site's state folder (256 KiB at most; the route is 404 when the setting is off). Worker steps: `push` (the payload `url`), `tap` (the `url` and the hash kept, with the worker's build), `open` (the windows it saw and the branch: `tell` or `openWindow`), `take` (the hash given to the page). Page steps: `boot` (the href it started at), `tapped`, `open` (the hash set and the route it parses to), `row` (whether the thread's log held the message, and its height). The first step that is missing or wrong is where a tap goes astray.
- Reminder: one number in Settings, *Remind me after N hours* (0 turns reminders off), the owner's and the same on every device. It is saved at once to `tasks.ownerReminder` of the owner config (`~/.config/wsx/wsx.config.yml`, `wsx_core::config::reminder`) as `{enabled, firstHours: N, everyHours: N}`, edited in place so comments and other keys stay; a project's own `tasks.ownerReminder` still wins for that project ([tasks.md](tasks.md) "Chat host"). `GET api/push/reminders` (`push`, `task_view`) answers `{hours}`; `PUT api/push/reminders {hours}` (`push`, `task_act`) writes it (400 `reminder` over 720 or when the file cannot be changed in place). The row shows with `task_view` and `task_act`.
- Sound: a switch that is on is *With sound* or *Silent* (`choices.silent`, the names of the silent switches). Every push carries `silent`, which `sw.js` passes to `showNotification`. Silent means no sound and no vibration. No `vibrate` is sent: Android 8 and later ignore it and iOS has none. iOS offers no choice here, only where the sound is set (iOS Settings > Notifications): whether `silent` mutes a Home Screen app's push is not verified. Sources: [design/notify-settings](design/notify-settings/README.md).
- Mute: a session's `⋯` menu has *Mute notifications* (*Unmute notifications*) while the device has "An agent needs me" on. A muted session is left out of that device's agent pushes. Settings says "2 sessions muted" with *Unmute all*. A mute ends with its session.
- Stored per device in `push.json`: the subscription, `choices` (`manager`, `agents`, `silent`) and `muted`. A stored `reminders` or `topics` key is ignored, and `reminders` in `silent` reads as `manager`.
- `GET api/push` answers `{public_key, choices, muted}`; `POST api/push {subscription, choices: {manager, agents, silent}}` saves (403 for `manager` without `task_view`, 400 for an endpoint off `service_origins` or bad keys); `DELETE api/push` removes the subscription; `POST api/push/mute {session, muted}` (404 for a session outside the grant, 409 `notifications_off` without a subscription).

## Files

The files panel covers each granted project's main checkout only, not its other worktrees. A project's root is pinned when it is first opened (at start for listed paths). `.git` is never listed, read or written. File access uses `O_NOFOLLOW` descriptors from the pinned project root; a write replaces an existing text file only when it did not change since it was read.

Each folder and file is its own route, so Back and the system's back leave one of them at a time; the crumbs link to the folders above. `#/p/<project>/files/<path>` opens that file; a `files/<path>` link in a chat reply (the session news, a chat's message about a routine, [tasks.md](tasks.md) "Routines") leads there for a site with `files_read`, and is text elsewhere; so is a project page link in a JSON panel's table or list ([panels.md](panels.md) "Links"). A `session/<id>` link (a session that needs the owner, [tasks.md](tasks.md) "Session news") opens that session's chat.

A `.md` or `.markdown` file opens rendered, as the chat renders an answer ([web-client-chat.md](web-client-chat.md) "Markdown"), with **Source** to show the text and, with `files_write`, the editor. Any other text file opens as the text reader shows it ("Text reader"), colored code with wrapped lines; with `files_write`, **Edit** shows the editor and **Read** goes back. The editor stays loaded while the rendered view shows, so an unsaved edit is kept; the rendered view shows the text as last read or saved.

An `.html` or `.htm` file opens as a page, with the same **Source** (the text and, with `files_write`, the editor; a page over the 1 MiB text limit still shows, and its Source says why it cannot). The page is an iframe with `sandbox="allow-popups allow-popups-to-escape-sandbox"`: no script runs, and its origin is opaque, so it cannot read the site's cookie, storage or API. A link with `target=_blank` opens a normal tab; other links navigate inside the frame.

- A file the page does not show as text (not text, or over the 1 MiB text limit; any length) is never refused: `GET api/file` answers `{path, binary: true, size, too_long, kind}` (`too_long`: text over the limit, told from a file that is not text; `kind` is `image`, `video` or `audio` when the name says so), and the page draws a card: its size and which case it is ("of text, too long to show here (over 1 MiB)" or "not text, so not shown here"), **Save to Files** (a download of `api/file/raw` with `download=1`; on iPhone Safari it goes to Files) and, for a picture or video, **Open**; a sound plays in the card.
- `GET api/file/raw?project=&path=[&download=1]` (`files_read`, 404 for a missing file) answers the file's own bytes, any size, one `Range` as 206 (`Accept-Ranges: bytes`, 416 past the end). The type is the bytes' (`media_store::sniff`), never the name's: a picture, video or sound shows inline, and every other file, or any file with `download=1`, answers `Content-Disposition: attachment` as `application/octet-stream` with `nosniff`, so a project's HTML or SVG never runs on the site's origin. The pinned root and the no-symlink rule are the file's. `media/<sha256>.<ext>` uses the same streaming and inline rule.
- `GET api/file/image?project=&path=` (`files_read`, 400 `not_an_image` for other names (svg too), 415 `not_an_image` when the bytes are not the picture type the name says, 413 over 2 MiB, 404 for a missing file) answers the picture itself (jpg, png, webp, gif; `nosniff`) for a card of a JSON panel ([panels.md](panels.md) "Cards"); the pinned root and the no-symlink rule are the file's.
- `GET api/file/page?project=&path=` (`files_read`, 400 `not_a_page` for other names, 404 for a missing file) answers `{token}`. The frame loads `view/<token>/<name>`, and the page's relative files (`thumbs/x.jpg`) load under the same token.
- A token is 32 random bytes, in the server's memory only: one device, one project and the page's folder and below, for 30 minutes. Each open makes a new one; a restart drops them all, and at 256 the one that ends soonest goes. An opaque origin's requests carry no `SameSite=Strict` cookie, so the token is the right. Each file it serves checks again that the device is paired and the site grants `files_read`, and reads through the pinned project root like `api/file`.
- `view/` answers only a page's types (HTML, CSS, images, fonts, audio, video), at most 16 MiB each; another type, a path off the folder (`../`, a sibling folder) or an unknown or expired token is refused with a short text ("This view expired. Open the file again."). Each answer has `Content-Security-Policy: sandbox allow-popups allow-popups-to-escape-sandbox; default-src 'none'`, with images, styles (inline too), fonts, media and frames only from the token's folder URL (and `data:` images and fonts), `frame-ancestors` the site's origin, `X-Content-Type-Options: nosniff`, `Cross-Origin-Resource-Policy: cross-origin` (the frame's origin is not the site's) and no `X-Frame-Options`. So the URL opened alone is sandboxed too, and the page can load nothing from another origin.
- The TUI has no page view; it shows the text.

## Dependencies

`axum` and `tokio` serve HTTP, the event stream and the terminal WebSocket (axum's `ws` feature, `tokio-tungstenite`). `p256`, `hkdf`, `aes-gcm` and `sha2` implement VAPID (RFC 8292) and message encryption (RFC 8291). `ureq` with rustls posts to the push service. `flate2` (pure Rust) compresses the text files once for a browser that accepts gzip. `zeroize` wipes a secret's request body ([secrets.md](secrets.md)). No OpenSSL or libcurl is linked.

## Verification

`cargo nextest run --workspace --locked` runs the web server's integration tests (`crates/wsx-web/tests`, `crates/wsx/tests/web_chat_scope.rs`). The browser files are served with no build step, so a change that leaves a name, a field or a path behind blanks the page at render. Two tests keep the page and the server to one contract:

- `tests/types.rs` writes `web-types/replies.d.ts` (every reply type) and `web-types/routes.d.ts` (each JSON route's method, path and reply) from the Rust. A route is added only through `routes::Table` (`get`, `post`, `put`, `delete`), whose handler must answer `Json<T>` with `T: ts_rs::TS`, so the table cannot name a type the handler does not return; the structs derive `Serialize` and `TS` (in `wsx-core` behind its `ts` feature, which only `wsx-web` enables). The event stream's bodies are `events::ServerEvent`. A change that leaves the checked-in files out of date fails; `UPDATE_TYPES=1 cargo nextest run -p wsx-web --test types` rewrites them.
- `tests/typecheck.rs` runs `tsc` (`tsconfig.json` for the page, `tsconfig.sw.json` for the service worker; TypeScript, Preact, htm and highlight.js pinned in `package.json` and installed by `pnpm install --frozen-lockfile`) over `web/*.js`, not `vendor/`. `api()` (web/api.js) answers the reply type of the route its method and path name, and a path no route has is an error; the page's shared `state` (web/store.js) and the event handlers (`openEvents`) are typed from the same files. `strict` holds (`strictNullChecks` included) except `noImplicitAny`, the open work: on, it gives about 1,380 findings, 1,280 of them the parameters of untyped helpers (the server's replies are typed already). A state that starts empty names its type in a `@type` line (`/** @type {State<Overview | null>} */`), a DOM `ref` is untyped; the terminal screen and its fit addon take `@xterm/xterm` and `@xterm/addon-fit` types.

Not typed yet: the bodies a page sends, the terminal's frames and the push payload (`sw.js`), which are still built with `json!`. A page's general design is checked by the design lint over a rendered page, never by its exact text (AGENTS.md "Test placement").
