# Looks: showing how something looks is a plain message

The owner (wsx 7677, 7679): the To check model's timing drifts from the work, and a later Pass
does not say which context it lands in. So a look is a normal message in the task's thread, the
pictures inline, in free words that fit the moment: "it will change like this", "I'll change it
like this", or, once built, "it's changed; it should look like this now, check it". Memory rule
`look-is-a-plain-message`. Contract: [tasks.md](../../tasks.md) "Looks".

## Model

| Part | Before | Now |
|---|---|---|
| Worker result | `human_verify[{check, where, captures, poster, pass_if}]` | `look {say, pictures[]}` |
| Store | `checks.jsonl` items with a state, withdraw on a new revision, carry on a rebase | one events message of the chat that owns the task, `Short::look` (task, words, kept picture names) |
| Pictures | `captures/r<rev>-<n>-<k>` per item, a poster | `captures/l<unix_ms>-<k>`, no poster |
| Your turn | open items | the newest message of the task's thread is a look and the owner has not written there since (`thread::waiting_looks`); ends on the owner's words, the land or close, or a newer look |
| Answer | Pass, Skip, Fail, Reply | words; the lead acts on them |
| Gates | open items hold a release and a public deploy | none |

## Gone

`task/checks.rs`, `HumanVerify`, `AskKind::Check`, the `check` and `to_check` counts,
`thread::group_checks`, `wsx project check pass|skip|fail`, `--checks-waived`, the worker's
"prove it" retry (`SettleTo::Verify`), the web's `checks.js`, the To check card and the check
routes, the TUI's check items and `p f r x`. Nothing reads an old `checks.jsonl`; an old log keeps
its To check lines as text and a quote of an old item as `To check c1`.

## Verification

`crates/wsx-core/tests/task_look.rs` (model): a result with pictures is one message of `#<n>` in
its thread; your turn from the newest look and its ends; a task that landed asks nothing; a
`checks.jsonl` left in the folder changes nothing; only an image or video inside the copy is kept.

Dump of the real `wsx` chat's log (a copy, 4 616 rows before) with `examples/chat_threads`, the
old build with the project's `checks.jsonl`, the new build with none:

| | before | after |
|---|---|---|
| messages, notes, talk rows | 3 924, 37, 411 | 3 924, 37, 411 |
| task threads with replies | 241 | 241 |
| task roots | 244 (3 made only for open items) | 241 |
| roots saying "N to check" or "all checked" | 56 | 0 |
| roots in your turn from open items | 9 | 0 |
