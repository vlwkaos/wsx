# A name for every chat's lead

Status: the owner approved the design (#593) and [the two asks that came after](#the-owners-two-asks)
(naming the lead, and the lead in the chat's name). All of it is built.

Today every speaker reads as the project plus "lead". Each chat's lead gets a one-word name of its
own. The owner's rule: the chat's name and its lead's name are two separate things
("채팅방 이름하고 리드 이름하고는 별개").

| | the chat's name | its lead's name |
|---|---|---|
| What | its title, else its id | one word picked at random, read as `Juniper (lead)` |
| Shows | Home row heading, top bar headline, `@` list, links, `Talked to wsx` | a bubble's author, a quiet line, the typing line, each message inside an opened talk line, one muted part under the top bar's headline |
| Never | | stands in for the chat |

In the pictures `wsx` is led by Juniper; the chat `lead-set-limits` has the title "Disk limits" and
is led by Otter.

## Today and new

| today | new |
|---|---|
| ![today, main chat, phone](today-main-390.png) | ![main chat, phone](main-390.png) |
| ![today, Home, phone](today-home-390.png) | ![Home, phone](home-390.png) |
| ![today, main chat, desktop](today-main-1280.png) | ![main chat, desktop](main-1280.png) |
| ![today, Home, desktop](today-home-1280.png) | ![Home, desktop](home-1280.png) |

## A named chat, its talk line open

| 390 px | desktop |
|---|---|
| ![named chat, phone](chat-390.png) | ![named chat, desktop](chat-1280.png) |

## While the lead works

![typing line, phone](main-typing-390.png)

## TUI

![TUI main chat](tui-main.png)

![TUI named chat](tui-chat.png)

(Both from before the TUI split into session and chat modes; `render.mjs tui` now draws Home only.)

## What changes

- Every chat's lead reads `Name (lead)`, "(lead)" muted, one space after the name.
- Home: the main chat's row loses "lead". (The owner's second ask below puts the lead's name on
  every row.)
- Top bar, two lines at every width: the chat's name; then its project (left out under the main
  chat, which is named by it), the lead and the model.
- Talk line: the other chat by its title (today its id). Each message inside is under its writer's
  lead name, no longer a link; the chat's name on the line stays the link.
- TUI: the same heading, speakers and talk lines; "is working" and "is not running" name the lead.
  The tree's lead session row still shows the project's name (or `tasks.lead.name`): a name read from
  the chat's file there would be one file read per row per frame.
- A project's `tasks.lead.name`, where set, is its main chat's lead name in place of a random one.
- The agent's instructions say its name, so it can sign what it sends to another chat.
- The name is display only: `--to`, `@` and links keep the chat id.

## Where the lead's name lives

A new field in the chat's `chat.json`. One owner: `wsx_core::task::chats`, which alone reads and
writes that file; web, TUI and instructions ask it.

```mermaid
stateDiagram-v2
  [*] --> unnamed: chat made before this change
  [*] --> named: chats create picks a free word
  unnamed --> named: first read, once
  named --> named: agent restart or rotation
  named --> closed: chat closed
  closed --> named: reopened, a new word only if taken
```

The build is proved by an integration test (a new chat's name is in `chat.json` and in its agent's
instructions, and is the same after the agent restarts) and by `wsx task check-run web --part tasks`.

## Words and collisions

- Source: a list written for wsx, kept in the repo; no dependency, no download. 128 words, 32 each:
  - Alder Aspen Birch Cedar Clover Fennel Fern Hazel Holly Iris Ivy Juniper Larch Laurel Linden Maple Moss Myrtle Nettle Olive Poppy Reed Rowan Sage Sorrel Tansy Thistle Thyme Willow Yarrow Bramble Cypress
  - Badger Beaver Bison Crane Curlew Dingo Egret Falcon Ferret Finch Gecko Heron Ibis Jackal Kestrel Koala Lemur Lynx Magpie Marten Newt Ocelot Orca Otter Panda Puffin Raven Robin Swift Tapir Walrus Wren
  - Agate Amber Basalt Beryl Cobalt Copper Coral Flint Garnet Granite Jade Jasper Marble Mica Nickel Onyx Opal Pearl Pumice Quartz Ruby Shale Slate Topaz Zircon Ochre Cinder Pebble Chalk Silver Indigo Umber
  - Aurora Bay Breeze Brook Canyon Cloud Comet Cove Dawn Delta Dune Ember Fjord Frost Glade Harbor Island Lagoon Meadow Mesa Mist Nova Orbit Prairie Rain Ridge River Summit Tide Tundra Vale Zephyr
- A pick is at random among the words no open chat on the machine holds as its lead's name, id or
  title. The whole machine, not one project, because a chat can join other projects later.
- Picking and writing happen under one file lock, so two readers cannot take the same word.
- With every word taken, a word repeats with a number (`Otter 2`).

