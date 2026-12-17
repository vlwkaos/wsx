# Owner-facing state: what exists today

Everything that decides what the owner sees on To check, For you and threads. Read from the code at `d2e28b71`; nothing here was reproduced on a screen. The proposal is in [README.md](README.md).

Paths: `core/` = `crates/wsx-core/src/task/`, `wsx/` = `crates/wsx/src/`, `web/` = `crates/wsx-web/web/`, `server` = `crates/wsx-web/src/tasks.rs`.

## Stored

| Fact | Stored in | Written by | Read by | Web words | TUI words |
|---|---|---|---|---|---|
| Task state: `working waiting checking ready failed landed closed` | `<task>/task.json` `state` (`core/mod.rs:74`) | task host only (`wsx/task/host.rs`) | `status::waits_on`, `status::status`, `needs::stage` | through status labels below | the same |
| Why it waits: `WaitOn` `owner disk plan hand load check_slot limit check_run land_stopped asks` | `task.json` `waiting{on,reason,until_ms}` (`core/mod.rs:125`) | host: `owner` `host.rs:523,1000,1017,1170,1446,2255,2271,2905`; `plan :2264`; `hand :1508`; `disk :2608`; `load :2639`; `limit :2740`; `check_run :2880`; `check_slot :3597`; `land_stopped :1045`; `asks :3758` | `waits_on` (`core/status.rs:124`), `waiting_on` (`:655`), `needs::task_need` (`core/needs.rs:220`), `stall::owner_wait` (`core/stall.rs:68`) | table "Status words" | the same |
| `after` (waits for another task to land) | `task.json` `after{task,text,because}` (`core/mod.rs:187`) | `host.rs:1344`, cleared `:1175,:1378` | `waits_on`, `owner_waits_after` (`status.rs:564`), `wakes_its_chat` (`:602`) | `Waiting for #m to land` | the same |
| `hold` (owner tries it first) | `task.json` `hold` | `host.rs:1296` | `waits_on`, `ready`, `ready_ask` (`status.rs:947`) | `Held`; row `open, try it, then Land` | the same |
| Review verdict `land changes none` | `<task>/log.jsonl` `Review` (`core/mod.rs:408`) | `host.rs` `start_review :3853`, `on_review :3952` | `under_review`, `last_review`, `ready_ask` | `Ready, under review`; `open: the review did not pass` / `gave no verdict` | the same |
| Why a turn ended: `blocked`, `orphan`, `stopped`, `result` | `<task>/log.jsonl` | host (`orphan` `host.rs:2900`) | `turn_end` (`status.rs:521`), `wakes_its_chat` counts `blocked + orphan + asking result` over the task's whole life against `CHAT_ANSWERS = 2` (`:593`) | none | none |
| To check item and its verdict `open passed failed skipped replied withdrawn` | `<project>/checks.jsonl` (`core/checks.rs:24,43`) | `collect :176` (host `collect_verify`, `host.rs:4603`), `close :284`, `item_reply :356` (from `wsx/task/chat_runner.rs:754`), `fail :477`, `withdraw_open :253` (on close, `host.rs:1185`), `landed :262` (rewrites the commit only, `host.rs:4523`) | `needs`, `group_checks` (`core/thread.rs:438`), `ready_ask`, server `:354`, TUI chat | `To check`, `Passes if`, icons Reply / Fail / Pass, `All passed`; closed: `Passed`, `Failed`, `Replied: …`, `Skipped` (`web/checks.js:96-108,162`) | `✓`, `N to check` (`wsx/ui/task_chat.rs:520`), keys `p` / `f` (`wsx/task_chat.rs:1439`) |
| Approval request and decision (`DecisionState` `done running failed not_run dropped`) | `<project>/approvals.jsonl` (`core/chat_host.rs:769,837`) | `wsx/task/cmd/approve.rs:196`; decisions `wsx/task/repo.rs:635` | `pending_approvals`, `waiting_approvals` (`chat_host.rs:943,951`), `needs::approving` (`needs.rs:427`) | `Approve` / `Deny`, `Running…` (`web/tasks.js:127`), bubble `Needs you: …` (`web/bubbles.js:190`) | `N approvals`, `Needs you: a1` (`wsx/ui/task_chat.rs:520,741`) |
| Question to the owner | chat log `Reply{asks}` | the lead's turn | `chat::open_asks` (`core/chat.rs:313`): drops it after 7 days (`ASKS_WITHIN_MS :22`) | `Asks you`, `Reply` / `Dismiss` | `?`, `asks you` |
| Answer, dismiss | chat log owner `Message` quote; `Answered{id}` (`chat.rs:465`) | owner | `open_asks` | row goes | row goes |
| Thread read | chat log `ThreadRead{key}` (`chat.rs:473`) | web on open (`web/tasks.js:976`) | `mark_unread` (`thread.rs:367`), `read_since :402` | unread dot | unread dot |
| Thread a message was written in | chat log message `thread` | web, TUI composer | `thread::place` (`thread.rs:61`) | – | – |
| Owner reminder config | project config `tasks.ownerReminder` | owner | `stall::owner_wait` (`stall.rs:68`), only for `Holder::Owner`; posts `waits on you` (`wsx/task/repo.rs:1544-1611`) | reminder line, push | reminder line |

