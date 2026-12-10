# Private chats: a copy of the project to edit, then Apply or Drop

Task 625. Owner (wsx 7219, 7223 "이렇게햐보자", option B over A): a private chat that opens in a repo gets its own copy of the project inside its chat folder. Its agent edits and commits only there; the main checkout stays read-only to it. The copy is inside the chat folder, so it is already in every other agent's `deny_read`. The owner sees the diff against main and presses Apply or Drop. Only after Apply can another agent read the changes.

Built as picked below (`docs/tasks.md` "Private chats" is the contract). The pictures are the built `wsx chat` and web client on a private chat with a changed copy: `python3 -B docs/design/private-copy/capture.py` (web: `web.mjs`, `design-lint.js` 0 errors). No agent runs: the script clones and edits the copy itself, and takes out of `refused-390.png` the row a host writes when its agent cannot start inside a sandbox.

| Web | 390 px | 1280 px |
|---|---|---|
| The changes card in the chat; the bar says "3 files not applied" | ![](chat-390.png) | ![](chat-1280.png) |
| A file's hunks, opened on the card | ![](diff-390.png) | |
| Apply refused: the project changed the same file; nothing touched | ![](refused-390.png) | |
| After Apply: a line in the chat | ![](applied-390.png) | |
| Close with changes: Cancel, Drop, Apply | ![](close-390.png) | |
| Home: the chat's row says "3 files not applied" | ![](home-390.png) | ![](home-1280.png) |

| Terminal | 80 columns | 160 columns |
|---|---|---|
| The `changes` row above the message line; `A`, `D`, Enter | ![](tui-chat-80.png) | ![](tui-chat-160.png) |
| Enter: the files and their hunks | ![](tui-files-80.png) | |
| `A`: asked once | ![](tui-apply-80.png) | |
| `d` (close chat) on Home with changes | ![](tui-close-80.png) | |

- **Where the changes show.** On the web a card from the chat's agent under the chat's rows, with the files and the two buttons, and a count in the bar. In the terminal a `changes` row in the items above the message line; `A` applies and `D` drops (capitals, like `L` for land: a mistyped lower-case key does nothing).
- **Apply asks nothing more on the web** (the card says what it will do), Drop does; the terminal asks `(y)es (n)o` for both.

## Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Copying: a private chat's first turn in a repo
  Copying --> Working: copy made inside the chat folder
  Working --> Pending: the copy differs from main
  Pending --> Working: the agent edits more (the card follows)
  Pending --> Applied: Apply - only the files the diff names go to main
  Pending --> Refused: Apply - main changed one of them
  Refused --> Pending: Drop, or the agent brings its copy up to date
  Pending --> Dropped: Drop
  Pending --> Pending: Close - sheet, never silent
  Applied --> Working: the next turn makes a new copy
  Dropped --> Working: the next turn makes a new copy
  Working --> [*]: chat closed with no changes; copy removed
```

| State | Where it lives | Leaves when |
|---|---|---|
| Copying | `<chat folder>/repo` is being made (`git clone --local --no-hardlinks`) | the clone ends; a failed clone is removed and the turn says so |
| Working / Pending | the copy; `tasks/copies/<chat>.json` keeps its base commit (the project's HEAD when made) | Apply, Drop, or close with no changes |
| Applied | the files are in main, uncommitted; the copy and its base are removed | the next turn |
| Dropped | the copy is removed | the next turn |

One path in `wsx-core` (`owner::apply_copy`, `drop_copy` over `private_copy`). The web's `POST api/tasks/<project>/chats/<name>/copy/apply|drop` and the TUI's keys both call it. Apply is refused while the chat's turn runs (added in review): what the agent writes after Apply read the copy would go with the copy.

## Choices, with my pick

1. **Apply when main changed the same file since the copy was made: refuse (pick) or 3-way merge.** Pick: refuse, whole Apply, naming the file; nothing is written. A merge writes conflict markers into the owner's files, which is the risk this design removes. The agent gets the refusal as a message and brings its copy up to date (`git pull` from main inside the copy), then Apply again. The base moves with what the copy pulled.
2. **Does Apply commit: no (pick).** The changes land in main's working tree, uncommitted, so the owner reads them as `git diff` and commits as usual. A commit in main is the lead's gated `wsx project commit … --owner-said`; Apply is not that path. The agent's own commits stay in the copy.
3. **What Apply copies: the files the diff names (pick),** a file per path: added or modified files are written from the copy, deleted files are removed from main. The diff is `git diff <base>` of the copy's tree (commits and uncommitted edits both), so an untracked file in main that the diff does not name is never touched. A path that is a symlink or outside the repo is refused.
4. **Close with unapplied changes: a sheet with Apply, Drop, Cancel (pick).** Nothing deletes a copy that has changes; a chat with no changes closes and its copy goes. Closing from the CLI (`wsx chat close`) refuses with the same words until `--apply` or `--drop`.
5. **How the copy is made: `git clone --local --no-hardlinks` (pick),** measured on this repo (1536 tracked files, 175 MB of history, 5.2 GB `target/`): `git clone --local` 0.82 s, with `--no-hardlinks` 1.35 s; `cp -cR` of the tree 0.46 s without `target/`, +3.6 s with it. The clone holds tracked files only, so an untracked `.env` or a build output of the owner's is not copied. `--no-hardlinks` because the boundary matches paths, not inodes: a hardlinked object file would let a write inside the copy reach main's `.git/objects`. The copy starts with a cold `target/`; warming it with `cp -c` is a later option if builds in a private chat prove slow.
6. **When the copy is made: at the chat's first turn in a repo,** not at creation, so a chat that never edits costs nothing. The agent starts in the copy.

## Build

- `crates/wsx-core/src/task/private_copy.rs`: the copy, the diff, `apply`, `discard`, `close`.
- `crates/wsx-core/src/task/owner.rs`: `apply_copy`, `drop_copy`, the one path the web, the TUI and the CLI call.
- `crates/wsx/src/task/boundary.rs`, `chat_runner.rs`: a copy is read by its own agent only; the agent starts in it.
- Proof: `crates/wsx/tests/private_chat.rs`.
