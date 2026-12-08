"""One chat of render.mjs's fixture in the built TUI, written as an HTML page of the painted cells.
Arguments: the wsx binary, the project folder, the chat's "<name> (lead)", the columns, the HTML
file, and the header's pause words ("" for none): the mockup writes them over the agent's name.
"""
import html
import os
import re
import sys
import unicodedata
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

wsx, project, lead, cols, out, paused = sys.argv[1:]
ROWS = 40


def hex_of(colour, plain):
    return '#%02x%02x%02x' % colour if isinstance(colour, tuple) else plain


tui = TuiPty([wsx, 'chat'], project, dict(os.environ), rows=ROWS, cols=int(cols))
try:
    tui.wait_text(r'(?s)Falcon.*Rowan|Rowan.*Falcon', 'Home did not list the chats', idle=1)
    listed = tui.text()
    name = lead.split()[0]
    other = 'Rowan' if name == 'Falcon' else 'Falcon'
    if listed.index('· %s' % name) > listed.index('· %s' % other):
        tui.send(b'j')
        tui.wait_text(name, 'Home went away', idle=0.5)
    tui.send(b'\r')
    opened = '· %s' % lead
    tui.wait_text(re.escape(opened) + r'(?s).*press i to write', 'the chat of %s did not open' % lead, idle=1.5)
    inks = [list(row) for row in tui.cells(colors=True)]
    fills = [list(row) for row in tui.cells()]
    if paused:
        y, row = next((y, row) for y, row in enumerate(tui.text().splitlines()) if opened in row)
        at = row.index(opened) + len(opened)
        colour = inks[y][at - 1][1]
        words = ' · %s' % paused
        for x in range(at, len(inks[y])):
            char = words[x - at] if x - at < len(words) else ' '
            inks[y][x] = (char, colour)
        # ^ The fixture runs no lead; a paused one runs, so its "is not running" line goes.
        for below, text in enumerate(tui.text().splitlines()):
            start = text.find('%s is not running' % lead)
            if start >= 0:
                inks[below][start:] = [(' ', colour)] * (len(inks[below]) - start)
    print(tui.text())
finally:
    tui.close(b'\x01q')

rows = []
for line_inks, line_fills in zip(inks, fills):
    spans = []
    covered = False
    for (char, colour), (_, bold, fill) in zip(line_inks, line_fills):
        # ^ A wide character takes its cell and the next: one box two cells wide.
        if covered:
            covered = False
            continue
        covered = unicodedata.east_asian_width(char[:1] or ' ') in 'WF'
        style = 'color:%s%s%s' % (hex_of(colour, '#d0d0d0'), ';font-weight:bold' if bold else '',
                                  ';background:%s' % hex_of(fill, '#6699ff') if fill else '')
        if covered:
            style += ';width:2ch;overflow:hidden;font-size:16px'
        if spans and not covered and spans[-1][0] == style:
            spans[-1][1] += char
        else:
            spans.append([style, char])
    rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
Path(out).write_text(
    '<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
    '<style>pre span{display:inline-block;height:18px;vertical-align:top}</style>'
    '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace;background:#101012">%s</pre>' % '\n'.join(rows))