## Derived (not stored)

| Name | Where | Answers | Used by |
|---|---|---|---|
| `Holder` / `WaitsOn` `owner lead review task host check queue limit disk` | `status.rs:88,124` | who an open task waits on | `needs::stage`, status, reminder, web `live` / `rowLine` |
| `status::lead_ask` | `status.rs:192` | the lead's open question about this task | `waits_on`, `task_need`, reminder |
| `status::wakes_its_chat` | `status.rs:602` | does this stop start a lead turn | `waits_on`, `repo.rs:1384` |
| `Status{kind,label,sentence}` | `status.rs:373` | the sentence of one task | task sheet, Tasks list, TUI task view |
| `ReadyAsk{row,label,head,check,lands,close}` | `status.rs:923,947` | what a ready task asks | `task_need`, `ready` |
| `Stage` `working needs_you done closed` | `needs.rs:16,45` | the owner's view of a task | counts, lists, push (`pushes :65`) |
| `NeedKind` `waiting failed land` + rank | `needs.rs:78-122` | order of needs | `Attention`, server |
| `TaskNeed` | `needs.rs:116`, `task_needs :287` | one row per waiting task; To check items alone are kind `check` | chat rows (both), web `task_asks` |
| `Attention.items` (`YouItem`, kinds `waiting failed land approval ask check`) | `needs.rs:382-560` | every For you item | server overview, ledger `for_you` (`core/ledger.rs:224`), TUI Home |
| `ChatCounts{running,open,needs,check,asks}` | `needs.rs:363` | tray numbers | web trays, Workspace marks |
| TUI chat `Item` `Task Check Approval Waiting Ask` | `wsx/task_chat.rs:312,1218-1250` | the pinned block over the composer | TUI chat |
| `ThreadState` `Asks Working Done` | `thread.rs:17`; `set_states :336`, `group_checks :438`, `mark_needs :502` | `Asks`: a row asks. `Working`: the owner wrote last. `Done`: the lead wrote last | bars, Threads list (`listed :411`) |
| `status::tone` | `status.rs:643` | colour of a state word | both chats |

## Screens

| Screen | Built from | Words |
|---|---|---|
| Web Home, For you row | `forYouWords` (`web/trays.js:50`) counts `needs`, `asks`, every check item | `For you`, `3 items in 1 chat: 1 question, 2 checks` (`web/home.js:164`) |
| Web For you page | `task_asks` + approval and ask rows (`web/foryou.js:27-31`) | `N items`, `Nothing waits for you.` |
| Web Home chat row | `overview.chats[].first`, counts | the first need, else `N to check`, else last reply, else `Nothing needs you` (`web/home.js:57-59`); name in accent only for an open question (`:72,:102`) |
| Web Tasks tray | `Reservoir` (`web/tasks.js:236`) | `N wait for you · Open For you` (`:307`); those tasks are not listed there |
| Web chat | `conversation` (`web/bubbles.js:28`) inserts need, ask and check rows itself | `Asks you` (`:304,:315`), `To check` (`:254`) |
| Web thread bar and Threads list | `threadsOf`, `listedThreads` (`web/threads.js:13,59`) | `Asks you` / `Lead working` / `Done` (`:55`) |
| Web task row and sheet | server `stage` + `status` | `working` / `needs you` / `done` / `closed` (`web/task-words.js:29`); sheet buttons `Land` / `Close` / `Pass and land` / `Fail: tell the chat` (`web/tasks.js:157`) |
| TUI Home | ledger `for_you` (`wsx/home.rs:1150`) | tab `For you N` (`wsx/ui/home.rs:136`); a line per item: `?` ask, `✓` check, `!` the rest (`:414`) |
| TUI chat | `chat::read_for` + `mark_needs` (`wsx/task_chat.rs:1218`) | `N questions  N to check  N approvals`; `asks you` / `lead working` / `done` (`wsx/task_chat.rs:209`) |
| TUI Workspace tree | `ChatCounts` | `…` running, `!` needs you, `✓` to check (`wsx/ui/workspace_tree.rs:228`) |

## Status words (`status.rs:655-920`), all inside one task

| Record | Label | Holder today |
|---|---|---|
| working | `Working on <step> (n of m)` | host |
| waiting `owner`, worker blocked or orphan | `Waiting for your answer` or `Waiting for its chat` | lead, or owner past 2 stops |
| waiting `owner`, stopped by request / interrupted | `Stopped` / `Interrupted` | owner |
| waiting `owner` + `after` | `Waiting for #m to land` | task |
| waiting `plan` | `Plan ready, waiting for you` | owner |
| waiting `hand` | `Waiting for you to hand it back` | owner |
| waiting `check_run` / checking / `check_slot` / `load` | `Running checks`, queue words, `Waiting for its turn to start` / `Waiting for the Mac's CPU to free up` | check or queue |
| waiting `limit` / `disk` | `Waiting for the usage limit` / `… disk space` | limit, disk |
| ready, `asks` | `Waiting for your answer` | lead, or owner |
| ready, reviewing | `Ready, under review` | review |
| ready | `Ready: <ReadyAsk.label>`; `Held`; `Landing stopped` | owner or lead |
| failed | `Failed` | owner |
