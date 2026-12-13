# Chat places and quotes

Status: approved by the lead (owner 7309 asked for the design first); built in #630. ref: owner 7299, 7303, 7308, 7309.

## What is wrong

A place (thread or main chat) and a quote are worked out from text on every read.

| Where | What is guessed |
|---|---|
| `thread::split_reply` | which part of a reply answers which message, from `> <first line>` lines |
| `thread::place` | a row's thread, from quote words, `#<n>:` lines, `named_task` words, part keys |
| `thread::thread_of` | a reply's thread, as its first threaded part (so 7301's question showed in task-617) |
| `chat::walk_asks` | which question a message answers, from quote words, a task number, else the newest one |
| web `threadReply`, TUI `thread_answers` | a hidden quote of the newest lead row, so "this message is in this thread" |
| web `say` text | `> thread <key>`, `> message <id>`, `> check <id>` lines the host parses back out |

## Rules

1. An entry is in one place. It stores `thread` when written; no `thread` is the main chat.
2. A quote is a reference. No entry's text holds a quote line.
3. A reply is cut when it is written: one entry per answered message.
4. Every reply that says something is a bubble (owner 6832, 7318; rule `lead-replies-are-bubbles`). No length makes a reply quiet: `quiet` is written only on a host's quiet post (`Skipped: <check>`, drawn as a muted line) and on a reply that says nothing (`-`, drawn not at all).
5. Readers read fields. Only two things read words, both at write time and both the lead's input: its `> message <id>` / `> task <n>` / `> main` marker lines, and `asks_owner` (a last line that ends with `?`).

## Entry types

```rust
/// Where an entry is; none is the main chat. Stored as the row key of the root: the one
/// owner of thread membership. A root's own entry is not in its thread.
pub enum Thread { Message(u64), Reply(u64), Task(u32) }   // "message-5" "reply-7" "task-617"

/// What an entry quotes. The line shown is drawn from the referent at read time.
#[serde(untagged)]
pub enum Quote {
    Entry(u64),                       // 7243 (the stored form of today's `quote`)
    Check { check: String },          // {"check":"c4"}  (replaces `Message.check`)
    Task { task: u32, line: String }, // a task's ask row, answered by its buttons or `r`
}

Message { id, from, text, short, for_owner,
          quote: Option<Quote>, thread: Option<Thread> }

Reply   { id, text, usage, quiet, asks, provisional, level, post,
          answers: Vec<u64>,          // replaces `to`
          quote: Option<Quote>,       // set when the quote is shown
          thread: Option<Thread>,
          see: Option<u64> }          // no text: "answered in entry `see`"
```

- `Quote::Task` keeps its `line`: the row is not an entry and its words change with the task, so there is nothing to draw it from later. Nothing is matched against it.
- Every bubble is one entry. A Reply on a bubble sends `Quote::Entry(that id)`; on the web a bubble inside a thread has Reply too, since the thread's composer no longer quotes by itself.
- The say request carries the fields (`ChatRequest::Say { text, quote, thread, .. }`). The text is only the owner's words.

## Write path

```mermaid
flowchart TD
  O["owner: text, quote, thread"] --> A["accept: thread = the root of what was sent,<br/>else the quoted entry's thread,<br/>else the task of the check or task quoted"]
  A --> M[("Message")]
  M --> T["turn text: each message's id, place, quoted entry"]
  T --> L["lead's words with > message id / > task n markers"]
  L --> C["compose_reply: cut at markers, drop the marker lines"]
  C --> P["each segment: thread = stored thread of the answered message"]
  P --> U{"owner message of the turn<br/>that no segment answers?"}
  U -- "a segment is in its place" --> J["add it to that segment's answers"]
  U -- "none is" --> Q["pointer entry in its place: see = first segment"]
  P --> W[("append all entries in one write")]
  J --> W
  Q --> W
```

`compose_reply` (wsx-core) is the one writer, for the turn reply, a stand-in and the migration.

