# wsx

[![CI](https://github.com/vlwkaos/wsx/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/vlwkaos/wsx/actions/workflows/ci.yml)

Project-first terminal workspace manager for Git worktrees, with a lead agent that runs coding tasks for you.

![wsx Workspace with a running agent and terminal preview](docs/screenshots/01-workspace-overview.webp)

## Features

- **Project → Worktree → Session → Pane** in a keyboard-first TUI
- Persistent sessions: the `wsxd` daemon owns PTYs and terminal state, so sessions survive client and SSH disconnects
- Ghostty-based terminal with splits, mouse, selection and clipboard
- Agent states, native resume, routines and a [lead](#lead-flow) per project
- Optional hosted web client: chat, files, push notifications ([docs](docs/web-client.md))
- Executable [plugins](docs/plugins.md); macOS and Linux

## Lead flow

```mermaid
flowchart LR
  O[You] -->|say| L[Lead]
  L -->|wsx task new| W[Worker: plan, build, review]
  W -->|checks pass| R[Review job]
  R -->|land| D[Default branch]
  D -->|deploy if set| S[Site]
  L -.->|Needs you, looks| O
```

Each project has a **lead**: the agent of its main chat. You tell the lead what you want; it does the rest.

1. Talk to the lead: `wsx chat` (the TUI's chat mode: Home, a chat; `wsx` itself is the workspace), the web chat, or `wsx chat say "<request>"`.
2. The lead turns the request into **tasks**. A task is a worker on branch `wsx/t<n>` in its own working copy. A full task runs as separate turns (plan, build, review); `--size small` runs one build turn.
3. The host runs the project's checks after each turn. A failure goes back to the worker.
4. A review job reviews the diff and **lands** it on the default branch. A deploy follows where `tasks.deploy.auto` is set.
5. You decide two things only. **Needs you** holds what spends or ships: push, deploy, release, discard, project add. A **look** is a message from a task with pictures of how something looks or will look: you answer it in words, and it holds nothing.

More work at once: `wsx chat new <name> --goal <file>` opens a **chat** with its own goal and log for one area; the project's tasks, files and memory stay shared. The lead can also run tasks in another registered project. Routines (cron or event) wake the lead; `wsx memory` keeps what it learns.

The commands follow the same model: `wsx chat` talks and decides, `wsx task` handles one task, `wsx project` handles the repository (add, push, deploy, check, routine).

Details: [tasks](docs/tasks.md), [agent exchanges](docs/agent-orchestration.md), [memory](docs/memory.md).

## Product tour

| Workflow | Guide |
|---|---|
| **Iterate attention**<br>`a/A` visits active sessions. `n/N` visits sessions that need attention, and projects with a need (`!` waiting for you, `✓` to check). | ![Blocked Codex session selected by attention iteration](docs/screenshots/02-attention-iteration.webp) |
| **Group work**<br>Persistent groups filter projects. Inactive projects remain visible as stale. | ![A group filtered to a stale project](docs/screenshots/03-groups-and-stale.webp) |
| **Use split terminals**<br>Terminal mode shows pane state and foreground jobs. Worktree previews show each session's detected ports. | ![Terminal mode with a split server session](docs/screenshots/04-terminal-and-panes.webp) |
| **Schedule routines**<br>Select an agent template, then edit its visible argv, schedule, and prompt. | ![Pi routine editor](docs/screenshots/05-routine-editor.webp) |
| **Configure wsx**<br>Typed settings cover workspace, view, terminal, runtime, and agent integrations. | ![Global settings](docs/screenshots/06-global-settings.webp) |

## Install

Release archives and the Homebrew formula install adjacent `wsx` and `wsxd` executables.

To build, you need Rust 1.96.1 and Zig 0.15.2. Tests use `cargo-nextest` 0.9.143.

```bash
cargo install cargo-nextest --version 0.9.143 --locked
git clone https://github.com/vlwkaos/wsx.git
cd wsx
cargo +1.96.1 build --workspace --locked
cargo xtask run      # or `cargo xtask build` for a bundle in target/wsx-dev/
```

Set up agent hooks with `wsx agent install claude` (or `pi`). See [integrations](docs/agent-reporting.md#integrations).

## Keys

| Context | Keys |
|---|---|
| Workspace | `j/k` move, `h/l` fold, `Enter` select, `m` reorder, `[`/`]` project, `i/I` idle, `a/A` active, `n/N` attention (sessions and projects with a need) |
| Project | `p` add, `d` unregister (`H` also halts), `w` worktree, `u` routine, `e` config, `g` group, `v` panels, `M` this Mac's panels, `t` tasks |
| Tasks | `m` lead chat, `S` shell, `a` agent, `u` usage; in a task's detail `L` land, `a` answer, `H` take over or hand back; in the chat `i` write, `/` find, `PgUp/PgDn` page, `g/G` oldest or newest, `?` keys |
| Worktree | `s` session, `r` alias, `d` delete |
| Session or pane | `Enter` terminal, `x` acknowledge or mute, `C` interrupt, `\|` split right, `-` split down |
| Routine | `Enter` run history, `r` run now, `Space` on or off, `e` edit, `d` delete |
| Groups and profiles | `T` manage, `{`/`}` switch, `P` next profile |
| Global | `/` search, `,` settings, `R` refresh, `?` help (scrolls), `q` quit TUI, `Q` stop wsxd and quit |

In a terminal, the prefix is `Ctrl+A`. Prefix then `h/l` moves between the project's sessions. More keys: [terminal context](docs/terminal-context.md). The `?` help lists the rest.

## CLI

```text
wsx status | worktree | session | group | routine | memory | plugin | daemon
wsx agent install|context|start|request|wait|...     # docs/agent-orchestration.md
wsx chat                                              # chat mode: Home, a chat
wsx chat say|read|new|approve|...                     # docs/tasks.md
wsx task new|list|show|land|stop|...
wsx project add|push|deploy|check|routine|...
wsx web serve|pair|devices                            # docs/web-client.md
```

All commands and their details: [CLI and runtime](docs/cli.md). Settings, profiles and `wsx.config.yml`: [configuration](docs/configuration.md).

## Development

```bash
cargo check --workspace --all-targets --locked
cargo nextest run --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

See `THIRD-PARTY-NOTICES.md` for vendored terminal dependencies and the web client's browser files.
