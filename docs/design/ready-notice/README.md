# Ready notice: say what to do, what to check and what lands

Task 613. Nothing is built; this is for the owner to agree to or change. **Pick: A.**

| Today | A (pick) |
|---|---|
| <img src="today/chat-390.png" width="300" alt="today: both rows say land it, or say what to change"> | <img src="mock/chat-a-390.png" width="300" alt="A: open, check 2 things, then Land"> |

`#1` has 2 To check items, `#2` has none. Pictures of today are main at d5edadeb; `capture.py` stages the two tasks (their titles and items are made up). Mockups are those same screens with the words rewritten, so they show words and order, not final spacing.

## Today

One ready task reads four ways:

| Screen | Web | TUI |
|---|---|---|
| Chat row | `#1: land it, or say what to change` ([390](today/chat-390.png), [1280](today/chat-1280.png)) | the same ([100](today/tui-chat-100.png)) |
| For you | `land it, or say what to change` + title ([390](today/foryou-390.png), [1280](today/foryou-1280.png)) | `#1 <title>`, no verb ([100](today/tui-foryou-100.png)) |
| Home | `#1 Ready, waiting for you to land it` ([390](today/home-390.png), [1280](today/home-1280.png)) | `#1 <title>`, no verb ([100](today/tui-home-100.png)) |
| Thread | summary, pictures, Land: `#1` ([top](today/thread-1-390.png), [end](today/thread-1-end-390.png), [1280](today/thread-1-1280.png)), `#2` ([390](today/thread-2-390.png), [1280](today/thread-2-1280.png)) | summary, items: `#1` ([100](today/tui-thread-1-100.png)), `#2` ([100](today/tui-thread-2-100.png)) |
| Task page | `Ready, waiting for you to land it`, Land ([390](today/task-1-390.png), [1280](today/task-1-1280.png)) | `L` lands |

Also found, and why opening the task does not feel like the flow:

- Web thread of `#1` opens on the To check items; the ask and **Land are under them** ([top](today/thread-1-390.png), [end](today/thread-1-end-390.png)). The host adds the items just before the task turns ready, and the chat sorts by time.
- The same pictures are in that thread twice: on each item and again in the ask (`needs.rs` `pictures`).
- The **TUI thread has no Land key**; `L` is only on the task page.
- On a later visit Home's line is `To check: <last item>`, over the Ready words ([390](today/home-later-390.png); `wsx-web/src/tasks.rs` `news`).
- Home's For you row calls two ready tasks `2 approvals` (`trays.js`).
- A ready task that changed nothing still says `land it` in the row, while its status says close it (read in `needs.rs` and `status.rs`; not captured).

## Options

| | Row of `#1` | Row of `#2` | At 390 px |
|---|---|---|---|
| **A** | `open, check 2 things, then Land` / `First: <item>` / `Asks you · 2 commits, 3 files · <title>` | `open and Land, nothing to check` / `The checks passed` | [3 lines](mock/chat-a-390.png), [1280](mock/chat-a-1280.png) |
| B | `lands 3 files: check 2 things in its thread` / `First: <item>` / title | `lands 1 file: nothing to check` | [picture](mock/chat-b-390.png), [1280](mock/chat-b-1280.png) |
| C | one sentence with title, counts, first item and "Land in the thread" | the same | [4 bold lines](mock/chat-c-390.png), [1280](mock/chat-c-1280.png) |

A: the first words are what to do, and `open` says tapping the row is the way. B leads with the file count, which decides nothing. C leaves nothing out, but is four bold lines to read.

## A on every screen

| Screen | Words | Web | TUI |
|---|---|---|---|
| Chat row | do / check / `Asks you · lands · title` | [390](mock/chat-a-390.png) | [100](mock/tui-chat-a-100.png) |
| For you | do / `lands · title` / check (TUI: do · title) | [390](mock/foryou-a-390.png), [1280](mock/foryou-a-1280.png) | [100](mock/tui-foryou-a-100.png) |
| Home | the row's first line; For you row says `2 to land` | [390](mock/home-a-390.png), [1280](mock/home-a-1280.png) | [100](mock/tui-home-a-100.png) |
| Thread | **ask first**: `Check the 2 things below, then Land.` / `Lands 2 commits, 3 files on main.` / summary / Land. No second copy of the pictures. TUI gets `L` | `#1` [390](mock/thread-1-a-390.png), [1280](mock/thread-1-a-1280.png); `#2` [390](mock/thread-2-a-390.png), [1280](mock/thread-2-a-1280.png) | `#1` [100](mock/tui-thread-1-a-100.png), `#2` [100](mock/tui-thread-2-a-100.png) |
| Task page | `Ready: check 2 things, then Land` | [390](mock/task-1-a-390.png), [1280](mock/task-1-a-1280.png) | the same status |

Every kind of ready task:

| Ready task | Do | Check |
|---|---|---|
| open items | `open, check <n> things, then Land` | `First: <item>` (1 item: the item) |
| no items | `open and Land, nothing to check` | `The checks passed`, or `No checks ran` |
| all items passed | `open and Land` | `All <n> checked` |
| the review did not pass | `open: the review did not pass` | its first finding |
| the land stopped | `open: the land stopped` | the reason |
| held, or on a live trial | `open, try it, then Pass or Fail` | the hold's words |
| changed nothing | `open and close it, it changed nothing` | none |

A lead's own question about the task, and a result that ends with a question, keep their words as today.

## Build (step 2)

One owner: `status.rs`, a function that gives `{ what, check, lands }` of a ready task. `needs.rs` puts them on `TaskNeed`; web and TUI only draw them.

```mermaid
stateDiagram-v2
    [*] --> Checking
    Checking --> Ready: checks pass, items collected
    Ready --> Ready: item passed (words re-read: n goes down)
    Ready --> Landed: Land
    Ready --> Working: owner says what to change
    Landed --> [*]
```

- Words are derived at each read (`needs::task_needs`, `Attention::read`), nothing stores them. They go when the task leaves Ready.
- One new stored fact: the commit count of the revision on `TaskRecord` (files are `paths_total` already).
- `needs.rs`: no pictures in the ask while the task has open items. `thread.rs` / `bubbles.js`: the ask before the items. `tasks.rs`: an item of a task in `needs` is not Home's unread line. TUI thread: `L`, the task page's own action and confirm.
- Verified by: unit tests of the words for a ready task with 2 items and with none (also changed nothing), and `capture.py` run again with the mockup pass removed. No scenario assert: no core contract changes.

## Pictures again

```bash
cargo build -p wsx -p wsx-daemon && python3 -B docs/design/ready-notice/capture.py
```