## How the pictures were made

The first set (today-*, main-*, home-*, chat-*, main-typing, tui-main, tui-chat) came from a build
that had the names written into the served files in memory. `render.mjs` renders the pictures of the
two asks from the real build (the names are in its fixture's `chat.json`): `node
docs/design/agent-names/render.mjs` the web's, `... tui` the TUI Home with `tui.py`.

## Roomier `@` and `#` pick lists

Built as proposed: rows 60 px at 390 px (`min-height: calc(var(--size-control) + var(--space-4))`,
`padding-block: var(--space-2)`, `row-gap: var(--space-1)`), and a phone's list shows 4.5 rows. The
keyboard-up height stays 3.5 control heights, 2.6 rows. The `/` list is unchanged.

Light:

![@ and # lists, light, before and after](lists-light.png)

Dark:

![@ and # lists, dark, before and after](lists-dark.png)

## The owner's two asks

Message 6573, after the design was approved: "for chat allow for naming tho? maybe the name should
include the lead name too". The pictures are of the build.

### 1. The owner can name the lead

The Rename chat sheet has a second field, *Lead's name*; `wsx chat rename <chat> [title] --lead
<name>` does the same. `wsx_core::task::chats` writes it into `chat.json` as `owner_lead`, beside the
picked word (`lead`), which stays unique among the open chats; an owner-chosen name may repeat. Empty
goes back to the picked word. A name is one trimmed line, at most 24 characters. The main chat's ⋯
menu has no Rename chat: its lead is named by the command or `tasks.lead.name`.

![Rename chat sheet with both fields](rename-lead-390.png)

### 2. The chat's name includes its lead's, and the Home row is two lines

Message 6573 asked for the lead in the chat's name; the owner's answer on #597's To check c199
("두줄짜리로 리디자인해줘 대신 리드 이름도 뜨게") makes every Home row two lines, the main chat's too.

- Line 1: `<chat name> · <Lead>` (the lead muted), then the marks the row has (the working dot, the
  private lock), the time on the right. The name and the lead are cut with an ellipsis first; the
  lock keeps its place.
- Line 2: one muted line, the project, then the status or last line, cut with an ellipsis. The main
  chat's row leaves the project out: its name is the project.
- No third line. A chat that runs in several projects lists them all on line 2.
- The `@` list's line 1 reads `<chat name> · <Lead>`. Ids, `--to`, `@` and links stay the chat id.

Web, dark (the row's mark is the lock icon alone; `Private` is its label and tooltip):

| 390 px | 1280 px (the 300 px side list) |
|---|---|
| ![Home, phone](home-lead-390.png) | ![Home, desktop](home-lead-1280.png) |

TUI, `wsx chat`, 80 columns. It shows the word `private` (no lock glyph). The selected chat is one
block ("the highlight looks kinda bad"): both lines, indent included, on the session list's selection
background (`theme::selected_block`), each word in its own colour. For you's selected item is as
before.

![TUI Home](tui-home.png)

The web's selected row (a chat open beside the side list) is one block on `--color-raised`.

![the open chat's row in the side list](home-open-lead-1280.png)

The `@` list, on the web and in the terminal:

![@ list](at-lead-390.png)

![the terminal's @ list](tui-at.png)

The main chat's ⋯ has *Rename chat* too; its sheet asks for the lead's name alone, as the chat is
named by its project:

| the menu | the sheet |
| --- | --- |
| ![the main chat's menu](main-menu-lead-390.png) | ![the main chat's sheet](main-rename-lead-390.png) |

## Rename, three options (not built; waits for the owner's pick)

Mockups over the real build: `render.mjs rename` (`rename-options.mjs` changes the page in place,
`tui.py` paints the terminal popups).

| | A: bottom sheet (recommended) | B: card, tidied | C: bottom sheet, one name each |
|---|---|---|---|
| Looks like | Usage, task and To check sheets | New chat's card, as today | as A |
| Menu, main chat | Rename lead | Rename lead | Rename lead |
| Menu, other chat | Rename chat and lead | Rename chat and lead | Rename chat; Rename lead |
| Buttons | Back, Save | Cancel, Save | Back, Save |
| Terminal `R` | both names, Tab between; main chat: the lead | as A | `R` chat, `L` lead |
| Picture | ![A](rename-option-a.png) | ![B](rename-option-b.png) | ![C](rename-option-c.png) |

In all three:
- One focus mark: the field's border turns accent, with no outer ring (as the message box).
- No selected text; the cursor sits at the end.
- Typed values are in the text colour. Today they take the label's grey and read as placeholders.
- The two field rules would also change New chat's and Add project's fields.

Today ([pictures](rename-today.png)): New chat is the same centered card the rename uses. In the
terminal `R` renames only the chat and refuses on the main chat.

![Terminal: today and the options](rename-tui.png)
