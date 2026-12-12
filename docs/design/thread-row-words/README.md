# A task row in the Threads list says what to check

The owner (wsx 7550): a task thread that is their turn "lists task number and says to check", so each
one has to be opened to see what it is about. Rule `owner-items-say-what-is-asked`: an item says in its
first line what the owner must do and which task it belongs to.

## What it does now

| Row | Title line | Line under it |
|---|---|---|
| Open items to check | `#<n>: check <first item, one line, cut at 70> [· +<k> more]` | `#<n> <title>` and its age |
| Ready, open items | the same words (`ReadyAsk::row`) | the same |
| Question, fix, stopped, approval | the ask's own line (`needs::Ask::line`), as before | `#<n> <title>` |
| Not the owner's turn | the task's name, as before | its state word and the last thing said |

- The check words are made in one place, `checks::words`. `needs::rows` uses them for a thread of items, and
  `status::ready_ask` for a ready task, so the chat's row, the Threads list, the main-chat card, the TUI and the
  feed say the same.
- `thread::arrange` sets `last` of a task root that waits for the owner to the task's name, so the web and the TUI list
  draw it with no change of their own. A waiting task's last talk no longer stands in that place; the card in its thread has it.
- Order: the title line is what to do and the line under it is which task. The design text had the task first. The
  lists draw `text` first and `last` second, and the TUI card draws `text` as what to do, so this needs no web or TUI file.

## The real chat, before and after

A copy of the real wsx chat's log, tasks and `checks.jsonl` (read-only, `XDG_STATE_HOME=.work/dump`), read by
`crates/wsx-core/examples/thread_rows.rs`: each task row of the Threads list is its word, its title line and, under it,
its line. The rows on top are messages the lead wrote that ask, so they keep their words.

Before:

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

After (the rows at the top keep the ask's words and gain the task's name under them):

```
your_turn    There already is a search engine: `wsx chat search` ranks matches across all chats, notes and task history. Leads use i…
             #639 Remove Home's For you row and what only it needs
your_turn    #638's drawings are ready: open **#638** to see them. I'd pick **A**. Each card has an arrow: `← wsx` for a message you…
             #638 Lead-to-lead talk: show sent vs received
your_turn    #635: check The row and the main chat's end right after you answer, then after th…
             #635 Threads list unfiltered; main chat shows a reply in a thread
your_turn    #634: check After the press the buttons become a line in the same place, a failed… · +1 more
             #634 Chat structure and notifications
your_turn    #625: check How the terminal chat's changes card, file list, Apply and close prom…
             #625 Private chat edits its own copy; owner applies or drops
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

## The built screen

![The Threads list at 390 px, dark](built/threads-390-dark.png)

`python3 -B docs/design/thread-row-words/capture.py` stages two ready tasks (one item and three) and a stopped one in a
wsx of its own and captures the Threads list with the real web build. The title is cut to one line, so at 390 px the end of
a long line, such as "+2 more", is cut; the main-chat card above the list shows it whole.

## Proof

`crates/wsx-core/tests/task_thread_words.rs`: the rows for one and three open items, a question and a task that is not the owner's turn;
`task_ready_notice.rs`: a ready task's words. The design lint of the capture reports 0 errors.
