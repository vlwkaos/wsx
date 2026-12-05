# The `@` and `#` lists on a phone (task 588)

Mockups, waiting for the owner's pick. Pictures: [at.png](at.png), [tasks.png](tasks.png)
(390 px, Today and A, B, C; light over dark; made-up data). Redraw: `node docs/design/mention-list/render.mjs`.

All three: two lines in one control height, no box inside the composer card, nothing wraps,
`app.css` tokens only.

| | A, two columns | B, dot rail | C, chip and key |
|---|---|---|---|
| State | toned word, right | dot at the left and toned word | toned chip, right |
| What a chat pick types | `@id` at the end of line 2 | the name with a faint `@`; a titled chat's `@id` opens line 2 | key that opens line 2 |
| For | quietest; names and goals start on one edge | no name said twice; states scan down the left edge | what will be typed is the most visible |
| Against | an untitled chat says its name twice; `@id` shortens the goal | the dot repeats the word; rows start 14 px further in | chips are faint in light; the most shapes per row |

Recommended: B.

## Measured at 390 px (`render.mjs`)

| | Today | A | B | C |
|---|---|---|---|---|
| Row height | 57 px | 44 px | 44 px | 44 px |
| Whole rows in the open list | 4 | 5 | 5 | 5 |
| Width shown of a long chat title (221 px) | 141 of 212 px, lighter weight | 211 px | 197 px | 194 px |
| State, project or typed word cut or wrapped | wraps | none | none | none |

Design lint (`scripts/design-lint.js`) on A, B and C: no errors.

## Where the build takes each fact

- Chat state: the Home rows the page already holds (`store.tasks[project].chats`): `busy` is working;
  `first`, `asks` or `counts.needs` is waits for you; else idle. No server change.
- Task `#n` state: the task's `state` (`TaskState`), toned as `status::tone` names it.
  Line 2: `status.sentence`.
- A chat with no goal reads "No goal yet".
- `landed` and `working` share one colour in the default theme; the word tells them apart.
- A pick inserts what it inserts today (`@<id>`, `#<n>`). `/` rows do not change.
