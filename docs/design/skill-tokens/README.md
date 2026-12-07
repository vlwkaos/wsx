# A skill word stands out in a chat

Status: built as A (#610; the owner left the pick to the lead, wsx 6913). The rule lives in
[web-client-tasks.md](../../web-client-tasks.md) "Project screen". Since the owner's question (wsx
6905) a skill reads `/vet` everywhere, also where it was written `owner:vet`; the reply in these
older pictures still shows `/owner:vet`.

The pictures are mockups made before the build: the real web client and `wsx chat` on a throwaway
wsx, with each option painted on.

| | Message | Message line | Terminal |
|---|---|---|---|
| **A, built** | accent text | accent text | accent text |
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

The web's accent (mint) and the terminal's (blue) are each surface's own accent. `@wsx-ui` is plain
text in a message, as before.
