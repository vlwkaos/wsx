# Ready notice: say what to do, what to check and what lands

Task 613, built. The words and their rules are in [docs/tasks.md](../../tasks.md) "Ready"; they are made once (`status::ready_ask`) and the web and the TUI only draw them.

| Before | Built |
|---|---|
| <img src="today/chat-390.png" width="300" alt="before: both rows say land it, or say what to change"> | <img src="built/chat-390.png" width="300" alt="built: each row says what to do, what to check and what lands"> |

`#1` has 2 To check items, `#2` has none, `#3` changed nothing. The titles and items are made up (`capture.py`).

| Screen | Before | Built |
|---|---|---|
| Chat row | [web](today/chat-390.png), [TUI](today/tui-chat-100.png) | [web](built/chat-390.png), [1280](built/chat-1280.png), [TUI](built/tui-chat-100.png) |
| For you | [web](today/foryou-390.png), [TUI](today/tui-foryou-100.png) | [web](built/foryou-390.png), [1280](built/foryou-1280.png), [TUI](built/tui-foryou-100.png) |
| Home | [web](today/home-390.png), [TUI](today/tui-home-100.png) | [web](built/home-390.png), [1280](built/home-1280.png), [TUI](built/tui-home-100.png) |
| Thread of `#1` | [web](today/thread-1-390.png), [TUI](today/tui-thread-1-100.png) | [web](built/thread-1-390.png), [1280](built/thread-1-1280.png), [TUI](built/tui-thread-1-100.png), [after `L`](built/tui-thread-1-L-100.png) |
| Thread of `#2` | [web](today/thread-2-390.png), [TUI](today/tui-thread-2-100.png) | [web](built/thread-2-390.png), [1280](built/thread-2-1280.png), [TUI](built/tui-thread-2-100.png) |
| Thread of `#3` | | [web](built/thread-3-390.png), [1280](built/thread-3-1280.png), [TUI](built/tui-thread-3-100.png), [after `L`](built/tui-thread-3-L-100.png) |
| Task page | [web](today/task-1-390.png) | [web](built/task-1-390.png), [1280](built/task-1-1280.png) |

Where the build differs from the mockups the owner left to the lead:

- A held task reads `open, try it, then Land`, not `then Pass or Fail`: trials are gone (966fe860), so it has no Pass or Fail button.
- A task that changed nothing has a **Close** button (web) and `L` closes it (TUI): its words say close it, and Land cannot end it in a `land: pr` project.

## Pictures again

```bash
cargo build -p wsx -p wsx-daemon && python3 -B docs/design/ready-notice/capture.py
```

The run also asserts what the screens say and do: the same words in the chat, For you and Home, the button seen without a scroll, the TUI's footer keys and the question `L` asks, and the Land and Close that end a task.
