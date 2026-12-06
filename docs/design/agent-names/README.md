# A name for every chat's lead

Status: mockups, waiting for the owner on these names and on the
[roomier pick lists](#roomier--and--pick-lists). No product code changed.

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
- Home shows no lead name: a row is picked by its chat, and the name would add a word to every row
  without telling two rows apart better. Only the main chat's row changes: it loses "lead".
- Top bar, two lines at every width: the chat's name; then its project (left out under the main
  chat, which is named by it), the lead and the model.
- Talk line: the other chat by its title (today its id). Each message inside is under its writer's
  lead name, no longer a link; the chat's name on the line stays the link.
- TUI: the same heading, speakers and talk lines; "is working" and "is not running" name the lead.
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

## How the mockups were made

`render.mjs` runs the real web client of this build on a fixture wsx and writes the new labels into
the served files and answers in memory; the typing line is the answer's `busy` set in memory.
`tui.py` runs the real TUI on the same fixture, built with `tui-mock.patch` applied for those two
captures. The design lint's one error on the phone main chat, the talk line's 36 px toggle, is on
today's page too.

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
