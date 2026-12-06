# TUI chat mode: Home, For you, a chat

Built (task 596); the contract is docs/tasks.md "TUI". The mode is the command: `wsx` is the
workspace (session mode, no lead screens); `wsx chat` with no subcommand is chat mode, as
`wsx web` opens the web client. Every `wsx chat <subcommand>` stays the CLI; an agent's bare
`wsx chat` is refused like a bare `wsx`.

| | 80 columns | 160 columns |
|---|---|---|
| Home: the open chats of every project, two lines a row | ![](home-80.png) | ![](home-160.png) |
| For you: what waits, a band per chat | ![](for-you-80.png) | ![](for-you-160.png) |
| A chat (Enter on a row); from 130 columns the project's chat rail | ![](chat-80.png) | ![](chat-160.png) |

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
