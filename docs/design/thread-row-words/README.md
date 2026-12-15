# A task row in the Threads list says what to check

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/thread-row-words` names it)._

The owner (wsx 7550): a task thread that is their turn "lists task number and says to check", so each
one has to be opened to see what it is about. On the first capture (wsx 7575) they asked to know what the thread is about first, then its progress or newest message: two lines. Rule `owner-items-say-what-is-asked`: an item says in its
first line what the owner must do and which task it belongs to.

## What it does now (wsx 7575: "what the thread is about first; progress or the most recent message next")

Every row of the Threads list is two lines.

| Thread | Line 1: what it is about | Line 2: where it stands |
|---|---|---|
| Task, open items to check | `#<n> <title>` | `Check <k>: <first item, one line>` (the count first, so a cut never hides it) |
| Task waiting on a question, fix, land, stopped, approval | `#<n> <title>` | that ask's line (`needs::Ask::line`) without its `#<n>: ` |
| Task otherwise | `#<n> <title>` | the newest message, who wrote it first (`ChatRow::last`), else the state word alone |
| Any other thread | its root message's first line, as before | the newest message, else the state word |

- The check words are made in one place, `checks::words`. `needs::rows` uses them for a thread of items and
  `status::ready_ask` for a ready task, so the main-chat card, the feed and the TUI's Needs rows say the same (`#2: Check 3: …`).
- `thread::name_tasks` (run by `arrange`) sets a task root's `quote` to `#<n> <title>` and, for a root that waits on the
  owner, `last` to its ask's words. The web list, the TUI list and the feed already draw `quote` before `text` and `last` as line 2,
  so no web or TUI file changed. A root that is a message (a lead's post) keeps its `quote`, because a reply to it quotes that; its title stays its words.
- The state word is drawn by the lists before line 2 (web: `Your turn · Check 3: …`).

## The real chat, before and after

A copy of the real wsx chat's log, tasks and `checks.jsonl` (read-only, `XDG_STATE_HOME=.work/dump`), read by
`crates/wsx-core/examples/thread_rows.rs`: each task row of the Threads list is its state word, its first line and, under it, its second line.

Before (the old code on the same copy):

```
your_turn    There already is a search engine: `wsx chat search` ranks matches across all chats, notes and task history. Leads use i…
             There already is a search engine: wsx chat search ranks matches across all chats, notes a…
your_turn    #638's drawings are ready: open **#638** to see them. I'd pick **A**. Each card has an arrow: `← wsx` for a message you…
             #638 is now building option A with your change: the card head says the direction in words…
your_turn    #635: check The row and the main chat's end right after you answer, then after th…
             Yes, tapping it already opens that thread. It's now shorter too, and it says where (ba814…
your_turn    #634: check 2 things
             Yes. Home's Activity came from your 7430, "홈에서는 슬랙처럼 어디서 어떤 메세지인지 뜨고". It's the Slack-sty…
your_turn    #625: check How the terminal chat's changes card, file list, Apply and close prom…
             Landed #625
live         #617 Show a running deploy per project · all checked
             Done. The "deploying …" line at the top of the chat now uses the same colour as "working"…
in_progress  #640 Notifications: fit threads, reminder number, tap opens
             Your phone gets notifications in three cases. Each is a switch in Settings:
in_progress  #642 Threads list: a task row says what to check
             No, grey doesn't mean it's taken care of. Yellow is your turn. A grey row isn't waiting o…
in_progress  #641 Home rows: project name on the first line
             
live         #637 One thread model: refactor chat, threads and their views
             Landed #637
live         #630 Place reply parts by message id; tell the lead the thread · all checked
             The screen barely changes. What changed is how it's stored. Before, my reply 7301 answere…
```

After:

```
your_turn    #639 Remove Home's For you row and what only it needs
             There already is a search engine: `wsx chat search` ranks matches across all chats, notes and task history. Leads use i…
your_turn    #638 Lead-to-lead talk: show sent vs received
             #638's drawings are ready: open **#638** to see them. I'd pick **A**. Each card has an arrow: `← wsx` for a message you…
your_turn    #635 Threads list unfiltered; main chat shows a reply in a thread
             Check 1: The row and the main chat's end right after you answer, then after th…
your_turn    #634 Chat structure and notifications
             Check 2: After the press the buttons become a line in the same place, a failed…
your_turn    #625 Private chat edits its own copy; owner applies or drops
             Check 1: How the terminal chat's changes card, file list, Apply and close prom…
live         #617 Show a running deploy per project
             Done. The "deploying …" line at the top of the chat now uses the same colour as "working"…
in_progress  #640 Notifications: fit threads, reminder number, tap opens
             Your phone gets notifications in three cases. Each is a switch in Settings:
in_progress  #642 Threads list: a task row says what to check
             No, grey doesn't mean it's taken care of. Yellow is your turn. A grey row isn't waiting o…
in_progress  #641 Home rows: project name on the first line
             
live         #637 One thread model: refactor chat, threads and their views
             Landed #637
live         #630 Place reply parts by message id; tell the lead the thread
             The screen barely changes. What changed is how it's stored. Before, my reply 7301 answere…
```

## The built screen

The Threads list at 390 px, dark

`python3 -B docs/design/thread-row-words/capture.py` stages two ready tasks (one item and three), one the lead works on and one landed, in a wsx of its own, asserts each row's two lines and captures the Threads list with the real web build.

## Proof

`crates/wsx-core/tests/task_thread_words.rs`: the two lines for one and three open items, a question and a task that is not the owner's turn; `task_ready_notice.rs`: a ready task's words. The design lint of the capture reports 0 errors.
