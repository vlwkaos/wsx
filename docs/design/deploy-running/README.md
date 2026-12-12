# A running deploy (task 617, moved by wsx 7594 and 7622)

While `wsx project deploy` or `release` runs, the open chat shows `> deploying 7f1d963c · 7m`
(`releasing ...` for a release) just over the text box, on the web and in the TUI: the terminal's
prompt symbol and the words between two hairlines (rules in the TUI), no side borders. The top bar
keeps only the lead's state (`typing`, `stopped`, `paused until`). The line is gone when the run
ends, and the project's main chat gets one note: `#640 live`, `deploy done` or `deploy failed`.
The design choice is in `docs/design/deploy-indicator/README.md` (option A).

The step (`tests`, `install`) is left out: wsx runs any project's command, and the step lines this
repository prints have already changed their format once (`== deploy step:` to `== live step:`).

| | before | while a deploy runs | keyboard open | ended |
|---|---|---|---|---|
| web, 390 px | ![](built/chat-before-390.png) | ![](built/chat-during-390.png) | ![](built/chat-during-keyboard-390.png) | ![](built/chat-after-390.png) |
| TUI, 80 columns | ![](built/tui-before-80.png) | ![](built/tui-during-80.png) | | ![](built/tui-after-80.png) |

`python3 -B docs/design/deploy-running/capture.py` takes these again, with a real deploy, and fails
when the top bar names the deploy, when the line is not over the composer or the message line, or
when the end is not a new note.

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
