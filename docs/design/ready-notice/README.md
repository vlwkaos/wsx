# Ready notice: say what to do, what to check and what lands

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/ready-notice` names it)._

Task 613, built. The words and their rules are in [docs/tasks.md](../../tasks.md) "Ready"; they are made once (`status::ready_ask`) and the web and the TUI only draw them.

| Before | Built |
|---|---|
| <img src="today/chat-390.png" width="300" alt="before: both rows say land it, or say what to change"> | <img src="built/chat-390.png" width="300" alt="built: each row says what to do, what to check and what lands"> |

`#1` has 2 To check items, `#2` has none, `#3` changed nothing. The titles and items are made up (`capture.py`).

| Screen | Before | Built |
|---|---|---|
| Chat row | web, TUI | web, 1280, TUI |
| For you | web, TUI | web, 1280, TUI |
| Home | web, TUI | web, 1280, TUI |
| Thread of `#1` | web, TUI | web, 1280, TUI, after `L` |
| Thread of `#2` | web, TUI | web, 1280, TUI |
| Thread of `#3` | | web, 1280, TUI, after `L` |
| Task page | web | web, 1280 |

Where the build differs from the mockups the owner left to the lead:

- A held task reads `open, try it, then Land`, not `then Pass or Fail`: trials are gone (966fe860), so it has no Pass or Fail button.
- A task that changed nothing has a **Close** button (web) and `L` closes it (TUI): its words say close it, and Land cannot end it in a `land: pr` project.

## Pictures again

```bash
cargo build -p wsx -p wsx-daemon && python3 -B docs/design/ready-notice/capture.py
```

The run also asserts what the screens say and do: the same words in the chat, For you and Home, the button seen without a scroll, the TUI's footer keys and the question `L` asks, and the Land and Close that end a task.
