"""The built TUI over render.mjs's fixture: `wsx chat`'s Home and a chat's `@` list at 80 columns,
each written as an HTML page of the painted cells. render.mjs runs it (`render.mjs tui`).
Arguments: the wsx binary, the project folder, the HTML files of Home and of the list.
With one HTML file (`render.mjs rename`): the rename popup as built, beside the options of README.md
"Rename, three options" painted over the same screen (mockups, not the build).
"""
import html
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

wsx, project, home_page, *rest = sys.argv[1:]
at_page = rest[0] if rest else None


def hex_of(colour, plain):
    return '#%02x%02x%02x' % colour if isinstance(colour, tuple) else plain


def pre(inks_grid, fills_grid):
    rows = []
    for inks, fills in zip(inks_grid, fills_grid):
        spans = []
        for (char, colour), (_, bold, fill) in zip(inks, fills):
            style = 'color:%s%s%s' % (hex_of(colour, '#d0d0d0'), ';font-weight:bold' if bold else '',
                                      ';background:%s' % hex_of(fill, '#6699ff') if fill else '')
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    return '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace;background:#101012">%s</pre>' % '\n'.join(rows)


def write(out, body=None):
    Path(out).write_text(
        '<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
        # ^ A terminal fills a cell's whole height: so does a span, or two filled lines show a gap.
        '<style>pre span{display:inline-block;height:18px;vertical-align:top}</style>'
        + (body or pre(tui.cells(colors=True), tui.cells())))


def popup(title, fields, hints):
    """The screen's rename popup painted again with `title`, a line per field and `hints`, in the
    colours of the built one."""
    inks, fills = [list(row) for row in tui.cells(colors=True)], [list(row) for row in tui.cells()]
    rows = tui.text().splitlines()
    top = next(y for y, row in enumerate(rows) if '┌ Rename' in row)
    left, right = rows[top].index('┌'), rows[top].index('┐')
    under = rows[top + 2]
    border, name = inks[top][left][1], inks[top][left + 2][1]
    text = inks[top + 1][left + 1][1]
    strong, muted = inks[top + 2][under.index('Enter')][1], inks[top + 2][under.index('empty')][1]
    width = right - left - 1

    def put(y, parts):
        x = left
        for chars, colour in parts:
            for char in chars:
                inks[y][x], fills[y][x] = (char, colour), (char, False, fills[top][left][2])
                x += 1

    put(top, [('┌', border), (title, name), ('─' * (width - len(title)), border), ('┐', border)])
    for line, field in enumerate(fields, 1):
        put(top + line, [('│', border), (field.ljust(width), text), ('│', border)])
    bottom = top + len(fields) + 1
    put(bottom, [('└', border), ('─' * (width - len(hints) - 1), border), (hints[:11], strong), (hints[11:] + ' ', muted), ('┘', border)])
    return pre(inks, fills)


def rename_options(out):
    one = ' Enter save  empty clears  Esc cancel'
    two = ' Enter save  Tab next  empty clears  Esc cancel'
    tui.send(b'j')
    tui.send(b'R')
    tui.wait_text(r'Rename lead-set-limits', 'R opened no rename popup', idle=1)
    shown = [('Today: R (the chat name only)', pre(tui.cells(colors=True), tui.cells())), None,
             ('A and B: R, one popup for both names', popup(' Rename chat and lead ', ['name: Disk limits', 'lead: Otter'], two)),
             ('A and B: R on the main chat', popup(' Rename lead ', ['lead: Juniper'], one)),
             ('C: R renames the chat, L the lead', popup(' Rename lead ', ['lead: Otter'], one))]
    # ^ Esc alone: a key sent with it reads as Alt and the key.
    tui.send(b'\x1b')
    tui.wait_text(r'(?s)\A(?!.*┌ Rename)', 'Esc left the popup', idle=1)
    tui.send(b'j')
    tui.send(b'R')
    tui.wait_text(r'is named by its project', 'R on the main chat did not say why', idle=1)
    shown[1] = ('Today: R on the main chat (refused)', pre(tui.cells(colors=True), tui.cells()))
    write(out, '<div id="all" style="display:inline-grid;grid-template-columns:auto auto;gap:16px;padding:16px;background:#3a3a40">%s</div>' % ''.join(
        '<figure style="margin:0;color:#fff;font:15px -apple-system,sans-serif"><figcaption style="padding:0 0 6px">%s</figcaption>%s</figure>' % item for item in shown))


def contrast(one, other):
    """WCAG contrast of two RGB colours."""
    def light(colour):
        parts = (part / 255 for part in colour)
        r, g, b = (part / 12.92 if part <= 0.04045 else ((part + 0.055) / 1.055) ** 2.4 for part in parts)
        return 0.2126 * r + 0.7152 * g + 0.0722 * b
    high, low = sorted((light(one), light(other)), reverse=True)
    return (high + 0.05) / (low + 0.05)


def look(entry, chosen):
    """An entry's name and lead: the lead is dimmer, the chosen entry is one colour on its fill, and
    each passes 4.5:1 (on the picture's page colour where the cell has no fill of its own)."""
    y, row = next((y, row) for y, row in enumerate(tui.text().splitlines()) if entry in row)
    at = [row.index(entry), row.index(entry) + entry.index('·') + 2]
    name, lead = (tui.cells(colors=True)[y][x][1] for x in at)
    fills = [tui.cells()[y][x][2] for x in at]
    behind = fills[0] or (0x10, 0x10, 0x12)
    ratios = [contrast(name, behind), contrast(lead, behind)]
    assert (name == lead and fills[0] and fills[0] == fills[1]) if chosen else (ratios[1] < ratios[0] and not any(fills)), (entry, name, lead, fills)
    assert min(ratios) >= 4.5, (entry, ratios)
    print('  %s: name %.1f:1, lead %.1f:1 on %s' % ('highlighted' if chosen else 'plain', *ratios, '#%02x%02x%02x' % behind))


tui = TuiPty([wsx, 'chat'], project, dict(os.environ), rows=14, cols=80)
try:
    tui.wait_text(r'Juniper', 'Home did not list the chats', idle=1)
    if not at_page:
        rename_options(home_page)
        sys.exit(0)
    write(home_page)
    # ^ Open the first row's chat, write a message line and ask for the other chats.
    tui.send(b'\r')
    tui.wait_text(r'press i to write a message', 'the chat did not open', idle=1)
    tui.send(b'i')
    tui.send(b'@')
    tui.wait_text(r'Disk limits · Otter', 'the @ list names no agent', idle=1)
    for line in ('Disk limits · Otter', 'wsx · Juniper', 'webapp · Basalt'):
        row = next((row.strip() for row in tui.text().splitlines() if line in row), None)
        assert row, 'the @ list has no entry %r:\n%s' % (line, tui.text())
        print('terminal @ entry: %s' % ' '.join(row.split()))
        look(line, chosen=line.startswith('Disk limits'))
    write(at_page)
finally:
    tui.close(b'\x01q')
