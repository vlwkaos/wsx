# Private chats: a copy of the project to edit, then Apply or Drop

Task 625. Owner (wsx 7219, 7223 "이렇게햐보자", option B over A): a private chat that opens in a repo gets its own copy of the project inside its chat folder. Its agent edits and commits only there; the main checkout stays read-only to it. The copy is inside the chat folder, so it is already in every other agent's `deny_read`. The owner sees the diff against main and presses Apply or Drop. Only after Apply can another agent read the changes.

This is the mockup turn: no product code. The pictures are drawn over the real build (`docs/design/private-chats/render.mjs`, run with this folder, and `docs/design/tui-home/capture.py`'s fixture and screen reader; the chat's direction is #620's: cards in the chat, the actions on the card, no For you page).

## The pictures

Web, drawn from the client's own `app.css` and components (`node docs/design/private-chats/render.mjs docs/design/private-copy home chat refused applied close`, light and dark, 390 px at 2x and 1280 px, `design-lint.js`: 0 errors). New: the file list in the card, the count in the bar.

| Screen | 390 px | 1280 px |
|---|---|---|
| The changes card in the chat: files, counts, **Drop** and **Apply**; the bar says "3 files not applied" | ![](chat-390-dark.png) | ![](chat-1280-dark.png) |
| Apply refused: main changed the same file; nothing touched | ![](refused-390-dark.png) | ![](refused-1280-dark.png) |
| After Apply: the card becomes a result line; the bar's count is gone | ![](applied-390-dark.png) | ![](applied-1280-dark.png) |
| Close with changes: a sheet with Cancel, Drop, Apply | ![](close-390-dark.png) | ![](close-1280-dark.png) |
| Home: the chat's row says "3 files not applied" | ![](home-390-dark.png) | (the rail in every 1280 picture) |

Light: the same names with `-light`.

Terminal (`python3 -B docs/design/private-copy/capture.py`): the real `wsx chat` screens with the changes drawn over the chat's pane. The frame, colours and footer are the build's; the changes row, the files view and the prompts are mockups.

| Screen | 80 columns | 160 columns |
|---|---|---|
| The chat: a `changes` row above the composer, footer `(A)pply (D)rop Enter: files` | ![](tui-chat-80.png) | ![](tui-chat-160.png) |
| Apply refused | ![](tui-refused-80.png) | |
| `Enter`: the files and the selected file's diff | ![](tui-files-80.png) | |
| `d` (close chat) on Home with changes | ![](tui-close-80.png) | |

- **Where the changes show.** On the web a card from the chat's agent in the chat ("Changes"), with the files and the two buttons on it, and a count in the bar that stays when the card scrolls away. In the terminal a `changes` row in the items above the composer, like a To check item; `Enter` opens the diff, `A` applies, `D` drops (capitals, like `L` for land: a mistyped lower-case key does nothing).
- **Apply asks nothing more on the web** (the card says what it will do); the terminal asks `(y)es (n)o` once, as its other irreversible keys do.
- **No For you page.** A chat with unapplied changes shows on Home (its row's line) and in its own bar; the owner's one place to act is the card.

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
  Applied --> Working: the copy is made fresh at the next edit
  Dropped --> Working: the copy is made fresh at the next edit
  Working --> [*]: chat closed with no changes; copy removed
```

| State | Where it lives | Leaves when |
|---|---|---|
| Copying | `<chat folder>/repo/<project>` is being made (`git clone --local --no-hardlinks`) | the clone ends; a failed clone is removed and the turn says so |
| Working / Pending | the copy; `chat.json` keeps its base commit (main's HEAD when made) | Apply, Drop, or close with no changes |
| Applied | the files are in main, uncommitted; the copy and its base are removed | the next first edit |
| Dropped | the copy is removed | the next first edit |

One path in `wsx-core` (`chats`): `copy_changes`, `apply`, `drop`. The web's `POST api/tasks/<project>/chats/<name>/copy/apply|drop` and the TUI's keys both call it.

## Choices, with my pick

1. **Apply when main changed the same file since the copy was made: refuse (pick) or 3-way merge.** Pick: refuse, whole Apply, naming the file; nothing is written. A merge writes conflict markers into the owner's files, which is the risk this design removes. The agent gets the refusal as a message and brings its copy up to date (`git pull` from main inside the copy), then Apply again.
2. **Does Apply commit: no (pick).** The changes land in main's working tree, uncommitted, so the owner reads them as `git diff` and commits as usual. A commit in main is the lead's gated `wsx project commit … --owner-said`; Apply is not that path. The agent's own commits stay in the copy.
3. **What Apply copies: the files the diff names (pick),** a file per path: added or modified files are written from the copy, deleted files are removed from main. The diff is `git diff <base>` of the copy's tree (commits and uncommitted edits both), so an untracked file in main that the diff does not name is never touched. A path that is a symlink or outside the repo is refused.
4. **Close with unapplied changes: a sheet with Apply, Drop, Cancel (pick).** Nothing deletes a copy that has changes; a chat with no changes closes and its copy goes. Closing from the CLI (`wsx chat close`) refuses with the same words until `--apply` or `--drop`.
5. **How the copy is made: `git clone --local --no-hardlinks` (pick),** measured on this repo (1536 tracked files, 175 MB of history, 5.2 GB `target/`): `git clone --local` 0.82 s, with `--no-hardlinks` 1.35 s; `cp -cR` of the tree 0.46 s without `target/`, +3.6 s with it. The clone holds tracked files only, so an untracked `.env` or a build output of the owner's is not copied. `--no-hardlinks` because the boundary matches paths, not inodes: a hardlinked object file would let a write inside the copy reach main's `.git/objects`. The copy starts with a cold `target/`; warming it with `cp -c` is a later option if builds in a private chat prove slow.
6. **When the copy is made: at the chat's first turn in a repo,** not at creation, so a chat that never edits costs nothing. The agent starts in the copy.

## Build plan (after the owner's picks)

- `crates/wsx-core/src/task/chats.rs`: the copy's place (`copy_dir`), `make_copy` (reuses `task::copy`'s clone helpers where they fit), `copy_changes` (the diff against the base, per file), `apply`, `drop`; `close` refuses while a copy has changes.
- `crates/wsx/src/task/boundary.rs`: `private()` keeps the copy as the one write root with the main checkout read-only; the copy is under the chat folder, which `deny_read` of every other agent already covers.
- `crates/wsx/src/task/chat_runner.rs`: make the copy before the first turn, start the agent in it.
- `crates/wsx-web` and the TUI chat: the card and the `changes` row, calling the one path.
- `docs/tasks.md` "Private chats": the "Files it writes" row.
- Proof: a boundary test (private agent's write to main refused, to the copy allowed, another agent's read of the copy refused); a test that Apply changes only the files the diff names and refuses a file main changed; a test that close keeps a copy with changes.

## Questions for the owner

Pick or change 1 to 5 above. The ones that matter most: **refuse or merge** on a conflict, and **Apply leaves the changes uncommitted**.
