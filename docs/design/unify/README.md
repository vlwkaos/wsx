# Unify: the decided model, and what in the repo does not match it

Owner goal (wsx 8076): start top down from the model the owner decided, not from the code; find the code, docs and
records that do not match and cut or refactor them. This is the audit and the plan. Nothing outside this folder
changed. Build steps wait for #679 (TUI keys), #680 (chat lead context) and #681 (Home rows); rows in their areas say
"after #n".

Sources: the 181 `rule`, 197 `fact` and 11 `episode` records of the wsx memory scope (`wsx memory search|get`, newest
decision wins), `docs/*.md`, `docs/design/*`, and `rg`/`wc` over the tree. Records have slugs, not numeric ids, so a
record is named by its slug; the owner's message numbers (`wsx NNNN`) are the ones the records quote. **Assuming:** a
record's full text matches the first 170 to 230 characters I read; each op below must be re-read with
`wsx memory get <slug>` before it runs.

## 1. Baseline (lines, `cat | wc -l`; `tokei` is not installed)

| Part | Lines |
|---|---|
| `crates/wsx/src` (TUI, CLI, task host, chat host) | 67,135 |
| `crates/wsx-core/src` | 51,947 |
| `crates/wsx-daemon/src` | 18,389 |
| `crates/wsx-web/src` (server) | 14,059 |
| `crates/wsx-web/web` (js + css, no `vendor/`) | 11,164 |
| `crates/wsx-terminal/src` | 9,952 |
| `crates/wsx-mermaid/src` | 121 |
| Rust tests in `crates/*/tests` (wsx 9,674; core 4,786; daemon 3,521; web 126; mermaid 44) | 18,151 |
| web tests `*.mjs` (web 1,580; mermaid 38) | 1,618 |
| `#[test]` count over all crates | 1,030 |
| `docs/*.md` | 3,866 |
| `docs/design/**` without pictures | 8,676 |
| `scripts/` (no fixtures) | 6,373 |

## 2. The concept model

Written from the owner's decisions only. Each row: what it is, who moves it, the one owner in code.

