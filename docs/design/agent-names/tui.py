"""The real TUI over render.mjs's fixture: `wsx chat`'s Home at 80 columns as it is, and as the
redraw draws it, each written as an HTML page of the painted cells. render.mjs runs it (`render.mjs tui`) from the built wsx binary.
Arguments: the wsx binary, the project folder, the two HTML files to write.
"""
import html
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

wsx, project, home_now_file, home_file = sys.argv[1:]
LEADS = {'web-polish': 'Fennel', 'Disk limits': 'Otter', 'wsx': 'Juniper', 'webapp': 'Basalt'}
SUBTLE, MUTED, TEXT = '#636c7b', '#8f98a6', '#e0e5ed'
# ^ The colours of crates/wsx/src/ui/theme.rs: TEXT_SUBTLE, TEXT_MUTED, TEXT.
SELECTED, ACCENT = '#242b37', '#6699ff'
# ^ ROW_SELECTED, the session list's selection (`theme::selected_row`); ACCENT, the mode badge.


def write(out, drawn=None):
    rows, screen = [], tui.cells()
    for at, (inks, fills) in enumerate(zip(tui.cells(colors=True), screen)):
        if drawn and at in drawn:
            rows.append(''.join('<span style="color:%s%s%s">%s</span>' % (ink, ';font-weight:bold' if bold else '', ';background:%s' % SELECTED if fill else '', html.escape(text))
                                for ink, bold, text, fill in drawn[at]))
            continue
        spans = []
        for (char, colour), (_, _, filled) in zip(inks, fills):
            ink = '#%02x%02x%02x' % colour if colour else '#d0d0d0'
            # ^ The screen keeps only whether a cell is filled, not the fill's colour: the tabs' line and
            # the mode badge's are filled with the accent, a list row with the selection's.
            fill = ACCENT if at in (0, len(screen) - 1) else SELECTED
            style = 'color:%s%s' % (ink, ';background:%s' % fill if filled else '')
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    Path(out).write_text(
        '<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
        # ^ A terminal fills a cell's whole height: so does a span, or two filled lines show a gap.
        '<style>pre span{display:inline-block;height:18px;vertical-align:top}</style>'
        '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace">%s</pre>' % '\n'.join(rows))


def mock_home(width=80):
    """Home as the redraw draws it: the screen's own rows read for each chat (name, mark, time, status),
    written back as two lines: `name · Lead`, the mark and the time on the right; then `project · status`
    in one muted line cut with an ellipsis. A drawing of the TUI, not a build: the TUI has no lead yet."""
    lines = tui.text().split('\n')
    drawn, at = {}, 0
    while at < len(lines) - 1:
        first = re.match(r'^ (\S.*?)(?: (private))?(?: · (.+?))?\s+(\d+[mhd]|now)\s*$', lines[at])
        if not first or not lines[at + 1].startswith('   '):
            at += 1
            continue
        name, private, projects, when = first.groups()
        status = lines[at + 1].strip()
        rest = ('%s · ' % projects if projects else '') + status
        fill = not drawn  # the first chat is the selected one: one block, both lines, indent included
        left = [(TEXT, True, name, fill), (MUTED, False, ' · ' + LEADS[name], fill)]
        if private:
            left.append((SUBTLE, False, ' private', fill))
        block = width - 3  # the row's width as the screen paints it, after the one-cell margin
        pad = block - sum(len(part[2]) for part in left) - len(when)
        drawn[at] = [(TEXT, False, ' ', False)] + left + [(TEXT, False, ' ' * pad, fill), (SUBTLE, False, when, fill)]
        room = block - 2
        cut = rest if len(rest) <= room else rest[:room - 1] + '…'
        drawn[at + 1] = [(TEXT, False, ' ', False), (MUTED, False, ('  ' + cut).ljust(block), fill)]
        at += 2
    return drawn


tui = TuiPty([wsx, 'chat'], project, dict(os.environ), rows=14, cols=80)
try:
    tui.wait_text(r'wsx', 'Home did not list the chats', idle=1)
    write(home_now_file)
    write(home_file, mock_home())
finally:
    tui.close(b'\x01q')
