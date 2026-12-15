# A running deploy (task 617, moved by wsx 7594, 7622, 7647)

_The pictures this page showed are not kept in git: they are in the thread of the task that added them (`git log -- docs/design/deploy-running` names it)._

While `wsx project deploy` or `release` runs, the open chat shows `> deploying 7f1d963c · 7m`
(`releasing ...` for a release), the prompt `>` in the accent and the words muted. On the web it is
one quiet line just over the text box (owner wsx 7647): the `>` pulses, never under reduced motion;
the words and minutes are muted at label size, the commit in the terminal font; its two hairlines
are as wide as the composer card's, with the card's side margins. In the TUI it is the same row over
the message line, with no rules (it stood on the bottom key bar, at the right before the version,
by owner wsx 7675, until the TUI followed the web: `docs/design/tui-parity/README.md` item 5). The top bar keeps only the
lead's state (`typing`, `stopped`, `paused until`).

The line is gone when the run ends, and the project's main chat gets one note, muted, with its mark
in color and the time: `✓ #640 live` (the tasks it put live), else `✓ deployed 7f1d963c`, or
`✗ deploy failed`. The mark is the accent on the web and the success color in the TUI; the cross is
the danger color.

The step (`tests`, `install`) is left out: wsx runs any project's command, and the step lines this
repository prints have already changed their format once (`== deploy step:` to `== live step:`).

| | running | keyboard open | live | failed |
|---|---|---|---|---|
| web, 390 px, dark | web-running-dark-390.png | web-running-keyboard-390.png | web-live-dark-390.png | web-failed-dark-390.png |
| web, 390 px, light | web-running-light-390.png | | web-live-light-390.png | web-failed-light-390.png |
| TUI, 80 columns | tui-running-80.png | | tui-live-80.png | tui-failed-80.png |

`python3 -B docs/design/deploy-running/capture.py` takes these again, with a real deploy on the
real build, and fails when the top bar names the deploy, when the web line is not over the composer, when
its rules, width or prompt colour are off, when the TUI's deploy is not the one row over the message line (or is on the key bar), when the prompt pulses under
reduced motion (or not otherwise), or when an end is not one new note with its mark; it runs the
design lint on each web picture. The `live` and `failed` notes are staged log entries: no task
lands in this fixture, and a real failure wakes the lead, whose agent cannot start inside a task's
boundary (a real failed run is in `crates/wsx/tests/task_deploy_records.rs`).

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
