# Showing a deploy that runs (task 617): pick A or B

Mockups: the running line is drawn onto screens of this build (a fixture project with one landed task
the last deploy does not have). No product code changed. "tests" and "7 min" are made up.

| | Shows the running deploy in | You see it |
|---|---|---|
| **A** | the places that speak of deploys: the Overview (web, TUI `o`) and a landed task's sheet | after opening one of them |
| **B** (recommended) | A, and one line under the chat's top bar (web) or header (TUI) while it runs | on opening the chat |

B is recommended: the goal is to see that a deploy runs without looking for it, and the line is
there only while one runs. The terminal shows no deploy state at all today, so both add it there.

## The chat

| | today | A | B |
|---|---|---|---|
| web, 390 px | ![](today-chat-390.png) | as today | ![](b-chat-390.png) |
| TUI, 80 columns | ![](today-chat-80.png) | as today | ![](b-chat-80.png) |

## The Overview and the landed task (A and B alike)

| | today | with a deploy running |
|---|---|---|
| web Overview | ![](today-overview-390.png) | ![](a-overview-390.png) |
| web landed task | ![](today-task-390.png) | ![](a-task-390.png) |
| TUI Overview (`o`) | ![](today-overview-80.png) | ![](a-overview-80.png) |

- A release reads "Releasing ...".
- A landed task shows the line only when the running commit holds its commit; else "Landed, not
  deployed yet" stays.
- When the run ends the line goes: "Live", or the failure as today.

## Lifecycle of the running record

```mermaid
stateDiagram-v2
    [*] --> running: commit checked out under deploy.lock, deploying.json written
    running --> running: a new "== deploy step" line, step rewritten
    running --> none: the run ends, any exit, file removed, deploys.jsonl appended
    running --> none: its pid is gone (a crash), readers show nothing
    none --> [*]
```

`deploying.json` is one file per project, `{kind, commit, pid, since_unix_ms, step?}`, in the
project's task folder; `deploy_status` gives it as `running` (`null` when none).

## The step: kept

wsxd writes the run's `stdout.log` as the output arrives (live up to about 7.9 MiB; wsx's own
deploy log is about 31 KB), and the deploy process already polls that folder every 200 ms. It reads
the newest `== deploy step: <name> (<time>)` line and rewrites the record when the name changes, so
every reader reads one small file. A command that prints no such line has no step.
`scripts/deploy-web-live.sh` names its long gate step `tests`.

## Build and proof

- `crates/wsx/tests/task_deploy_records.rs`: a deploy held open reads as running with its step; a
  finished one and a killed one read as not running.
- Captures of the built screens, 390 px and 80 columns.
- Also: remove the dead trial code in `task.js` and `tasks.js` (the *End trial* and *Pass and land*
  buttons too: `view::owner_actions` sends neither action).