| Noun | What it is (decision) | Lifecycle | One owner in code |
|---|---|---|---|
| **Project** | a registered repo. It has no chat of its own; one of its chats may be marked its **main chat** (`no-home-chats` 5935, `project-main-chat` 5938) | added, removed by the owner | `config` project entry; `chats_home` for the pointer |
| **Chat** | a named lead (agent + `goal.md`, one line of what it is about now: `chat-goal-living-summary` 7892). Flat: no sub-chats, a new purpose is a new chat (`flat-chats-two-for-wsx` 5670). Machine-unique name | open → *dismissed* (hidden until something new arrives) → open; open → *closed* (name free, notes stay) (`dismiss-vs-close-hidden` 7737) | `task::chats` (file, names, goal), `task::chats_home` (listed/dismissed) |
| **Main chat** | the project's chat the owner marked; the **lead** role (`Role::Lead`) is being it. Edits in the main checkout, hands separable work to a task (`lead-is-a-plain-session-and-more`). Never private (`private-chat-answers` 6712) | marked, re-pointed or cleared by the owner only | `task::policy` (`Role::Lead`), `chats::runs_as_lead` |
| **Place** | where a chat message belongs: `main` or one thread, and what it answers or quotes. Written once with the message, never guessed on read (`chat-places-by-data` 7309) | fixed at write | `compose::compose_reply` (the one writer), `docs/design/chat-places.md` |
| **Thread** | everything of one subject: a task's state at its top, its asks, replies, looks. A task is a thread with a state (`chat-two-places-one-list` 7416). State: *Your turn*, *Lead working*, *Done* | opened by the owner's message or the lead's `> link`, never by a task alone; ends when done and quiet; no cap, no auto-close (`threads-no-cap-no-autoclose` 5278) | `task::thread` (`ThreadState`, `list`, `message_states`) |
| **Threads list** | the one list: the owner's turn first, then every thread by its newest message. It is also the notification center (`notification-center` 7426). It has **no filter** (`threads-list-no-filter-1211` 7464) | derived from the stored places | `thread::list` |
| **For you / your turn** | not a list and not a page. It is the owner's-turn *order and mark* of the Threads list (`chat-reads-like-chat-1208` 7125, `home-no-for-you-row` 7535). One word for it: **Your turn** | a thread is Your turn while one of its asks is open | `needs::Attention` (asks), `thread::ThreadState` |
| **Ask** | one thing that waits on the owner: `question`, `fix`, `stopped`, `approval`, `land`. One record per ask, one table of kinds, each kind has a home thread, a link and press feedback (`ask-one-home-structure` 7396-7399) | open → decided/answered → gone; a stop shows only after the lead tried | `needs::Ask`, `needs::rows` |
| **Look** | a plain message of the task's thread with pictures inline, in free words. No To check item, no frame, no Pass/Fail, no list; the owner answers in words (`look-is-a-plain-message` 7679) | posted once; nothing holds a land, deploy or release | `task::Look`, `chat::look_row`, `pictures` |
| **Task** | one unit of work in its own copy. Four words by whose move it is: *Your turn*, *In progress*, *Stopped*, *Live*; closed leaves the lists; why it waits shows only in its thread (7125) | `TaskRecord::move_to` and `TaskState::may_move` only | `task::status`, `task::needs::word` |
| **Land / Deploy / Live** | land puts a task on main; a deploy goes live at once (`land-goes-live-at-once` 7037); Live = deployed where the project has a deploy command, else landed. A red main is fixed first by the lead (`lead-fixes-red-main-first` 7041) | landed → deployed (`deploying.json` while running) → `DeployEnded` event in the main chat | `needs::Live`, `store::running_deploy`, `DeployEnded` |
| **Memory record** | `rule` (an owner decision), `fact`, `episode`; newest decision wins; superseded, never edited in place. The chat notes `decisions.md` and `context.md` are written from the records | add → update/supersede | `wsx_core::memory` |
| **Routine** | cron or event only; one scheduler; a one-time run is an approved action (`rule-f16acabb1239bf5d`) | defined, run, recorded | `wsx_core::routine`, wsxd scheduler |
| **Session mode vs chat mode** | `wsx` opens session mode (project → worktree → session); `wsx chat` opens chat mode (Home of chats, a chat, its Threads list); `wsx web` the web client. No switch inside the TUI (`tui-modes-by-command` 6561). Chat mode keeps parity with the web in screens and UX (`tui-parity-screens-and-ux` 8022) and is mode-based (`tui-chat-mode-keys` 8047) | by command | `crates/wsx/src/app*` (session), `home.rs`, `chat_view.rs`, `task_chat.rs` (chat mode) |
| **Home** | one row per listed open chat of every project, newest first, three lines (name · project, what waits, message), one row shape built once per chat (`home-chat-rows-same-state` 5329). Hidden (n) folds at the bottom. No For you row, no sessions, no overview screen (`remove-abandoned-overview` 7240) | row appears with a message, leaves by dismiss/close | `chats::open_rows` (to be the only builder) |

```mermaid
stateDiagram-v2
    [*] --> Open: New chat
    Open --> Hidden: Dismiss (swipe)
    Hidden --> Open: new message, or New chat with that name
    Open --> Closed: Close (name free)
    Closed --> Open: New chat with that name
    state Open {
        [*] --> Main
        Main --> Thread: owner message / lead's link
        Thread --> YourTurn: an ask opens
        YourTurn --> LeadWorking: the owner answers
        LeadWorking --> Done: task live or closed, quiet
        Done --> YourTurn: a new ask
    }
```

### 2.1 Where two decisions conflict (the newer wins)

