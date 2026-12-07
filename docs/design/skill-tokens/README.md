# A skill word stands out in a chat

Status: waiting for the owner to pick A, B or C (#610). Nothing is built.

The pictures are the real web client and `wsx chat` on a throwaway wsx; `render.mjs` writes each
option into the served files and paints it over the terminal's cells.

| | Message | Message line | Terminal |
|---|---|---|---|
| **A, the pick** | accent text | accent text | accent text |
| B | chip like `#602` | fill with no padding | accent text on grey cells |
| C | accent text on a faint accent fill | the same | accent text on blue cells |

Why A:
- It is what the session chat's message line already does with a command.
- It looks the same in a message, in the message line and in the terminal. B cannot: padding in
  the message line would move the letters off the caret.
- A chip reads as something to tap, as `#602` is. A skill word opens nothing.

## Phone

![the three options, phone](web-390.png)

![while /ve is typed, phone](web-typing-390.png)

## Desktop

![the three options, desktop](web-1280.png)

![while /ve is typed, desktop](web-typing-1280.png)

## Terminal

![the three options, terminal](tui.png)

![while /ve is typed, terminal](tui-typing.png)

## Which words

- `/name` or `/owner:name`, where `name` is in the list `/` offers.
- At the start of a message or after a space; a `.` or `,` after it is not part of it.
- Never in code, in a link or in a path (`docs/vet/notes.md`).

Unchanged: `@wsx-ui` is plain text in a message today, and stays so. The web's accent (mint) and
the terminal's (blue) are each surface's own accent.

## Build, after the pick

```mermaid
flowchart LR
  pick[owner picks] --> web[web] --> tui[terminal] --> check[tests and the tasks check]
```

- Web: `withChips` (`task-words.js`) also cuts out skill words. The names come from `loadMentions`,
  which moves there from `tasks.js` so they load when a chat opens, not at the first `/`.
  `ManagerComposer` passes `ComposerBox` a `mirror` cut by the same function.
- Terminal: `mentions` (`ui/chat_markdown.rs`) also returns skill words, with the names
  `mentions::Sources` reads; the message line in `ui/task_chat.rs` colours them too.
- Proof: one test per surface (a skill is coloured; an unknown `/word`, a path and code are not),
  and the web `tasks` check reads the class on the page.