- Text before the first marker joins the first segment.
- A marker naming no owner or chat message is dropped and noted, as today.
- Markers with no words between them share the next words. In one place: one entry answers both. In two places: the entry goes to the last one's place, the others get pointers.
- No marker: one entry, in the place of the newest owner message of the turn.
- `> main` ends the part before it and places the words after it in the main chat: a `> task <n>` part has no other end. Stacked with a `> message <id>`, the message's place wins.
- A turn with no owner message: `> task <n>` places a segment; else the one task all its events name in `Short.task`; else the main chat. `#<n>` in the words places nothing.
- Events and recap ids of the turn join the first entry's `answers`. An owner's or a chat's message with no entry in its place gets a pointer there, also when the only entry is a `> task <n>` one; the agent is told (`compose_reply`'s note).
- Moving: `wsx chat move <id>... --to <thread key|main> --owner-said <id>` appends one `Moved { ids, to, said }` event. The log is never rewritten; the readers of the log apply it once (`chat_host::apply_moves`), so `ChatEntry::thread` stays the one owner of where an entry is. Ids, quotes and order stay; the later move wins. A target key names a root of the main chat: a root that is itself in a thread, or that is not in the log, is refused.
- `asks` is read per segment, so a question stays with the words that ask it. `usage` is on the last entry: it ends the turn.
- A push and Home's "last reply" skip pointers; an asking entry wins over the newest. A pointer is drawn with the chat's own quote line (`Answered in the main chat: <line>`), a link to entry `see`, and no words.

**Unanswered owner message: a pointer, not a refusal.** A refusal costs one more model call, cannot reach a stand-in whose call ended, can loop, and delays an answer already written.

## Read path

- One entry, one row (events and bookkeeping entries stay unshown). `row.thread = entry.thread`.
- A row's quote line is the first line of the referenced entry, the check item's text, or `Task.line`. The page looks up referents older than its window in one `read_around`.
- Still derived, from stored fields only: a root line for a root older than the window, task roots and open counts (`group_checks`), thread state, unread, ask marks (`thread::open_now`: each mark carries its drawn `kind`; a task's root its `task` and no `thread`, which a view lays over the task's line; `needs::AskKind::card` says where each kind of ask is drawn).
- A question closes when an owner message quotes it, when `Answered` names it, or by an unquoted owner message **in the same place** (the newest open one there). Likewise any owner message in a task's thread, not only one quoting its ask row, starts the lead's try at a stop over.
- Outside the chat (push link, Home, `needs`): the thread is `entry.thread`, else `reply-<id>`.

## Lead's turn text

Example, had 7302 quoted the entry it meant (here the second entry of 7301, id 7311):

```
Owner (message 7302, in thread task-617, replying to reply 7311 in thread task-617: "I found where it broke. Your instruction itself got through…"):
engineer this

Owner (message 7303, in the main chat):
방금 또 이상하네 쓰레드에 메새지가 막 섞인거같아
```

- Other quotes: `replying to To check c4: "<check>"`, `answering #617: <line>`.
- The quoted opening is the referenced entry's first words, up to 300 characters.
- One heading function serves the turn, a steer, held messages, open questions (`- 7312 (main chat): Should I go with B?`), the handover and the stand-in note.
- `Your last reply: 7310 (thread task-617), 7312 (main chat).`
- Instructions: a `> message <id>` line before each answer; in a turn of only events, `> task <n>` before words about one task; `> main` after a part, for the words that go back to the main chat. A line `> link task <n>` or `> link message <id>` under words about a thread they are not in stores `Reply::about`; it places nothing.

## Migration

A chat whose host still runs the old code at that time (one mid-turn at the deploy) is rewritten when the host leaves; until then new readers cannot read its old reply lines and show it without them. Nothing is lost.

`task/chat_migrate.rs` rewrites a chat's log files (rolled and current) once. It holds the only copy of today's text matcher; no reader calls it. It is deleted by a follow-up once every chat folder is rewritten (below).