| Topic | Older (slug, date) | Newer wins (slug, date) | Effect |
|---|---|---|---|
| Threads exist | `rule-3e37bb8fb236e42f`, `rule-1d3841c3296f260b` (11-11: no thread feature, no thread UI) | `chat-system-go` (508) → `flat-chats-two-for-wsx` (5670: none) → `thread-messages-stay` (6685) → `chat-two-places-one-list` (7416) | threads exist, one Threads list; the 11-11 pair and `flat-chats-two-for-wsx`'s thread half are dead |
| Thread closing | `thread-close-reminder-and-count-policy` (reminder, cap) | `threads-no-cap-no-autoclose` (5278) | no cap, no auto-close |
| Thread strip | `thread-strip-above-composer`, `thread-strip-inside-card` | `chat-two-places-one-list` (7416: one pill, Threads) | no strip |
| For you | `task-views-option-b` (4806: For you / Moving / Waiting bands), `thread-owner-items-findable` ("items stay in For you") | `chat-reads-like-chat-1208` (7125) → `home-no-for-you-row` (7535) → `threads-list-no-filter-1211` (7464: no Your-turn filter, an order) | For you is an order and a mark, not a list; `lead-mode-chats-first-tui` and `tui-modes-by-command` still say "For you" |
| Home chat | `orchestration-model-yes` (4806: one home chat per repo) | `no-home-chats` (5935) → `project-main-chat` (5938) | main chat is the owner's mark |
| To check | `to-check-three-actions`, `manager-skips-outdated-checks`, `lead-passes-checks-from-words` (7590), part of `no-hold-for-looks` (7624: "captures stay as one To check item") | `look-is-a-plain-message` (7677, 7679) | no item, no Pass/Fail |
| Manager rotation | `rule-282a4a40f890c0ac` (400K), `manager-rotation-160k` (4806, conditional), `rule-c1468fa979e8e6b8` (150k) | fact `rotation-160k-failed` (the replay failed); `lead-is-a-plain-session-and-more` (Claude 400000) | 160k and 150k are dead |
| Tests | `e2e-tests` (scenario asserts, 5349 on) | `tests-model-and-integration` (7652-7654) | no e2e, no unit test by reflex |
| Skill names | `memo-607-6ddc27d59c364b01` (`owner:<name>` in step prompts) | `skill-names-without-owner-prefix` (6905), `skills-routed-by-wsx` (7519) | wsx routes, the prefix is never shown |
| Two records, one rule | `no-fixed-numbers` ≈ `lead-settable-numbers`; `web-pills-small-no-own-line` ≈ `web-small-buttons-share-a-row`; `session-mode-superset` ≈ `lead-is-a-plain-session-and-more` | the later of each | merge |
| Open | `ui-work-goes-to-wsx-ui` (5896: UI goes to the `wsx-ui` chat) vs `flat-chats-two-for-wsx` (exactly two chats) vs the present (this task's UI is decided in the wsx chat) | not decided | **question for the owner (§6)** |

## 3. Mismatches: shared core first

"Proof" is the check that shows the fix holds, by the tests-model-and-integration rule: an integration test at the
owner (`crates/*/tests`), a compile/type check, or reading the diff. Lines are estimates, not measured, unless a
count is named.

| # | Where | The model says | Found | Wrong | Fix | Proof | Lines |
|---|---|---|---|---|---|---|---|
| 1 | `wsx-core` `task/needs.rs:126-203,675`; `thread::waiting_looks`; `docs/tasks.md:379`; `docs/design/look-messages` "Your turn" | a look is a plain message and nothing waits (7679; the task text says the owner answers in words) | the newest unanswered look is an ask of kind `AskKind::Look` and makes the thread *Your turn* until the owner writes | code and doc | cut `AskKind::Look`, `Card::Look`, `waiting_looks` and the doc bullet; a look is a message and the thread state follows the task. **Owner decides (§6, question 1)** because it changes when the owner is called | `task_look.rs` and `task_needs.rs`: a look adds no ask and `counts.turns` does not change | −80 |
| 2 | `wsx-core` `chat_migrate.rs` (734) + `tests/chat_migrate.rs` (286); callers `wsx-web/src/lib.rs:151`, `wsx/src/task/chat_runner.rs:262` (after #680) | places are stored, nothing is guessed; the module says itself "delete once no log holds `"to":[`" | frozen read-time matching for logs from before #630, swept at every `wsx web serve` and chat start | code (finished migration) | run `chat_migrate::sweep` on the owner's logs; when it reports nothing left, delete the module, its test, both calls and the `.pre-places` backups | `rg '"to":\['` over the chat logs is empty; `chat_threads.rs` keeps proving the stored model | −1,020 |
| 3 | `chats::open_rows` (`chats.rs:979`), web `chat_contacts` (`wsx-web/src/tasks.rs:1161`), TUI `home.rs` reading `ledger["for_you"]` (`home.rs:1214`), `chat_view::rows(&Value)` (`chat_view.rs:471`) | Home's row is built once per chat; web and TUI only draw it (`home-chat-rows-same-state`) | three builders; the TUI re-reads JSON of a ledger | code | after #681: `chats::open_rows` is the only builder; web and TUI draw `ChatRow`. After #679 for the TUI half | `chat_rows_ask.rs`/`chat_rows_talk.rs` hold the fields; delete the duplicate assert in `wsx/tests/web_chat_scope.rs:291` | −250 |
| 4 | `for_you` field: `task/ledger.rs:226`, `wsx-web/src/tasks.rs:211` (`ForYou`), `web/tasks.js:763`, `web/task.js:167`, `wsx/src/ui/home.rs:240` (`for_you()`), `wsx-core/tests/task_for_you.rs` | For you is an order/mark of the Threads list (7125, 7535); one word, *Your turn* | a second list of asks (`needs::rows`) beside `thread::list`, named For you | code, docs | after #681/#679: drop the separate list; `counts.turns` and `ThreadState::YourTurn` carry it; the agent ledger field becomes `asks` | `wsx-web` `tests/types.rs` + `typecheck.rs` fail on a removed field; `task_for_you.rs` renamed `task_asks.rs` | −60 |
| 5 | `task::status` waits vs `needs::word` vs `thread::ThreadState` | two vocabularies for the owner (task word by whose move; thread state); waits shown only in the thread | `docs/tasks.md` "Words" lists five words (`Closed` too) and "Asks" says For you is "one row per thread that asks" | doc | reword the two sections to the model (four words, closed leaves lists; For you is an order) | reading the diff | 0 |
| 6 | `manager` as a name of the lead: author string `"manager"` stored in logs (`chat.rs:637`, `chats.rs:38,56,189`), `MANAGER_*` and `manager.sock` (`store.rs:1181-1558`), `usage.rs` `Who::Manager`, push key `manager` (`wsx-web/src/push.rs:34,387`, `web/settings.js:13`), web `Manager` struct (`wsx-web/src/tasks.rs:855`), `bubbles.js` `speaker="manager"`, `managerState`, `docs/web-client-tasks.md:78` "manager chat" | the word is *lead* | 117 files contain the word, many for other things (`PushManager`, the project-group manager, `ui/integration_manager.rs`); stored keys are on disk and in browsers' push choices | code, docs | rename identifiers, CSS data attributes and doc words to *lead* in one pass; leave the three stored strings (log author, socket name, push key) as named, and list them once in `docs/design/internal-state.md` so they are deliberate, not forgotten. A stored rename needs a read-side rule, which is a second path, so it is not done | `cargo build`, `typecheck.rs`; no behaviour change | ±0 (rename) |
| 7 | `wsx-web/src/tasks.rs` `Overview`, `overview_of`, `lib.rs:72` `overviews`, `http.rs:1331,1529` routes `GET api/tasks` and `api/tasks/<p>`, `web/tasks.js:665` | the Overview screen is abandoned (`remove-abandoned-overview` 7240); the Home rows come from one list of chats (`home-chat-rows-same-state`) | the payload that feeds a chat is still named and routed as the overview. `GET api/tasks` (every project) is read by `web/task-api.js:14` `loadTasks()`, called at the stream's open and on every reread by `web/main.js:230` (`reread()`), which fills `state.tasks`; its readers are `store.js:82` `needsCount` (the app badge), `store.js:198` `chatPlace` (which project holds a chat: `main_chat`, `chats`), `projects.js:15` (`counts.needs` per project), `tasks.js:179`, `tasks.js:669` and `main.js:138`. So the route is in use, not unused | name (the Overview screen is gone) and a second source of chat rows | after #681: move those readers to Home's chat rows (`chats::open_rows`: each row has its project, main-chat mark and counts) and one total of what waits for the badge, keep `GET api/tasks/<p>` as the chat read renamed to what it is, then **delete `GET api/tasks`** (`http.rs:1331`, `tasks::overviews`, `lib.rs:72`, `loadTasks()` with no project, `readingAll`) | `typecheck.rs` (`tsc`) fails while a reader still uses the removed field or `Overview[]` type; `rg 'api\("api/tasks"\)' crates/wsx-web/web` is empty; `wsx/tests/web_chat_scope.rs` asserts the chat read and Home rows still carry project, main-chat mark and counts | −40 |
| 8 | `web/task.js:1` header "One task, in its sheet over the project chat" | a task is a thread with a state, no task page (7416) | file now holds `TaskState` (used by `threads.js:10`) and the sheet comment | comment | reword the header; no code removed (`TaskStory` is used by `task.js` only through its own sheet — check with `tsc` after #681) | `typecheck.rs` | 0 |
| 9 | `docs/tasks.md:128,134-139,478`, `docs/web-client-tasks.md:8,33` | same as rows 1 and 4 | `look` ask kind; "the ledger's `for_you`"; "overview: `for_you`" | docs | follow rows 1 and 4 | reading the diff | −15 |
| 10 | `docs/design/*` | a built design's contract lives in `docs/*.md`; decisions live in memory; a design doc stays only while it is a plan | 52 entries on base (53 with this folder), 8,676 lines; the 0.44 cleanup (`lean-0.44` F1) removed pictures, not text | docs | **Tier A** (README says "built", contract named in `docs/*.md`, at most 2 outside citations): `chat-scenarios`, `notifications`, `notify-settings`, `private-chats`, `private-copy`, `task-cleanup.md`, `tui-home`, `tui-items-fold`, `skill-tokens`, `look-messages` = 1,004 lines, plus `composer-keys` (two orphan pictures `after-390.png`, `before-390.png`, no README, no citation: cut). Each points at a contract in `docs/*.md` in its README (checked with `rg`). Four have citations to reword first: `docs/web-client.md` (`notifications`, `notify-settings`), `web/settings.js` (`notify-settings`), `crates/wsx/tests/private_chat.rs` and `docs/tasks.md` (`private-chats`, `private-copy`), and `docs/design/tui-mermaid` cites `task-cleanup.md`, `tui-home` (Tier B, goes with them). **Tier B** (built or superseded, but the README states no status, names no contract in `docs/*.md`, or several code comments cite it, so each needs a status check and its citations reworded first): `agent-names` and `thread-model` (no contract named in their READMEs), `reply-progress.md` (59, "task 604: built", no contract named), `tui-chat-markdown` (78, built, contract `docs/tasks.md` "TUI", but its "Not built" table (unread marks wait on #602) must be kept in memory or tasks.md first), `web-polish.md` (83, cited by `app.css` twice and `docs/web-client-chat.md`; status not stated), `task-asks`, `task-threads` (+`.md`), `owner-state`, `tui-refresh`, `approve-feedback`, `thread-model-refactor`, `thread-list`, `thread-row-words`, `deploy-indicator`, `deploy-note`, `deploy-running`, `ready-notice`, `peer-talk`, `folder-head`, `home-project-line`, `home-no-for-you`, `keyboard-scroll`, `chat-threads-research.md`, `tui-mermaid` = about 5,020 lines. **Keep** `sccache` (68: the #655 measurement, "not clearly faster, nothing is wired in", is the open proof of rule `sccache-wsx-layer`, which still says the layer is gated on it; the record gets the result, the doc stays until then), `owner-search` (366 + 8 pictures: a decided design the owner has not picked yet, `memo-649-b972519207742f4f`),: `chat-places.md` (13 citations), `scheduler.md` (9), `skill-routing`, `hot-paths`, `secrets`, `internal-state.md`, `lean-0.44`, `home-hidden-chats` (a decided design not built), `tui-parity`, `unify`; plans the owner has not decided stay as `lean-0.44` already says: `web-solid.md`, `model-levels.md`, `client-plugins.md`. `nanolize` + `nanolize-pilot.md` (276): the no-go is in `memo-624-a016e502c599876c`; keep the pilot (the proof), cut the README | `rg -o 'docs/design/<name>'` over `crates scripts docs README.md` has no hit for each deleted name; `no_screen_journeys` and doc-link tests pass | −1,004 (A), up to −5,020 (B), −184 |
| 11 | `docs/design/task-threads.md` | a task thread is not "topic threads (#507, deleted in #550)" | its comparison table still names the removed topic threads; `thread-row-two-lines` says "else its topic" | docs | goes with Tier B; until then no edit | — | in 10 |
| 12 | `scripts/` | scenarios exist only for a core contract (`tests-model-and-integration`); `boundary` and `memory` are the two declared | `test-manager-boundary.py` is named with the old word; `retrospect.py` + `retrospect-prompt.md` (rule `rule-79b70df3015c1efb`) are named only in `docs/tasks.md` and `docs/design/private-chats` — **Assuming** the daily routine is the owner's, not wsx's | name; maybe dead | rename `test-manager-boundary.py` to `test-lead-boundary.py` with the host's scenario command (needs the owner's declared check list changed: question 3); keep `retrospect.py` only if a routine on the owner's machine still runs it | `wsx routine list` on the owner's machine | ±0 |
| 13 | TUI chat mode: `home.rs` (1,526), `task_chat.rs` (3,273), `chat_view.rs` (511), `ui/home.rs` (794), `ui/task_chat.rs` (1,793) | parity with the web; the same row builder; mode-based keys | not read in depth: #679 owns these now | — | **after #679**: re-run this audit on rows 3 and 4 and on any web-only vs TUI-only decision (Hidden (n) is decided and unbuilt in both) | — | — |
| 14 | `chat_runner.rs` (2,580), `instructions.rs` (165), `notes.rs`, `wsx-core/src/task/chat*.rs` | lead context from stored places and the living goal | not read in depth: #680 owns these now | — | **after #680**: re-run; check `instructions.rs` against the "Words" and "Looks" sections after row 1 | — | — |

Not found, checked: `To check` is gone from code (`rg -ci "to check|check_item|collect_verify"` finds 32 lines,
all migration code, tests and doc text about the removed item); `Home::you` and `api/tasks/for-you` are gone; no
`role` rooms or `roles/` remain (`rg -w role` hits only `policy::Role`); `topic` appears in code only as the help
screen's `Topic` and a push-settings legacy key; `derived chat` appears nowhere in code.

## 4. Memory record ops

No `delete` verb exists (`wsx memory --help`: search, recall, add, update, supersede, get, reindex, status, list).
`supersede OLD NEW` needs an active NEW; `update` rewrites a record and keeps the old text in the log. A one-shot with
no lasting rule has no NEW, so those ops need a way to retire a record (question 4).

**Supersede (a newer decision replaces it)**

| OLD | NEW | Why |
|---|---|---|
| `rule-3e37bb8fb236e42f` | `chat-two-places-one-list` | "no chat thread feature" |
| `rule-1d3841c3296f260b` | `chat-two-places-one-list` | "no chat thread UI" |
| `chat-system-go` | `chat-two-places-one-list` | first thread design, replaced twice |
| `thread-close-reminder-and-count-policy` | `threads-no-cap-no-autoclose` | cap and auto-close dropped |
| `thread-strip-above-composer`, `thread-strip-inside-card` | `chat-two-places-one-list` | one pill, no strip |
| `thread-owner-items-findable` | `ask-one-home-structure` | "items stay in For you" |
| `task-views-option-b` | `chat-reads-like-chat-1208` | bands and numbers column gone |
| `orchestration-model-yes` | `no-home-chats` | "one home chat per repo" |
| `to-check-three-actions`, `manager-skips-outdated-checks`, `lead-passes-checks-from-words` | `look-is-a-plain-message` | To check is gone |
| `manager-rotation-160k`, `rule-c1468fa979e8e6b8` | `lead-is-a-plain-session-and-more` | the 160k replay failed (`rotation-160k-failed`) |
| `e2e-tests` | `tests-model-and-integration` | no e2e |
| `no-fixed-numbers` | `lead-settable-numbers` | same rule |
| `web-pills-small-no-own-line` | `web-small-buttons-share-a-row` | same rule |
| `session-mode-superset` | `lead-is-a-plain-session-and-more` | same rule, keep the "session mode" name line |
| `memo-607-6ddc27d59c364b01` | `skills-routed-by-wsx` | `owner:` pins in prompts |

**Update (cut the dead half, keep the rest)**

| Record | Cut |
|---|---|
| `flat-chats-two-for-wsx` | "no threads"; keep "no derived or sub-chats" |
| `no-hold-for-looks` | "its captures stay as one To check item" |
| `owner-items-say-what-is-asked` | the To check wording |
| `home-row-no-sessions` | "To check, manager reply" → asks, lead reply |
| `lead-mode-chats-first-tui`, `tui-modes-by-command` | "For you" tab/page |
| `rule-282a4a40f890c0ac` | the 400K manager rotation half |
| `sccache-wsx-layer` | add the #655 result (`memo-655-78a1d55e63c5bb43`: not clearly faster, layer kept on a tag), so the "gated on the measurement" is closed one way or the other; the owner decides whether the rule stands |

**Retire (names a file that is gone from `docs/design`, or a one-shot approval with nothing left to decide)**

- Names a deleted design file: `manager-mode-plan-owner` (`manager-mode.md`), `rule-e455f65d3f0358bf` (`memory-system.md`),
  `owner-6041-lean-refactor` (`work-model.md`, `root-cause-refactor`), `refactor-q1-q5-yes`, `one-refactor-all-open-tasks`,
  `fable-on-request` (`orchestration-lean.md`), `manager-idle-written-handover` (`manager-event-model.md`),
  `deep-refactor-first-principles`, `tree-context-from-memory`, `refactor-steps-go-live-at-once` (kept lasting part is
  `land-goes-live-at-once`).
- One-shot approvals: `rule-8105aa8f23a7ac17` ("고고", release 0.43.0), `rule-b8808eee71038c4a` ("yes", land #380),
  `owner-5859-yes-to-all`, `land-all-when-done-1116`, `close-exited-swap-approved`, `rule-59f0e98d94c47d2c`
  ("Scale-out is a parked note").
- Bare or subject-less decision lines (the text is a quote of an answer, not a rule): `rule-e455f65d3f0358bf`
  (`"try": …`), `rule-ea006eb7de76454f` (`"that will add cost nah?"`), `rule-4330d0b08aad6bd4` (waits on a #385 result that
  came back as `rule-c1468fa979e8e6b8`).
- Facts naming removed things: `memo-396-0767b91c747ebcfb` (`manager@<project>`), `memo-397-f9ea9d15a7fda5d5` (role
  rooms), `memo-411-85a1e79daafe5ca7`, `memo-418-04c6a251fe228d08` (roles→chats migrate), `memo-471-db53a90d6270f359`
  (per-repo `home.json`), `memo-472-2ca95fd51f1703af` ("Duties"), `memo-518-d8644315ac51eacb` ("Manager in tasks.js",
  old thread order), `memo-550-118fc8f3939d7fb9` (says `thread.rs` was deleted, it exists), `memo-534-e131b51d0d702820`
  (threads removed), `memo-580-6882bc813afb306b` (a proposal now decided), `memo-566-98703b4cee85e6e2` and
  `memo-629-ccaa93df22580716` (Playwright e2e and web scenario, gone), `memo-574-22776998f8bbeab1`,
  `memo-493-dff773006c97a771` (To check items), and `section-a6023d6a660508fb`, `section-2eeeb3859f61d396`
  (`context.md` lines naming `Needs you`, `ask_covering`, `checks::item_*`). Rewrite `memo-507-fdfc45d6f225bb91` (thread
  key) as the one current statement of `thread` when `memo-550` goes.
- Keep: `skill-flow-*` (recorded flow data, not knowledge; owned by #653), `tcc-wsxd-ssh-attribution`.

The notes `decisions.md` and `context.md` of the chat are not edited here; they are regenerated from the records after
these ops, as `docs/memory.md` says.

## 5. Estimate of lines removed

| Part | Lines |
|---|---|
| `chat_migrate` module, test, two calls (row 2) | −1,020 |
| Home rows built once, `for_you` and `Overview` gone (rows 3, 4, 7), after #681/#679 | −350 |
| `AskKind::Look` and its doc (rows 1, 9), if the owner says yes | −95 |
| `docs/design` Tier A (row 10) | −1,004 |
| `docs/design` Tier B after the status check (row 10) | up to −5,020 |
| `nanolize` README | −184 |
| **Total** | **about −2,650 sure, up to −7,670** |
| Memory records | about 45 of 389 retired or merged |

The renames (row 6) and the TUI/chat-host rows (13, 14) are line-neutral until #679 and #680 land.

## 6. Questions for the owner

1. **Does an unanswered look make the thread Your turn?** Today yes (`AskKind::Look`, `thread::waiting_looks`). The rule says
   the owner answers in words and nothing waits. I would cut it; the owner decides.
2. **Which chat takes UI work?** `ui-work-goes-to-wsx-ui` and `flat-chats-two-for-wsx` say two chats, `wsx` and `wsx-ui`.
   The wsx chat has been deciding UI since. One of the two records goes.
3. **Rename `test-manager-boundary.py` and the `boundary` check?** The scenario name is the host's declared check
   (`boundary`); the file name is leftover wording only.
4. **How are records retired?** There is no delete. Either add a `delete`/`retire` verb to `wsx memory`, or supersede each
   one-shot into a single `episode` record "decided and done" so the list shrinks.

## 7. Order of the build steps

1. Memory ops (§4) after the owner's answers 2 and 4 (no code, no wait).
2. `docs/design` Tier A, then Tier B after its status check (no code, no wait).
3. `chat_migrate` removal once the sweep reports empty (after #680 for the `chat_runner.rs` call).
4. Rows 3, 4, 7, 8 after #681 and #679; row 1 after question 1.
5. Row 6 rename last: it touches the most files and the three stored strings stay.
