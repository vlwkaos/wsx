# TUI chat mode: Home, For you, a chat

*The pictures this design shows (mockups, built screens, capture scripts) were removed in 0.44; `git show v0.43.0:<path>` has them.*

Built (task 596); the contract is docs/tasks.md "TUI". The mode is the command: `wsx` is the
workspace (session mode, no lead screens); `wsx chat` with no subcommand is chat mode, as
`wsx web` opens the web client. Every `wsx chat <subcommand>` stays the CLI; an agent's bare
`wsx chat` is refused like a bare `wsx`.

## Keys

```mermaid
flowchart LR
    H[Home] -- Tab --> F[For you]
    F -- Tab or Esc --> H
    H -- Enter --> C[Chat]
    F -- Enter, at the item --> C
    C -- Esc --> H
    C -- t --> T[the chat's tasks]
    T -- Enter --> D[Task beside the chat]
    D -- Esc --> C
```

| Where | Key | Does |
|---|---|---|
| Home, For you | `j` `k`, `Enter`, `Tab` | move; open the chat; the other screen |
| Home | `n` `d` `x` | new chat in the row's project; close the chat (`y`); dismiss the row |
| Home, For you | `u` | usage of every project (`u` cost or tokens, `a` agent) |
| Home | `Esc`, `q` | quit |
| Chat | `Esc` | back to the screen it was opened from |
| Chat | `t` | the chat's open tasks; `Enter` shows one beside the chat |
| Chat | the rest | as before: `i` `/` `o` `m` `S` `^g` `[` `]` `y` `n` `r` `d` |

`capture.py` builds the fixture (two projects, four chats, two open questions) under
`.work/tui-home` and writes the images from the real TUI in a private PTY:
`cargo build -p wsx -p wsx-daemon && python3 -B docs/design/tui-home/capture.py`.
