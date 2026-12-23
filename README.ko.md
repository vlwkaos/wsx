# wsx

[![CI](https://github.com/vlwkaos/wsx/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/vlwkaos/wsx/actions/workflows/ci.yml)

Git worktree를 위한 project 중심 terminal workspace 관리자입니다. project마다 코딩 일을 대신 돌리는 Front agent가 함께합니다.

![실행 중인 agent와 terminal preview를 표시하는 wsx Workspace](docs/screenshots/01-workspace-overview.webp)

## 주요 기능

- keyboard 중심 TUI의 **Project → Worktree → Session → Pane**
- 영속 session: `wsxd` daemon이 PTY와 terminal state를 소유하므로 client나 SSH 연결이 끊겨도 session은 계속 실행됩니다
- split, mouse, selection, clipboard를 지원하는 Ghostty 기반 terminal
- agent 상태, native resume, routine, project마다 [Front와 work chat](#front와-work-chat)
- 선택 사항인 hosted web client: chat, file, push 알림 ([문서](docs/web-client.md))
- 실행 가능한 [plugin](docs/plugins.md), macOS와 Linux 지원

## Front와 work chat

```mermaid
flowchart LR
  O[사용자] -->|message| F[Front]
  F -->|일을 넘김| C[Work chat]
  C -->|plan, build, check| P[Proposal]
  P -->|land| D[기본 브랜치]
  D -->|deploy 설정 시| S[Site]
  C -.->|질문| O
```

project마다 **Front**가 있습니다. Front는 web client에서 대화하는 agent입니다. Front가 답하고, 일은 **work chat**에 넘깁니다.

1. Front와 대화합니다. web client를 열고 Home에서 project를 엽니다.
2. Front는 일을 work chat에 넘깁니다. work chat은 자기 브랜치와 작업 사본을 가진 agent입니다. project의 lane 수만큼(기본 2, chat 정보 sheet에서 1부터 8까지) 동시에 일하고, 그동안에도 Front는 답합니다.
3. Settings > Models에서 role을 정하면, planner가 code와 project의 memory를 읽고 batch마다 plan을 쓴 뒤 worker가 만듭니다. 막힌 worker에게는 advisor가 답합니다.
4. 결과에는 project의 check가 돌고, 결과는 **proposal**이 됩니다. proposal은 기본 브랜치에 land되고, `tasks.deploy.auto`가 켜져 있으면 배포가 이어집니다.
5. **epic**은 더 큰 목표를 위한 chat입니다. 자기 context와, 자기가 시작한 work chat을 가집니다.

chat마다의 model, 도중 전환, 즐겨찾기, 로그인은 Settings > Models에 있습니다. routine(cron 또는 event)이 일을 시작하고, `wsx memory`는 agent가 배운 것을 남깁니다. CLI도 같은 모델입니다. `wsx workstream`은 chat을, `wsx project`는 repository를 다룹니다.

자세한 내용: [unified workstreams](docs/design/unified-workstreams.md), [web client](docs/web-client.md), [memory](docs/memory.md), [agent exchange](docs/agent-orchestration.md).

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
| Project | `p` 추가, `d` 등록 해제(`H`는 중단까지), `w` worktree, `u` routine, `e` config, `g` group, `v` panel, `M` 이 Mac의 panel |
| Worktree | `s` session, `r` alias, `d` 삭제 |
| Session 또는 pane | `Enter` terminal, `x` 확인 또는 mute, `C` interrupt, `\|` 오른쪽 split, `-` 아래 split |
| Routine | `Enter` 실행 기록, `r` 지금 실행, `Space` 켜기/끄기, `e` 편집, `d` 삭제 |
| Group과 profile | `T` 관리, `{`/`}` 전환, `P` 다음 profile |
| 전체 | `/` 검색, `,` 설정, `R` 새로 고침, `?` 도움말(scroll), `q` TUI 종료, `Q` wsxd 중지 후 종료 |

terminal 안의 prefix는 `Ctrl+A`입니다. prefix 다음 `h/l`은 project의 session 사이를 이동합니다. 다른 키는 [terminal context](docs/terminal-context.md)에 있고, 나머지는 `?` 도움말에 나옵니다.

## CLI

```text
wsx status | worktree | session | group | routine | memory | skill | secret | plugin | daemon
wsx agent install|context|start|request|wait|...     # docs/agent-orchestration.md
wsx workstream status|say|epic|switch-model|land|... # docs/design/unified-workstreams.md
wsx project add|push|sync|commit|deploy|release|...  # docs/tasks.md
wsx web open|serve|pair|devices                      # docs/web-client.md
```

모든 명령과 세부 내용: [CLI와 runtime](docs/cli.md). 설정, profile, `wsx.config.yml`: [configuration](docs/configuration.md). 연결한 문서는 영어입니다.

## 개발

```bash
cargo check --workspace --all-targets --locked
cargo nextest run --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

vendored terminal dependency와 web client의 browser file은 `THIRD-PARTY-NOTICES.md`에서 확인할 수 있습니다.
