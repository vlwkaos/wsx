# A name for every chat's agent

Status: mockups, waiting for the owner on two things: A or B for the names, and the
[roomier pick lists](#roomier--and--pick-lists). No product code changed.

Today every speaker reads as the project plus "lead". Each chat's agent gets a one-word name and
shows as `Juniper (lead)`, on the project's main chat and on every other chat ("can all chat room
leads have some random memorable names").

## The pick: what heads a Home row and the top bar

| | A: the name first | B: the project or chat title first (recommended) |
|---|---|---|
| Home row | `Juniper (lead)`, under it `wsx` | `wsx`, under it `Juniper (lead)` |
| Top bar | `Juniper (lead)`, then `wsx` | `wsx`, then `Juniper (lead)` |
| Finding a chat | by a random word, or the muted line under it | as today |

B is recommended because a chat is looked for by its project or topic; the name answers who is
talking, which the messages show. A is the task's proposal as written. Bubbles and the talk line
are the same in both.

### Today and the new label

| today | new |
|---|---|
| ![today, phone](today-main-390.png) | ![main chat, phone](main-390.png) |
| ![today, desktop](today-main-1280.png) | ![main chat, desktop](main-1280.png) |

### A: the name first

| Home, three chats | a named chat and its talk line |
|---|---|
| ![Home A, phone](home-390.png) | ![named chat, phone](chat-390.png) |
| ![Home A, desktop](home-1280.png) | ![named chat, desktop](chat-1280.png) |

### B: the title first

| Home | main chat |
|---|---|
| ![Home B, phone](alt-home-390.png) | ![main chat B, phone](alt-main-390.png) |
| ![Home B, desktop](alt-home-1280.png) | ![main chat B, desktop](alt-main-1280.png) |

### TUI, main chat (heading as in A)

![TUI main chat](tui-main.png)

## What changes

- Bubble author, quiet line, typing line: `Juniper (lead)`, "(lead)" muted, one space after.
- Talk line between chats and its opened messages: `Talked to Otter (lead)`, in place of the other
  chat's id.
- Home row and top bar: A or B.
- On a phone the top bar takes two lines (headline; then the rest and the model). On one line the
  name itself is cut.
- The agent's instructions say its name, so it can sign what it sends to another chat.
- The name is display only: `--to` and links keep the chat id, and a chat's title stays.

## Where the name lives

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

## Words and collisions

- Source: a list written for wsx, kept in the repo; no dependency, no download. 128 words, 32 each:
  - Alder Aspen Birch Cedar Clover Fennel Fern Hazel Holly Iris Ivy Juniper Larch Laurel Linden Maple Moss Myrtle Nettle Olive Poppy Reed Rowan Sage Sorrel Tansy Thistle Thyme Willow Yarrow Bramble Cypress
  - Badger Beaver Bison Crane Curlew Dingo Egret Falcon Ferret Finch Gecko Heron Ibis Jackal Kestrel Koala Lemur Lynx Magpie Marten Newt Ocelot Orca Otter Panda Puffin Raven Robin Swift Tapir Walrus Wren
  - Agate Amber Basalt Beryl Cobalt Copper Coral Flint Garnet Granite Jade Jasper Marble Mica Nickel Onyx Opal Pearl Pumice Quartz Ruby Shale Slate Topaz Zircon Ochre Cinder Pebble Chalk Silver Indigo Umber
  - Aurora Bay Breeze Brook Canyon Cloud Comet Cove Dawn Delta Dune Ember Fjord Frost Glade Harbor Island Lagoon Meadow Mesa Mist Nova Orbit Prairie Rain Ridge River Summit Tide Tundra Vale Zephyr
- A pick is at random among the words no open chat on the machine holds, nor has as its id. The
  whole machine, not one project, because a chat can join other projects later.
- Picking and writing happen under one file lock, so two readers cannot take the same word.
- With every word taken, a word repeats with a number (`Otter 2`).

## How the mockups were made

`render.mjs` runs the real web client of this build on a fixture wsx and writes the new labels into
the served files and answers in memory. `tui.py` runs the real TUI on the same fixture, built with
`tui-mock.patch` applied for that one capture. The design lint's one error per phone chat, the talk
line's 36 px toggle, is on today's page too.

## Roomier `@` and `#` pick lists

The owner finds the lists "a bit too claustrophobic". The message with the spacing changes asked
for did not reach this task, so the spacing below is a proposal made here.

| At 390 px | today | proposed |
|---|---|---|
| Row height | 44 px | **60 px** |
| Between a row's two lines | 0 | 4 px |
| Least space above and below a row's text | 4 px | 8 px |
| `#` list, six tasks | 242 px, 5.5 rows | 270 px, 4.5 rows |
| `@` list, four chats | 181 px, all shown | 245 px, all shown |
| `#` list, keyboard up | 154 px, 3.5 rows | 154 px, 2.6 rows |

Text sizes, chips, side insets and the `/` list stay. The cost is about one task row less on screen.
The build would also change "two lines in one control height" in `docs/web-client-tasks.md`.

Light:

![@ and # lists, light, before and after](lists-light.png)

Dark:

![@ and # lists, dark, before and after](lists-dark.png)

`node docs/design/agent-names/render.mjs lists` renders them: the page's own list and styles, with
the task rows and chat states given as data in memory and the new spacing appended to `app.css`.