- Who runs it: a chat host at start, for its folder and for folders with no host; `wsx web serve` at start, the same sweep. Under the folder's append lock, atomically; a file with no old line is left alone. Originals stay as `*.pre-places`, which nothing reads.
- **Places**: each entry gets the `thread` today's `place` + `group_checks` computes for its row, so nothing moves, except the 5 below. Old thread names that are no row key (`deep-refactor`) become none, as they show today.
- **Splits**: only a reply that spans places is cut, by today's matcher, then through the same unanswered rule. Others stay one entry; a quote line inside their text stays as plain markdown. A spanning reply with no matching line stays one entry and keeps its quote.
- A second run, after one that stopped between files, keeps the lines already rewritten. An unreadable To check list stops the run before anything is written.
- **Quiet**: an old lead reply quiet only by the length rule loses `quiet` and becomes a bubble; a quiet host post and a `-` reply keep it.
- **Quotes**: the leading quote line leaves the text. `quote` id kept; `check` becomes `Quote::Check`; a `#<n>:` line becomes `Quote::Task`. A leading `> ` line with no reference behind it stays: it is the owner's own text. A `To check <id> replied: ` or `failed: ` ahead of the words goes too, when `<id>` is the message's own `check`: an old Reply wrote it there (#633), and the turn text now says it from the item.

| Reference | After |
|---|---|
| message ids | unchanged |
| a split reply's id `N` (`quote`, `thread: reply-N`, `ThreadRead`) | the first entry, which keeps `N` |
| part key `reply-N-k` (`thread`, `ThreadRead`) | the new entry's `reply-<id>` |
| owner quote of `N` written from thread `reply-N-k` | that part's entry (the stored key names it) |
| `Answered { id: N }` on a split asking reply | the asking entry |
| a question of a split reply | one question stays one: the last entry that ends with `?`, else the last with words |
| a question the old rule closed and the new rule would leave open (a quote of a split reply, an unquoted message of another place) | an `answered` line after the message that closed it |
| a muted line that becomes a bubble in a thread that was read | a `thread_read` after it, so old threads do not turn unread |
| new entries (18 in this chat) | ids from `next_id`+1, written where the reply was; `state.next_id` raised |

Ids are then no longer rising along the log. The four `entry.id() <= id` stop tests in `chat.rs` and `chat_runner.rs` become "holds `id`". The project's search index is removed so it is rebuilt.

**The follow-up.** Every chat folder is rewritten when no log line holds an old reply's `to` or an item's verdict in the owner's words; this prints nothing:

```
grep -lE '"to":\[|"text":"To check c[0-9]+ (replied|failed): ' ~/.local/state/wsx/tasks/chats/*/log*.jsonl
```

It then deletes:

| File | What |
|---|---|
| `wsx-core/src/task/chat_migrate.rs`, `wsx-core/tests/chat_migrate.rs`, `pub mod chat_migrate` in `task/mod.rs` | the whole migration |
| `wsx/src/task/chat_runner.rs` `run`, `wsx-web/src/lib.rs` `serve` | their `chat_migrate::sweep` and `sweep_until_done` calls |
| `wsx-core/src/task/store.rs` `ChatDir::lock_log` (and its use in `append_all`) | the lock against a rewrite |
| `wsx-core/src/task/compose.rs` `assemble`, `chats.rs` `machine_chats`, `chat.rs` `named_task` | back to private (`pub(super)` only for the migration); `Segment`'s fields likewise |
| `wsx-core/src/memory/index.rs` `drop_digest` | only the migration calls it |
| `*.jsonl.pre-places` beside the logs | the originals, by hand once the owner is satisfied |

Not recoverable: an old Reply on a part stored only the reply's id and its first line. 7302 keeps pointing at 7301's first entry.

## Deleted

| File | Gone |
|---|---|
| `thread.rs` | `split_reply`; all inference in `place` (written, replies, events, `parts_of`, splits); `thread_of`/`of_reply` become a field read; `quoted_task` |
| `chat_host.rs` | `Reply.to`, `Message.check`, `Answers`, `answering`, `written_in`, `take_thread`, `quoted_id`, `split_quote`, `resolve_quote`, `inline_quotes`; `quote_of` becomes `first_line`, for display only |
| `checks.rs` | `> check` parsing and the quote text `item_reply` builds |
| `chat.rs` | quote-word, task-number and newest-anywhere matching in `walk_asks`; `RowKind::Quiet`, `first_sentence`, `Token` and the muted-line reply row |
| `chat_runner.rs` | `quoted()`; the length-guessed `quiet` (`quiet_reply`, and its repair in `ChatEntry::read`) |
| web | `threadReply`, `QuietReply`, `Tokens`; the project chat no longer uses `withQuote` or `Quote`'s find-by-words, which stay for session chats (their quote is words in the agent's input), as `quoteSplit` does for the task sheet |
| TUI | `thread_answers`, find-by-first-line, the muted reply row |

