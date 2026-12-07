# TUI chat: mermaid drawings (task 612)

The owner (wsx 6886): "the transcript diagram mermaid rendering is a bit weird? can we take it from
pi's (or pyg's) version?"

**Built (wsx 6913): wsx runs Pi's own renderer, `lovely-mermaid` 0.3.3,** on an embedded JavaScript
engine (QuickJS, `crates/wsx-mermaid`). No node, no translation: it drew all 174 test blocks exactly
as node does.

## Pictures

Real `wsx chat` in a private terminal (`capture.py`), blocks from this repository's docs. "Before" is
the `mermaid-text` build.

| | before | now |
|---|---|---|
| left to right, with labels | ![](today-left-right.png) | ![](built-left-right.png) |
| top down, with decisions | ![](today-top-down.png) | ![](built-top-down.png) |
| state diagram | ![](today-state.png) | ![](built-state.png) |
| 80 columns: drawn top to bottom, as the web does | ![](today-narrow.png) | ![](built-narrow.png) |
| a sequence diagram wider than the chat | | ![](built-too-wide.png) |

## All blocks

174 different mermaid blocks of the wsx chats and this repository's docs: 146 left to right, 15
state, 10 top down, 2 sequence, 1 top to bottom. `measure.py` repeats the first two columns.

| | `mermaid-text` (before) | `lovely-mermaid` (Pi) | Rust original | `mmdflux` 2.6.1 | `merman` 0.12.2 |
|---|---|---|---|---|---|
| fits 80 columns | 30 | 38 | 37 | 14 | 21 |
| fits 120 columns | 96 | 115 | 100 | 35 | 59 |
| tallest drawing, rows | 169 | 49 | 48 | 76 | 65 |
| blocks with a label cut by `…` (of 174) | 0 | 36 | 33 | 0 | 0 |
| refused with a warning | none (has no warnings) | 4 | none (has no warnings) | none | none |
| same drawing as Pi | 0 expected | 174 | 53 | 0 expected | 0 expected |

"0 expected": another layout engine, not compared.

With the top-to-bottom retry, Pi's renderer draws **149 of 174 at 80 columns** (from 38) and 167 at
120 (from 115). The added drawings are 22 rows tall at the median, 47 at most (80 columns); of the 111
added there, 12 have a cut label and 9 an arrow inside a label.

## Sample blocks

Width is the columns the drawing needs; before, it is what `mermaid-text` gave for a budget of 80 / 120.
"Wrong" was judged by eye on the 120-column drawing.

| block | kind | before | wrong before | Pi | wrong in Pi's |
|---|---|---|---|---|---|
| `design/tui-home` | LR labels | 95 / 112 | labels float off their edges | 110 | nothing seen |
| `README.md` | LR labels | 115 / 122 | labels above the wrong run | 137 | one back-edge label is gone |
| `daemon-state-store.md` | LR labels | 107 / 132 | arrow ends inside a box's side | 131 | nothing seen |
| `design/internal-state` | LR | 92 / 114 | arrows start on box corners | 109 | two boxes touch, one edge hard to follow |
| `design/task-cleanup` | LR labels | 93 / 119 | labels far from their edges | 150 | nothing seen |
| `design/client-plugins` | LR labels | 115 / 149 | edges through boxes, crossings | 170 | one label cut, one gone |
| `design/tui-refresh` | TD decisions | 53 / 53 | 73 rows, doubled vertical lines | 40 (47 rows) | two long labels cut |
| `design/scheduler` | TD decisions | 69 / 69 | **169 rows**, two labels written over each other | 60 (49 rows) | long labels cut, one overwritten |
| `design/agent-names` | state | 85 / 94 | labels detached, edges unreadable | 96 | one label cut, one gone |
| `design/model-levels` | state | 82 / 97 | labels detached | 70 | four labels cut |
| `tasks.md` | state | 98 / 107 | labels detached | 54 | labels cut, one pierced by an arrow |
| `secrets.md` | state | 107 / 113 | lines run through boxes | 55 | **three labels run into one another** |
| `design/task-asks` | state | 138 / 138 | labels far from edges | 93 | labels cut, one pierced by an edge |
| `design/task-threads` 1 | state | 91 / 102 | labels detached | 43 | one label cut to `new` |
| `design/task-threads` 2 | state | 160 / 193 | never fits | 59 | labels cut, one overwritten |
| `design/task-threads` 3 | state | 130 / 139 | a label written into a box | 74 | labels cut, two gone |
| `secrets.md` | sequence | 166 / 166 | message lines erase the lifelines' ends | 145 | nothing seen (too wide at 120) |
| a wsx chat | LR subgraph | 79 / 87 | node boxes drawn over the frame, a stray box | 85 | frame title cut |
| a wsx chat | TD, `;` in unquoted labels | 44 / 44 | draws it as meant | refused | mermaid reads `;` as a line end; Pi shows the source |

