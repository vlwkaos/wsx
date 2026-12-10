# A running deploy (task 617)

While `wsx project deploy` or `release` runs, the open chat's second header line says
`deploying 7f1d963c · 7m` (`releasing ...` for a release), on the web and in the TUI. It takes the
place of the model on the web and the empty status line in the TUI, so nothing under it moves. On a
phone it takes the line without the lead's name. The owner chose this line only; the Overview
screens were removed with it.

The step (`tests`, `install`) is left out: wsx runs any project's command, and the step lines this
repository prints have already changed their format once (`== deploy step:` to `== live step:`).

| | before | while a deploy runs |
|---|---|---|
| web, 390 px | ![](built/chat-before-390.png) | ![](built/chat-during-390.png) |
| TUI, 80 columns | ![](built/tui-before-80.png) | ![](built/tui-during-80.png) |

`python3 -B docs/design/deploy-running/capture.py` takes these again and fails when the header or
the conversation moves (web: header height and the log's top; TUI: the first message's row).

## Lifecycle of the running record

```mermaid
stateDiagram-v2
    [*] --> running: commit checked out under deploy.lock, deploying.json written
    running --> none: the run ends, any exit, file removed
    running --> none: its process is gone (a crash), readers show nothing
    none --> [*]
```

## Other screens that may be unused: your pick

Removed: the Overview (web sheet, TUI `o`, `overview.md`) as you asked, and the trial buttons (*End
trial*, *Pass and land*), which no server code sends any more.

The rest stay. Nothing records which screens are opened (the web server keeps no access log, the TUI
no counts), so the evidence is not clear for any of them.

| Screen | Reached by | The same thing elsewhere |
|---|---|---|
| web *Media* | chat `⋯` | captures show in the chat and the task sheet |
| web *Usage* sheet | chat `⋯` | *Settings > Usage* |
| web *Panels* sheet | header icon | the *Machine* tab draws the same panel cards for the machine's panels |
| web *Machine* tab | tab bar | none |
| web *Files* | chat `⋯` | file links in messages open the file |
| TUI `t` tasks of the chat | key | `T` threads has a row per task that has one |
| TUI `m` media list | key | web *Media* |
| TUI `u` usage | Home key | web *Settings > Usage* |

Task 629 later removed the web *Usage* sheet and the chat `⋯` *Files* entry, on the owner's word.
