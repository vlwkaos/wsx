# A name for every chat's lead

Status: the owner approved the design (#593). Built: the lead's name in `chat.json`, in the agent's
instructions, on the web and in the TUI, and the 60 px `@`/`#` rows. Waiting for the owner on
[the two asks that came after](#the-owners-two-asks): naming the lead, and the lead in the chat's name.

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

## What changes

- Every chat's lead reads `Name (lead)`, "(lead)" muted, one space after the name.
- Home: the main chat's row loses "lead". (The pictures above show no lead name on a row; the
  owner's second ask below reverses that.)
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

The first set (today-*, main-*, home-*, chat-*, main-typing, tui-*) came from a build that had the
names written into the served files in memory. `render.mjs` now runs the real build (the names are
in its fixture's `chat.json`) and writes only the two new asks into the served files in memory;
`node docs/design/agent-names/render.mjs` renders them, `... tui` the TUI with `tui.py`. The design
lint's one error, the talk line's 36 px toggle, is on today's page too.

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
include the lead name too". Not built yet; these pictures are the real page with the two changes
written in memory.

### 1. The owner can name the lead

The Rename chat sheet gets a second field, *Lead's name*; `wsx chat rename <chat> [title] --lead
<name>` does the same. One owner: `wsx_core::task::chats` writes it into `chat.json` (the `lead`
field above). Empty goes back to the picked word; a picked word stays unique among the open chats,
an owner-chosen name may repeat, so `chat.json` also records that the owner chose it and a reopened
chat re-picks only a picked word. A name is one trimmed line, at most 24 characters.

![Rename chat sheet with both fields](rename-lead-390.png)

### 2. The chat's name includes its lead's

Home's row heading and the `@` list's line 1 read `<chat name> · <Lead>`, the lead part muted. Ids,
`--to`, `@` and links stay the chat id.

| now | with the lead in the name |
|---|---|
| ![Home, phone, now](home-now-390.png) | ![Home, phone](home-lead-390.png) |
| ![Home, desktop, now](home-now-1280.png) | ![Home, desktop](home-lead-1280.png) |
| ![@ list, now](at-now-390.png) | ![@ list](at-lead-390.png) |

Nothing in the two asks is built; the pictures above are mock-ups of the real page.

Question for the owner: is this the look to build for both asks?
