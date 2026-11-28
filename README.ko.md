# wsx

[![CI](https://github.com/vlwkaos/wsx/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/vlwkaos/wsx/actions/workflows/ci.yml)

Git worktree를 위한 project 중심 terminal workspace 관리자입니다. 코딩 task를 대신 돌리는 lead agent가 함께합니다.

![실행 중인 agent와 terminal preview를 표시하는 wsx Workspace](docs/screenshots/01-workspace-overview.webp)

## 주요 기능

- keyboard 중심 TUI의 **Project → Worktree → Session → Pane**
- 영속 session: `wsxd` daemon이 PTY와 terminal state를 소유하므로 client나 SSH 연결이 끊겨도 session은 계속 실행됩니다
- split, mouse, selection, clipboard를 지원하는 Ghostty 기반 terminal
- agent 상태, native resume, routine, project마다 하나의 [lead](#lead-흐름)
- 선택 사항인 hosted web client: chat, file, push 알림 ([문서](docs/web-client.md))
- 실행 가능한 [plugin](docs/plugins.md), macOS와 Linux 지원

## Lead 흐름

```mermaid
flowchart LR
  O[사용자] -->|say| L[Lead]
  L -->|wsx task new| W[Worker: plan, build, review]
  W -->|check 통과| R[Review job]
  R -->|land| D[기본 브랜치]
  D -->|deploy 설정 시| S[Site]
  L -.->|Needs you, To check| O
```

project마다 **lead**가 있습니다. lead는 project main chat의 agent입니다. 원하는 것을 lead에게 말하면 나머지는 lead가 합니다.

1. lead와 대화합니다. TUI에서 `t` 다음 `m`, web chat, 또는 `wsx chat say "<요청>"`을 씁니다.
2. lead는 요청을 **task**로 나눕니다. task는 `wsx/t<n>` 브랜치의 자기 작업 사본에서 도는 worker입니다. 큰 task는 plan, build, review를 각각 다른 turn으로 돌리고, `--size small`은 build turn 하나만 돕니다.
3. host는 turn마다 project의 check를 돌립니다. 실패하면 worker에게 돌아갑니다.
4. review job이 diff를 리뷰하고 기본 브랜치에 **land**합니다. `tasks.deploy.auto`가 켜져 있으면 배포가 이어집니다.
5. 사용자가 정할 것은 두 가지뿐입니다. **Needs you**에는 push, deploy, release, discard, project add처럼 비용이 들거나 내보내는 일이 옵니다. **To check**에는 사람이 직접 봐야 하는 것이 옵니다.

일을 더 나누려면 `wsx chat new <name> --goal <file>`로 자기 goal과 log를 가진 **chat**을 엽니다. project의 task, file, memory는 함께 씁니다. lead는 등록된 다른 project에서도 task를 돌릴 수 있습니다. routine(cron 또는 event)은 lead를 깨우고, `wsx memory`는 lead가 배운 것을 남깁니다.

명령도 같은 모델을 따릅니다. `wsx chat`은 대화와 결정, `wsx task`는 task 하나, `wsx project`는 repository(add, push, deploy, check, routine)를 다룹니다.

자세한 내용: [tasks](docs/tasks.md), [agent exchange](docs/agent-orchestration.md), [memory](docs/memory.md).

## 제품 둘러보기

| Workflow | 화면 |
|---|---|
| **Attention 순회**<br>`a/A`는 active session을, `n/N`은 확인이 필요한 session과 할 일이 있는 project(`!` 답을 기다림, `✓` 확인할 것)를 순회합니다. | ![Blocked Codex session을 선택한 attention 순회](docs/screenshots/02-attention-iteration.webp) |
| **Group 분류**<br>영속 group으로 project를 필터링하고 비활성 project는 stale로 계속 표시합니다. | ![Stale project만 표시하는 group](docs/screenshots/03-groups-and-stale.webp) |
| **분할 terminal**<br>Terminal mode에서 pane 상태와 foreground job을 확인합니다. 감지된 port는 Worktree preview의 해당 session 옆에 표시합니다. | ![분할된 server session을 표시하는 Terminal mode](docs/screenshots/04-terminal-and-panes.webp) |
| **Routine 예약**<br>Agent template을 선택한 뒤 보이는 argv, schedule, prompt를 편집합니다. | ![Pi routine editor](docs/screenshots/05-routine-editor.webp) |
| **wsx 설정**<br>Typed setting으로 workspace, view, terminal, runtime, agent integration을 관리합니다. | ![Global settings](docs/screenshots/06-global-settings.webp) |

## 설치

Release archive와 Homebrew formula는 인접한 `wsx`, `wsxd` executable을 함께 설치합니다.

build에는 Rust 1.96.1과 Zig 0.15.2가 필요합니다. test는 `cargo-nextest` 0.9.143을 씁니다.

```bash
cargo install cargo-nextest --version 0.9.143 --locked
git clone https://github.com/vlwkaos/wsx.git
cd wsx
cargo +1.96.1 build --workspace --locked
cargo xtask run      # 또는 `cargo xtask build`로 target/wsx-dev/에 bundle 생성
```

agent hook은 `wsx agent install claude`(또는 `pi`)로 설치합니다. [integration](docs/agent-reporting.md#integrations)을 참고합니다.

## 키

| 위치 | 키 |
|---|---|
| Workspace | `j/k` 이동, `h/l` 접기, `Enter` 선택, `m` 순서 변경, `[`/`]` project, `i/I` idle, `a/A` active, `n/N` attention(session과 할 일이 있는 project) |
| Project | `p` 추가, `d` 등록 해제(`H`는 중단까지), `w` worktree, `u` routine, `e` config, `g` group, `v` panel, `M` 이 Mac의 panel, `t` task |
| Task | `m` lead chat, `S` shell, `o` overview, `a` agent, `u` usage. task 상세에서 `L` land, `a` 답하기, `H` 직접 맡기 또는 돌려주기. chat에서 `i` 쓰기, `/` 찾기, `PgUp/PgDn` 페이지, `g/G` 처음 또는 최신, `?` 키 |
| Worktree | `s` session, `r` alias, `d` 삭제 |
| Session 또는 pane | `Enter` terminal, `x` 확인 또는 mute, `C` interrupt, `\|` 오른쪽 split, `-` 아래 split |
| Routine | `Enter` 실행 기록, `r` 지금 실행, `Space` 켜기/끄기, `e` 편집, `d` 삭제 |
| Group과 profile | `T` 관리, `{`/`}` 전환, `P` 다음 profile |
| 전체 | `/` 검색, `,` 설정, `R` 새로 고침, `?` 도움말(scroll), `q` TUI 종료, `Q` wsxd 중지 후 종료 |

terminal 안의 prefix는 `Ctrl+A`입니다. prefix 다음 `h/l`은 project의 session 사이를 이동합니다. 다른 키는 [terminal context](docs/terminal-context.md)에 있고, 나머지는 `?` 도움말에 나옵니다.

## CLI

```text
wsx status | worktree | session | group | routine | memory | plugin | daemon
wsx agent install|context|start|request|wait|...     # docs/agent-orchestration.md
wsx chat say|read|new|approve|...                     # docs/tasks.md
wsx task new|list|show|land|stop|...
wsx project add|push|deploy|check|routine|...
wsx web serve|pair|devices                            # docs/web-client.md
```

모든 명령과 세부 내용: [CLI와 runtime](docs/cli.md). 설정, profile, `wsx.config.yml`: [configuration](docs/configuration.md). 연결한 문서는 영어입니다.

## 개발

```bash
cargo check --workspace --all-targets --locked
cargo nextest run --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 scripts/runtime-smoke.py
```

vendored terminal dependency와 web client의 browser file은 `THIRD-PARTY-NOTICES.md`에서 확인할 수 있습니다.
