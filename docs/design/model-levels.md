# Model levels: who may continue a conversation, who works beside it

Status: proposal, waiting for the owner. Nothing built.

The owner's words (wsx chat): "keeping current chat intact to protect from sabotage by lower
intelligence"; "work and context continuation done at certain intelligence level gates which model
can continue or fork (or recall and start new alongside without hurting)"; "if a project started with
higher intelligence, any work done by lower are pending and under review by the higher one until it is
available"; "a sub chat like Claude's btw, with a different model for a different purpose, maybe read-only".

## What exists

| piece | where |
|---|---|
| Agents with a model and a `may` list that cuts every role | `[[agents]]`, `task::policy::Policy::of` |
| A chat runs on a chosen agent | New chat's *Agent* field |
| A limit stand-in answers in a fresh call, no tools, its reply `provisional`; the chat's own agent corrects it later | `chat_runner.rs` stand-in, docs/tasks.md "Agents" |
| Threads: a view over the chat log, opened by a reply or a question | #589, docs/design/task-threads.md |

## Missing

1. Nothing records the level a conversation started on, so a chat's agent can be switched to a
   weaker one that then resumes the conversation.
2. A weaker model can answer during a limit, but cannot **work** (tools, tasks) beside the chat.
3. No side conversation on another model.

## Proposal

One number, one rule, one new kind of thread; nothing else new.

- **Level.** Each `[[agents]]` entry gets `level` (a setting; the owner or a lead changes it). The
  built-in `local-model` is the lowest.
- **A chat's level.** Stored in `chat.json` when its conversation starts: the level of its agent.
  Owner: `wsx_core::task::chats`.
- **Continue rule** (owner: `task::policy`): an agent resumes a chat's conversation only when its
  level is at least the chat's. Otherwise it gets a fork.
- **Fork.** A thread (#589) that carries its own agent and its own conversation. It starts from the
  stand-in's recall pack (notes, last exchanges, ledger), never from the main transcript, so it
  cannot change what the main model remembers. Two ways in:
  - the owner opens one on a message ("side chat", like `/btw`), picking the agent;
  - a limit: today's stand-in becomes a fork with the tools of its `may`.
- **Pending.** Whatever a fork below the chat's level changes waits for review:

| a fork's change | pending as | accept | reject |
|---|---|---|---|
| reply | `provisional` (exists) | the chat's agent leaves it | it corrects it (exists) |
| task it opens | held, reason "pending review" | unhold | close `--discard` |
| memory record | status `pending` | `active` | dropped |
| files in the main checkout | not allowed: a fork works only through tasks | | |

  When the chat's own agent is back, its next turn gets one event: "Review: n replies, m tasks, k
  records from fork <name>". A fork at or above the chat's level is not pending.
- **Read-only side chat.** A fork whose `may` is `read, answer, recall` changes nothing, so
  nothing in it is pending.

```mermaid
stateDiagram-v2
  main: chat at level L
  fork: fork thread (agent below L)
  pending: fork's changes pending
  main --> fork: owner opens a side chat, or a limit
  fork --> pending: opens a task, writes a record
  pending --> main: L agent back, reviews (accept or reject)
  fork --> closed: owner closes it or it goes quiet
```

## Proof

- Integration tests: a lower agent never resumes a higher chat's session (the host starts a fork);
  a fork's `task new` makes a held task with reason "pending review"; the chat's next turn gets the
  review event; accept unholds it, reject discards it.
- Before building forks with tools: replay the stand-in replies in the chat logs and count how many
  the chat's agent corrected. If most were corrected, forks get read-only by default.

## Owner's choices

1. Level as a number per agent (recommended) or one ordered list of agents.
2. A side chat's default rights: read-only (recommended), or the agent's full `may`.
3. Forks go in the threads design (#589) as "a thread may run its own agent" (recommended), not as a
   new kind of chat, since you removed sub-chats for flat chats.
