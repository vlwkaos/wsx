# Where your message is, and where the lead answers it

Status: proposed (#627). Nothing in the product is changed yet.

The owner (wsx 7252, 7254): "Active threads do not seem to show under the input at once ... fix the
thread's internal model." "A reply shows working in the main chat, then moves to the thread ...
which place is being answered, and how, does not show." "When messages come in at once I cannot
tell whether they are queued, steered or should hang on the threads together. Can one response
leave answers in several places?"

## One state per message

Each of your messages has one state, read from the chat log by wsx-core, the same for web and TUI.

```mermaid
stateDiagram-v2
    [*] --> Waiting: your message is logged
    Waiting --> Read: delivered (a turn starts with it, or takes it at its next tool call)
    Read --> Answered: a reply names it (its `to`)
    Read --> Waiting: the turn gave no reply (`stopped`, `limit`)
    Waiting --> [*]: moved to another chat (`routed`)
    Read --> [*]: you stopped the project
    Answered --> [*]
```

- The typing dots show in every thread, and in the main chat, that has a **Read** message with no
  answer: several at once when one turn answers several threads. The server says where; the page
  does not guess.
- A thread is **Lead working** while a message in it is Waiting or Read, or its task is in progress.
  Your turn and Done stay as they are.
- A busy turn with no message of yours (wsx's events) keeps the dots in the main chat, as today.

## Today and after

| | today | after |
|---|---|---|
| Has the lead got your message? | no mark | `Waiting` or `Read` beside its time; nothing once answered |
| Typing dots | one place, guessed from your newest message | each place with a Read, unanswered message |
| You send inside a thread | the page waits for the server's change event to list it | the page reads the chat right after Send |
| Send while the lead works | an arrow; its accessible name is "Queue", also when the message goes into the running turn | "Send" |
| One reply, several threads | works when the reply quotes each message | unchanged |
| A reply to two threads that quotes only one or none | stays in the main chat; the threads stay "Lead working" | stays in the main chat; the threads read "Done" |

## Why threads are not answered in parallel

The chat has one lead and runs one turn at a time: one conversation and one checkout. Two turns at
once would not know what the other decided and could change the same files. A message sent during
a turn joins it at the lead's next tool call, and one reply is cut into every thread it answers:
the lead writes `> message <id>` before each part and wsx puts each part in that message's thread
(`thread::split_reply`). A message sent while the lead writes its last words waits for the next
turn, and says `Waiting`.

## Pictures

Two threads, one turn reading both, and a third message that came too late for it. The words are
made up and a stand-in answers the host's status call, since no agent starts inside a task's
boundary. `today` is the built screen; `after` is the same screen edited.

| | today | after |
|---|---|---|
| web 390, main chat | ![](working-chat-390-today.png) | ![](working-chat-390-after.png) |
| web 390, a thread | ![](working-thread-390-today.png) | ![](working-thread-390-after.png) |
| TUI 80, main chat | ![](working-chat-tui-80-today.png) | ![](working-chat-tui-80-after.png) |
| TUI 80, a thread | ![](working-thread-tui-80-today.png) | ![](working-thread-tui-80-after.png) |

The one reply lands in both threads (built today, unchanged):

| web 390, main chat | web 390, a thread | TUI 80 |
|---|---|---|
| ![](answered-chat-390.png) | ![](answered-thread-390.png) | ![](answered-chat-tui-80.png) |

## Your pick: what the Threads pill counts

The pill stays an icon and a count. Today it counts only threads where it is your turn, so a thread
you just wrote in shows nowhere under the input.

| A: your turn only (as today) | B: your turn and lead working |
|---|---|
| ![](pill-a-390.png) | ![](pill-b-390.png) |

- **A**: the number always means "waits for you". The thread you wrote in is under `All`.
- **B** (recommended, it is what answers 7252): the number is every open thread, your turn first in
  the list, and the list opens with all of them. `Your turn` still filters it, and Home's For you
  link still opens it filtered. Home's rows count the same as the pill.

## Offered, not planned

- The Threads list orders and dates a thread by its first message, so a thread you just wrote in
  does not move up. It could use the newest message.
- While the lead is held (a usage limit, an error), a thread message waits in the queue above the
  composer, not in its thread. It could show in the thread, marked `Waiting`.

## How it is verified once built

- wsx-core (`tests/chat_threads.rs`): two messages in two threads delivered in one turn leave both
  threads Lead working; one reply quoting both lands in both and both are Answered; a message sent
  during the final text is Waiting, then Read in the next turn.
- Web server (`wsx/tests/web_chat_scope.rs`): a message said in a thread is in the Threads list on
  the next read.
- Host: a turn retried after a limit logs its held messages as delivered again, so they read Read.

Pictures: `cargo build -p wsx -p wsx-daemon && python3 -B docs/design/thread-model/capture.py`.
