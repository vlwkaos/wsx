"""One screen of render.mjs's fixture in the built TUI, written as an HTML page of the painted cells.
Arguments: the wsx binary, the project folder, the chat's "<name> (lead)", the columns, the HTML
file, the header's pause words ("" for none) and the screen (chat, tasks, foryou). With MOCK in the
environment (render.mjs `MOCK`) the painted cells are edited into the proposed screen.
"""
import html
import json
import os
import re
import sys
import unicodedata
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

wsx, project, lead, cols, out, paused, screen = sys.argv[1:]
ROWS = 40
MOCK = json.loads(os.environ.get('MOCK', 'null'))
# ^ The proposal drops the items pinned over the composer, one row each: a taller screen less those
# rows is the same screen with older rows above.
PINNED = len(MOCK['mine']) if MOCK and lead.startswith('Rowan') and screen != 'foryou' else 0
# ^ crates/wsx/src/ui/theme.rs
TEXT, MUTED, SUBTLE = (224, 229, 237), (143, 152, 166), (99, 108, 123)
ACCENT, SECONDARY, SUCCESS, WORKING = (102, 153, 255), (184, 140, 240), (88, 190, 112), (137, 220, 158)
YOURS, DONE, BLOCKED, WARNING = (226, 190, 118), (91, 199, 188), (234, 105, 126), (224, 151, 91)


def line_of(row):
    return ''.join(char for char, _ in row)


def put(row, at, words, colour):
    row[at:at + len(words)] = [(char, colour) for char in words]


def swap(row, old, new, colour):
    """`old` in the row becomes `new` in the same cells (padded, or cut to `old`'s width)."""
    at = line_of(row).find(old)
    if at >= 0:
        put(row, at, new[:len(old)].ljust(len(old)), colour)


def yours(word):
    return YOURS if word in ('Your turn', 'Stopped') else MUTED


def propose(inks, fills):
    """The built screen edited into the proposal: one colour, for the owner's turn only."""
    width = len(inks[0])
    blank = [(' ', TEXT)] * width
    if screen == 'foryou':
        body = [[('Showing ', MUTED), ('For you %d' % len(MOCK['mine']), TEXT), ('   All %d   (f)ilter' % (len(MOCK['mine']) + len(MOCK['rest'])), MUTED)], [], [('wsx', TEXT)]]
        for words, task, state, _, age in MOCK['mine']:
            words = ('#%d: ' % task if task else '') + words
            room = width - 22
            words = words if len(words) <= room else words[:room - 1] + '…'
            body.append([('   ', TEXT), (state.ljust(11), yours(state)), (words.ljust(room + 2), TEXT), (age, SUBTLE)])
        for y in range(2, ROWS - 1):
            inks[y], fills[y] = list(blank), [(' ', False, None)] * width
        for y, spans in enumerate(body, 2):
            at = 1
            for text, colour in spans:
                put(inks[y], at, text, colour)
                at += len(text)
        return
    # ^ The column of the rail's right line on a wide screen.
    rail = line_of(inks[1]).find('│') + 1 if width >= 120 else 0
    # ^ The items pinned over the composer go: they are the For you filter of Threads (T).
    pinned = [y for y, row in enumerate(inks) if re.search(r'^ ?(▸| ) (asks you|asks|a\d)  +\S', line_of(row[rail:]))]
    assert len(pinned) == PINNED, (pinned, PINNED)
    for y in reversed(pinned):
        del inks[y], fills[y]
    # ^ The bar beside a question or a post: the chat's own column.
    bar = rail + 1
    failed = False
    for row in inks:
        text = line_of(row)
        for at, (char, colour) in enumerate(row):
            if at == bar and char == '│':
                row[at] = (' ', TEXT)
            elif colour == DONE:
                row[at] = (char, TEXT)
            elif colour in (WORKING, SUCCESS, WARNING, SECONDARY):
                row[at] = (char, MUTED)
        if re.search(r'You +\d\d:\d\d', text):
            swap(row, 'You', 'You', TEXT)
        swap(row, '  warn', '', TEXT)
        if 'asks you ·' in text:
            at = text.index('asks you ·')
            word = 'Stopped' if failed else 'Your turn'
            # ^ The words move with the new one's length, up to a box drawn over the row's end.
            end = next((x for x in range(at, width) if row[x][0] in '┌│└'), width)
            rest = ''.join(char for char, _ in row[at + len('asks you'):end]).rstrip()
            put(row, at, (word + rest)[:end - at].ljust(end - at), MUTED)
            put(row, at, word, YOURS)
        swap(row, 'Needs you: a1', 'Your turn: a1', YOURS)
        counts = '1 question  1 to check  1 approval'
        swap(row, counts, ('%d for you' % len(MOCK['mine'])).rjust(len(counts)), YOURS)
        marks = re.search(r'!\d+ ✓\d+', text)
        if marks:
            swap(row, marks[0], str(len(MOCK['mine'])).rjust(len(marks[0])), YOURS)
        failed = 'why it failed' in text
    if screen == 'tasks':
        top = next(y for y, row in enumerate(inks) if 'Tasks of this chat' in line_of(row))
        left, right = line_of(inks[top]).index('┌') + 1, line_of(inks[top]).index('┐')
        for y, (task, title, state, *_) in enumerate(MOCK['tasks'], top + 1):
            name = ('#%d %s' % (task, title)).ljust(44)
            put(inks[y], left, (name + state).ljust(right - left)[:right - left], TEXT)
            put(inks[y], left + 44, state, yours(state))
            # ^ A wide character under the box's left line would hide it.
            if unicodedata.east_asian_width(inks[y][left - 2][0][:1] or ' ') in 'WF':
                inks[y][left - 2] = (' ', TEXT)
            put(inks[y], left - 1, '│', ACCENT)


def hex_of(colour, plain):
    return '#%02x%02x%02x' % colour if isinstance(colour, tuple) else plain


tui = TuiPty([wsx, 'chat'], project, dict(os.environ), rows=ROWS + PINNED, cols=int(cols))
try:
    tui.wait_text(r'(?s)Falcon.*Rowan|Rowan.*Falcon', 'Home did not list the chats', idle=1)
    listed = tui.text()
    name = lead.split()[0]
    other = 'Rowan' if name == 'Falcon' else 'Falcon'
    if listed.index('· %s' % name) > listed.index('· %s' % other):
        tui.send(b'j')
        tui.wait_text(name, 'Home went away', idle=0.5)
    opened = '· %s' % lead
    if screen == 'foryou':
        tui.send(b'\t')
        tui.wait_text(r'#61\d', 'For you did not list the tasks', idle=1.5)
    else:
        tui.send(b'\r')
        tui.wait_text(re.escape(opened) + r'(?s).*press i to write', 'the chat of %s did not open' % lead, idle=1.5)
        if screen != 'chat':
            tui.send({'tasks': b't', 'threads': b'T'}[screen])
            tui.wait_text({'tasks': r'Reply and thread read', 'threads': r'Threads +\d'}[screen], 'the %s list did not open' % screen, idle=1.5)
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
    if MOCK:
        propose(inks, fills)
    print('\n'.join(line_of(row) for row in inks))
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
            style += ';width:16.86px;overflow:hidden;font-size:16px'  # ^ two cells of the 14px font
        if spans and not covered and spans[-1][0] == style:
            spans[-1][1] += char
        else:
            spans.append([style, char])
    rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
Path(out).write_text(
    '<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
    '<style>pre span{display:inline-block;height:18px;vertical-align:top}</style>'
    '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace;background:#101012">%s</pre>' % '\n'.join(rows))
