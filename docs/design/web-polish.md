# Web client polish: one scale, one set of parts

Goal (owner, 2026-12-02): the web client looks generic and its icons and paddings are slightly off.
Take spacing and taste from well-made apps, then change the shared tokens and parts, not single screens.

## References (searched 2026-12-02)

| Reference | What it teaches |
|---|---|
| [Apple HIG, Layout](https://developer.apple.com/design/human-interface-guidelines/layout) | Align leading edges; group by space, shape or a separator, not all three; 44 pt hit areas. |
| [Apple HIG, Icons](https://developer.apple.com/design/human-interface-guidelines/icons) | Center icons optically, not by their box; the adjustments are small but visible. |
| [Material 3 shape scale](https://m3.material.io/styles/shape/corner-radius-scale) ([token values](https://tokencatalog.dev/md3/styles/shape/corner-radius)) | Few radius steps (4, 8, 12, 16, 28, full), each kind of part on one step. |
| [Radix Themes spacing](https://www.radix-ui.com/themes/docs/theme/spacing), [radius](https://www.radix-ui.com/themes/docs/theme/radius) | A 4 px space scale (4, 8, 12, 16, 24…); every radius comes from one factor. |
| [Primer spacing](https://cdn.jsdelivr.net/npm/primer-support@5.0.0/docs/spacing.md) | Base-8 scale with 4 for dense UI; 14 px body text for a dense product. |
| [Concentric radius](https://www.ui-skills.com/playbook/use-concentric-border-radius) ([calculator](https://web-toolbox.dev/en/tools/nested-border-radius-calculator)) | Inner radius = outer radius − padding; the same radius inside and out leaves a wide gap at the corner. |
| [Linear, How we redesigned the Linear UI](https://linear.app/now/how-we-redesigned-the-linear-ui) | Fewer chrome elements, labels and icons aligned on both axes, a theme from three colors (base, accent, contrast). |
| [Telegram, Replies 2.0](https://telegram.org/blog/reply-revolution) | A reply shows the speaker's name in their color; the quote is a part of its own, tapped to jump. |

## Rules

1. **Spacing.** 4, 8, 12, 16 (`space-1`…`space-4`); no other gap. 4 inside a group (name → bubble → tags), 16 between groups (turns), 8 between parts of a control.
2. **One left edge.** Speaker names, muted lines, bubble and quote boxes, and the composer's text all start on the 16 px gutter. The composer's attach icon mirrors Send instead: its glyph's drawn left edge (stroke included) is as far from the card's left edge (8 px) as Send's circle's right edge is from the right. A card that holds controls is outset by its inset (margin 8, padding 8), so its content sits on the gutter too.
3. **Radius in steps of the inset.** 24 (`radius-sheet`: composer, tray, sheets, menus) → 16 (`radius-control`: bubbles, quotes, rows inside a 24 card) → 8 (`radius-key`: tags, chips, tiles, small keys). Each nested surface is one step smaller and 8 in. A circle in a corner sets the outer radius: 8 inset + 16 (half of the 32 send key) = 24.
4. **Keys.** The hit area is always 44 × 44. What is drawn is 32 (`size-key`: send, keys with a box) or 24 (`size-key-sm`: pills, tags). A glyph-only key draws no box.
5. **Icons.** 20 px box, 1.75 stroke, 14 px in pills and tags. A key that starts or ends a row aligns its glyph's ink, not its box, to the edge (`--ink`: back 6, ⋯ 4). These optical offsets are the only off-scale margins; the composer's attach is not one, it mirrors Send (rule 2), and the row's keys (attach's glyph, each pill, Send's circle) have their drawn bottoms on one line, the same gap from the card's inner bottom edge.
6. **Type.** 14 body (`font-size-md`), 12 secondary (`font-size-sm`), 20 screen titles, 16 in fields (iOS zooms a focused field under 16), 11 count badges only. No small caps and no tracking on labels.
7. **Box in a box.** At most one surface around a group. Inside it: rows split by hairlines, or space. The tray is the top of the composer card, not a second card above it. Its rows are not cards.
8. **Focus.** A card's own edge takes the accent. Nothing inside it draws a second ring.
9. **Color.** One accent for "active / yours / working" on every surface. A speaker's color is on their name only, never on a box, bar or tint. The bands of the tray ("Moving", "Waiting") are muted words.
10. **One line where one line fits.** Top row: name, role, then the model, or the typing mark (one dot) in the model's place. A message's time sits on its speaker line.

## Shared parts (step 2 builds these, each once)

| Part | Shape |
|---|---|
| Key | 44 hit, 32 or 24 drawn, ghost or filled; ink-aligned at a row's ends. |
| Pill | 24 high, full-round, icon 14 + count; idle has no box, pressed is raised. |
| Tag | 20 high, radius 8, raised, 12 px; the task chip and the state chip are one part. |
| Quote | Raised box, radius 16 (8 inside a bubble or the composer), the speaker's name in its color, text under it, 2 lines at most. The lead-to-lead talk, the reply over the field and the quote in a sent message use it. No accent bar. |
| Composer card | Surface, hairline, radius 24, padding 8, margin 8. In order: tray, attachments, field, row (attach, pills, send). |
| Tile | Attachment: 48 high, radius 8, 8 apart; its remove key is a 20 circle inside the top-right corner (44 hit). |

## Token changes (`themes/default/theme.toml`)

| Token | Now | New |
|---|---|---|
| `font-size-md` | 15 | 14 |
| `font-size-sm` | 13 | 12 |
| `font-size-label` | 12 | deleted (uses `font-size-sm`) |
| `font-size-title` | 22 | 20 |
| `line-height-prose` | 1.55 | 1.5 |
| `size-bar` | 48 | 44 |
| `size-key` | 36 | 32 |
| `size-key-sm` | 28 | 24 |
| `radius-sheet` | 16 (the composer drew 32) | 24 |
| `radius-control` | 16 | 16 |
| `radius-key` | 10 | 8 |
| `radius-key-sm` | 8 | deleted (uses `radius-key`) |
| `tracking-label` | 0.06em | deleted |

## Mockups at 390 px: the real client (left) and the proposal (right)

The left side of each is a capture of the real client from the `web` scenario fixture (2026-12-01).
The right side is a static page (`web-polish/*.html`, `mock.css` holds the proposed tokens), rendered and
design-linted by `node docs/design/web-polish/render.mjs` (0 errors on each page).

**Tray and composer, empty.** One card, a plain "Tasks" heading, muted bands, rows split by hairlines; no row is cut.

![Tray](web-polish/tray.png)

**Composer, focused, two attachments.** One accent edge; tiles 8 apart with the remove key on their corner; attach glyph and text on the gutter.

![Attachments](web-polish/attach.png)

**Top row while the lead writes.** The mark (one dot since task 650; three dots in the picture) sits after "lead" on the one line.

![Typing](web-polish/typing.png)

**Lead-to-lead talk.** A rounded quote, the other lead's name in its color, a chevron in place of "Show".

![Talk, dark](web-polish/talk.png)

![Talk, light](web-polish/talk-light.png)

## Step 2

Files: `crates/wsx-web/web/themes/default/theme.toml`, `app.css`, the parts in `ui.js`, `bubbles.js`
(`TalkLine`, `Dots`), `tasks.js` (tray, top row), `chat.js` (composer), `docs/web-themes.md`, `docs/web-client*.md`.
Delete the rules the scale makes unneeded: `.fold.talk` border colors, the composer's inner `.composer-row` box and
its `:focus-within` ring, the attach icon's `margin-left` patch, `.chips` gaps, `radius-key-sm` and `font-size-label` uses.
Proof: `wsx task check-run web`, the design lint, and captures at 390 and 1280 in both schemes of each changed screen.
