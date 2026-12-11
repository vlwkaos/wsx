# What waits on you: where you answer, and what stays (#634)

Built. `built/` holds the screens (web 390 px, TUI 80 columns); redraw them with
`python3 -B docs/design/approve-feedback/capture.py`. The contract is in
[../../web-client-tasks.md](../../web-client-tasks.md). ref: owner 7345-7348, 7389, 7397, 7416-7439.

## What went wrong

| Report | Cause |
|---|---|
| "Your turn" under a reply, Approve nowhere (7345) | the tag opened the Threads list and dropped the approval |
| A press leaves nothing (7348) | a decided ask was in no list, and the notice was dropped for approve, deny and land |
| Reply on a To check item closed the thread (7397) | `CheckRow` closed the dialog it sat in, which was the thread |
| Threads and Tasks were nearly the same (7416) | two lists and two pages over one subject |

## Screens

```mermaid
flowchart LR
  M["main chat"] -- "approval asked here: Deny, Approve on the bubble" --> M
  M -- "bar, row, card, #n" --> T["thread: one subject"]
  L["Threads: the one list"] --> T
  H["Home: Chats / Activity"] -- "a row" --> M & T
```

A task is one thread, with where it stands on top. The Tasks list, the task page, the To check sheet and
the TUI's tasks popup are gone. The TUI keeps its task detail beside the chat, opened by a `#n` link.

## One state, where it is read from

```mermaid
stateDiagram-v2
  [*] --> Active: something waits, or a reply is unread
  Active --> Quiet: nothing waits and all is read
  Quiet --> Past: tasks.chats.threadPastDays with no message
  Quiet --> Active: a new message
  Past --> Active: a new message
```

- Thread life: `wsx-core` `thread::set_life`. It is read from the stored log, tasks and asks, and from the
  clock, so it is not stored a second time. Past threads are those in the part of the chat that is read;
  older ones are found with `wsx chat search`.
- Activity: `feed::of_chat`, the newest line of each place, read from the chat's rows.
- A press leaves its line from the record that already holds it (the approval, the task, the check item,
  the chat log). The drawings had a new `asks.jsonl`; no second record was needed.
- A refused press is not stored: the ask stays, with the reason under its buttons.
- No push for a chat or thread that a page of the device has on screen.

## Proof

| Test | Fails when |
|---|---|
| `wsx-core` `chat_threads` | a thread's life, the list order or the feed is wrong |
| `wsx-core` `chat_rows_ask` | a decided approval leaves its reply or its task's thread |
| `wsx-web` `asks.test.mjs` | a bubble has no buttons, a decided one keeps them, or a push misses an open place |
| `wsx` `task_chat` | `T` does not list and open threads |