## Cases from the real log

Replies over several places, with today's parts and the result. `A→B` is entry A answering message B.

| Case | Today | After |
|---|---|---|
| kaos 277 (6832, 7318): "Done: wsx agents can now write to …", the outcome of the approval a4 | a reply to events of one line and 196 characters, so `quiet` by length and a muted line | the rewrite drops `quiet`: a bubble |
| 7240 / 7243 | 7243 cut by words: 7240's part is in task-617 | same three entries: 7239 main, 7240 task-617, 7241 main, stored |
| 7261 | task-617 (events about #617); the lead believed main | task-617, stored; the lead is told |
| 7298, 7299 | task-617, quoting 7261 | same |
| 7300 | main | same |
| 7301 | parts 1, 2 in task-617, part 3 in main; **its question marks task-617** | 7301→7298 task-617, new→7299 task-617, new→7300 main, **`asks` on the last** |
| 7302 | task-617, quote line of part 1 | quote 7301 (part 1; part 2 was not recorded) |
| 7303 | main | same |
| 7306 | 7302 task-617, 7303 main | 7306→7302, new→7303 |
| 7249 | thread `reply-7243-2`, quote line of part 1 | thread and quote: the third entry of 7243 |

The other cross-place replies (14 in all, with 7243, 7301, 7306): 6304, 7065, 7199, 7225, 7238, 7256 are cut as today, one entry per part.

The 5 with no marker for one message move: today the whole reply sits in the main chat.

| Reply | Entry goes to | Pointer in |
|---|---|---|
| 5090 | 5087's To check thread | 5086's |
| 5882 | 5879's To check thread | 5878's |
| 6546 | main (6545) | task-593 |
| 6738 (asks) | 6733's To check thread | 6730's |
| 6916 | task-612 (6914) | main (6913) |

(A To check thread is its task's thread; two items of one task are one place, and then there is no pointer.)

## Choices (approved by the lead)

1. **One entry per answered message, not per place.** 7301 answers 7298 and 7299 in the same thread. One entry per place would merge them, and a Reply on it could not say which it meant, which is what happened at 7302.
2. **`Quote::Task` stores the row's line** (see Entry types).
3. **Behavior change: a thread's composer quotes nothing.** The `thread` field keeps the message there. So typing in a task's thread no longer closes its newest To check item without a word on screen: Reply on the item, or `p`/`f`, does.
4. **Behavior change: an unquoted message answers only a question in its own place**, not the newest one anywhere.
5. **A reply to events is placed by `Short.task` or `> task <n>`**, no longer by `#<n>` in a check-in's or routine's words (up to 22 old replies relied on it; migration keeps their place).

## Replay of this chat's log

The log up to 7306, drawn by the old code and by the new code after the rewrite (3872 message and reply rows before, 3875 after).

| Replies | Change |
|---|---|
| 5090, 5882, 6738, 6916 | move from the main chat to #480's, #533's, #605's and #612's thread (the one message they marked) |
| 6546, 6738, 6916 | a pointer in #593's thread, #597's thread and the main chat |
| 7301 | words stay where they were; "Should I go with B?" belongs to its main-chat entry, not to #617's thread |
| 7243 | no move: 7240's part was already in #617's thread; its three parts are now entries |
| 6304, 7065, 7199, 7225, 7238, 7256, 7306 | no move, parts are now entries |

502 muted lines become bubbles. 27 rows lose a thread name that was no row (`deep-refactor`) and already showed in the main chat. No question is open before or after. Threads listed: 193 before, 198 after.

## Proof

- wsx-core: the 7240/7243 and 7298-7303 shapes land from stored fields; an old log migrates to the same places; 7301's question is in main; ids and keys map as above.
- `crates/wsx/tests`, fake lead: an unmarked cross-place message gets a pointer; the turn text names thread and quoted entry.
- Web and TUI: a Reply on the second entry stores its id and shows its first line.
- Replay of this chat's log: every reply whose place changes, listed (expected: the 5 above and 7301's question).
- 390 px captures of the task-617 thread and the main chat, before and after.