Pi's drawing is not flawless: where several labelled edges leave one box (state diagrams mostly) it
cuts labels at 28 characters and can write one over another. The full text stays one Enter away
(`▸ mermaid source`). A cap of 60 would cut 6 drawings instead of 22 at 120 columns and fit 6 fewer
(a one-line change to the copied file; the build keeps Pi's 28 unless asked).

## Options

| | cost | gets Pi's drawing | against it |
|---|---|---|---|
| **run `lovely-mermaid` in wsx (QuickJS)** | new `crates/wsx-mermaid`: the built JavaScript as released (228 KB, Apache-2.0) and about 100 lines of Rust; dependency `rquickjs` (MIT, C engine) | yes, 174 of 174 | a JavaScript engine in the binary (the whole stripped test program is 1.6 MB) |
| (a) translate `lovely-mermaid` to Rust | about 6,000 lines of TypeScript to translate; every later release translated again by hand | as close as the translation | most code, most risk |
| (b) the Rust original it was ported from (`xai-org/grok-build`, `mermaid.rs`, Apache-2.0) | one 5,700-line file with its tests, only `ratatui` and `unicode-width`; not on crates.io | no, 53 of 174 | older layout: wider, drops labels without a word, no warnings |
| (b) another crate (`mmdflux`, `merman`, `mermansi`) | one dependency (`mermansi` does not resolve with wsx's `ratatui`) | no | far wider: fits fewer than `mermaid-text` |
| (c) fix `mermaid-text` | changes in someone else's 43,000-line crate | no | its faults are in the layout itself |

Measured for the pick: QuickJS starts in 6 ms and draws a block in 1.6 ms at the median, 6 ms at
most (release build, this Mac). `rquickjs` 0.15 ships bindings for both release targets
(`aarch64` and `x86_64` Apple) and needs Rust 1.87.

## How it works and how it is proved

```mermaid
flowchart TD
  B[mermaid block, the room in columns] --> D[wsx_mermaid render]
  D -->|fits, no warnings| A[the drawing in colour, source link]
  D -->|too wide, flowchart LR or RL| T[draw again top to bottom]
  D -->|too wide, any other| N[link: needs N columns]
  D -->|warnings or no drawing| X[link: diagram not drawn]
  T -->|fits| R[the drawing, drawn top to bottom, source link]
  T -->|too wide| N
```

- `ui/diagram.rs` is the one owner for the chat and the overview. Colours by part, as Pi's: box lines
  muted, edges and titles accent, labels plain. Mermaid `classDef` colours are not applied.
- Mermaid source reaches the engine as a string argument and is never run as code.
- `crates/wsx-mermaid/tests/golden.rs`: this repository's docs blocks, and a few for the other kinds
  and for wide characters, draw as under node (`golden.mjs` writes them). `ui/diagram.rs` tests: each,
  also cut off at every line, ends within the width or at the source link, with no panic.
- A version bump: `scripts/vendor-lovely-mermaid.sh`, then `golden.mjs`.
- Kinds drawn: flowchart, state, sequence, class, ER, pie, mindmap, timeline and git graph. Gantt,
  journey, quadrant, sankey, XY, packet, requirement, architecture and block diagrams, which
  `mermaid-text` also drew, show their source, as in Pi. None is among the 174.
- No time or memory limit on a drawing: the renderer caps nodes, edges and canvas size. Blocks of
  0.2 to 1 MB in eleven shapes took at most 2.4 s and 65 MB; a 1,000,000-character label takes 3.9 s
  (release build, this Mac).

## Binary size

Release `wsx`, bytes (`scripts/package-companion.sh`, both Apple targets, before and after the
change); `wsxd` is the same size.

| | before | after | change |
|---|---|---|---|
| `aarch64` | 29,056,384 | 29,233,488 | +177,104 (0.6%) |
| `x86_64` | 31,091,596 | 31,129,288 | +37,692 (0.1%) |

## Not checked

- pyg's copy: Pi's installed one was the reference (wsx 6913 accepts it).
- A Linux build with `rquickjs`: wsx releases macOS only.
