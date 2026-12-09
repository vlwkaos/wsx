"""One screen of render.mjs's fixture in the built TUI, written as an HTML page of the painted cells.
Arguments: the wsx binary, the project folder, the chat's "<name> (lead)", the columns, the HTML
file, the header's pause words ("" for none) and the screen (chat, tasks, foryou, threads, thread:
#617's). With MOCK in the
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
# rows is the same screen with older rows above. The approval is a row of its own there.
PINNED = len(MOCK['mine']) + 1 if MOCK and lead.startswith('Rowan') and screen in ('chat', 'tasks') else 0
# ^ crates/wsx/src/ui/theme.rs
TEXT, MUTED, SUBTLE = (224, 229, 237), (143, 152, 166), (99, 108, 123)
ACCENT, SECONDARY, SUCCESS, WORKING = (102, 153, 255), (184, 140, 240), (88, 190, 112), (137, 220, 158)
YOURS, DONE, BLOCKED, WARNING = (226, 190, 118), (91, 199, 188), (234, 105, 126), (224, 151, 91)


def line_of(row):
    return ''.join(char for char, _ in row)


def put(row, at, words, colour):
    # ^ A wide character takes the next cell too.
    cells = [(each, colour) for char in words for each in ([char, ' '] if unicodedata.east_asian_width(char) in 'WF' else [char])]
    row[at:at + len(cells)] = cells


def swap(row, old, new, colour):
    """`old` in the row becomes `new` in the same cells (padded, or cut to `old`'s width)."""
    at = line_of(row).find(old)
    if at >= 0:
        put(row, at, new[:len(old)].ljust(len(old)), colour)


def yours(word):
    return YOURS if word in ('Your turn', 'Stopped') else MUTED


def chip(stage):
    return '[%s]' % stage if stage else ''


def lay(row, at, spans):
    for text, colour in spans:
        put(row, at, text, colour)
        at += len(text)


def lists(inks, fills):
    """For you (its filter on) and a chat's Threads (All): the same rows, drawn whole."""
    width = len(inks[0])
    mine = screen == 'foryou'
    rows = MOCK['mine'] if mine else MOCK['mine'] + MOCK['rest']
    counts = ['For you %d' % len(MOCK['mine']), 'All %d' % (len(MOCK['mine']) + len(MOCK['rest']))]
    head = [('Showing ' if mine else 'Threads   ', MUTED), (counts[0], TEXT if mine else MUTED), ('   ', MUTED), (counts[1], MUTED if mine else TEXT), ('   (f)ilter', MUTED)]
    body = [head, []] + ([[('wsx', TEXT)]] if mine else [])
    for words, task, state, _, age, *stage in rows:
        words = ('#%d: ' % task if task and not words.startswith('#') else '') + words
        mark = chip(stage[0] if stage else None)
        # ^ Under the filter every row is the owner's turn, so only Stopped is said.
        said = '' if mine and state == 'Your turn' else state
        room = width - 14 - len(mark) - 9
        words = words if len(words) <= room else words[:room - 1] + '…'
        body.append([('  ', TEXT), (said.ljust(9 if mine else 13), yours(state)), (words + ' ', TEXT), (mark.ljust(room - len(words) + len(mark)), MUTED), ('  ' + age, MUTED)])
    # ^ A chat's header and its line above stay; the screen below them is drawn.
    top = next((y for y, row in enumerate(inks) if re.match(r' ?Threads +\d', line_of(row))), 2)
    for y in range(top, len(inks) - 1):
        inks[y], fills[y] = [(' ', TEXT)] * width, [(' ', False, None)] * width
    for y, spans in enumerate(body, top):
        lay(inks[y], 1, spans)
    header_counts(inks)


def header_counts(inks):
    """The chat header's counts: one, of the owner's turns."""
    for row in inks[:3]:
        found = re.search(r'(\d+ questions?)?[ \d]*(to check)?[ \d]*(approvals?)$', line_of(row).rstrip())
        if found and found[0].strip():
            words = '%d for you' % len(MOCK['mine'])
            put(row, found.start(), words.rjust(len(found[0]))[-len(found[0]):], YOURS)


def need_rows(inks, fills, rail):
    """A waiting task's row: what to do, then its word, title and step; the note and the files go."""
    titles = {row[1]: row[3] for row in MOCK['mine'] if row[1]}
    y = 0
    while y < len(inks):
        task = re.match(r' ?#(\d+): ', line_of(inks[y][rail:]))
        if task:
            end = next((x for x in range(y + 1, y + 4) if re.match(r' ?(your turn|stopped|Your turn|Stopped) · ', line_of(inks[x][rail:]))), None)
            if end is not None:
                number = int(task[1])
                word = 'Stopped' if number == 619 else 'Your turn'
                for _ in range(y + 1, end):
                    del inks[y + 1], fills[y + 1]
                    inks.insert(0, [(' ', TEXT)] * len(inks[0]))
                    fills.insert(0, [(' ', False, None)] * len(inks[0]))
                    y += 1
                sub = inks[y + 1]
                at = re.search(r'(?i)your turn|stopped', line_of(sub[rail:])).start() + rail
                swap(inks[y], 'stopped: it failed', 'it failed', inks[y][rail + 8][1])
                sub[at:] = [(' ', TEXT)] * (len(sub) - at)
                rest = ' · %s %s' % (titles.get(number, ''), chip(MOCK['stages'].get(str(number))))
                lay(sub, at, [(word, YOURS), (rest[:len(sub) - at - len(word)], MUTED)])
        y += 1


def propose(inks, fills):
    """The built screen edited into the proposal: one colour, for the owner's turn only, and
    one grey."""
    width = len(inks[0])
    if screen in ('foryou', 'threads'):
        lists(inks, fills)
        return
    # ^ The column of the rail's right line on a wide screen.
    rail = line_of(inks[1]).find('│') + 1 if width >= 120 else 0
    # ^ The items pinned over the composer go: they are the For you filter of Threads (T).
    pinned = [y for y, row in enumerate(inks) if re.search(r'^ ?(▸| ) (your turn|stopped|asks|a\d) +[^· ]', line_of(row[rail:]))]
    assert not PINNED or len(pinned) == PINNED, (pinned, PINNED)
    for y in reversed(pinned):
        del inks[y], fills[y]
    header_counts(inks)
    if screen == 'thread':
        for row in inks:
            at = line_of(row).find('› Thread', rail)
            if at >= 0:
                words = [(char, MUTED) for char in ' · #617 %s' % chip(MOCK['stages']['617'])]
                at += len('› Thread')
                gap = line_of(row).index('      ', at)
                row[at:at] = words
                del row[gap + len(words):gap + 2 * len(words)]
                break
    need_rows(inks, fills, rail)
    if screen == 'thread':
        # ^ The ask's words show once, in the ask itself.
        y = next(y for y, row in enumerate(inks) if line_of(row[rail:]).strip().startswith('#617: '))
        del inks[y], fills[y]
        inks.insert(3, [(' ', TEXT)] * width)
        fills.insert(3, [(' ', False, None)] * width)
    # ^ An approval's tag and its thread's bar say the same thing: one line, with the words.
    for row in inks:
        tag = line_of(row).find('Your turn: a1  ')
        if tag >= 0:
            del row[tag:tag + len('Your turn: a1  ')]
            row.extend([(' ', TEXT)] * (width - len(row)))
        bar = re.search(r'↳ (● )?(your turn|lead working|done) · \d+ repl(y|ies) · [^:]+: ', line_of(row))
        if bar:
            at = bar.start()
            rest = line_of(row)[bar.end():].rstrip()
            word = bar[2].capitalize()
            row[at:] = [(' ', TEXT)] * (len(row) - at)
            lay(row, at, [('↳ ', MUTED), (word, yours(word)), ((': ' + rest)[:len(row) - at - 2 - len(word)], MUTED)])
    # ^ The bar beside a question or a post: the chat's own column.
    bar = rail + 1
    for row in inks:
        text = line_of(row)
        for at, (char, colour) in enumerate(row):
            if at == bar and char == '│':
                row[at] = (' ', TEXT)
            elif colour == DONE:
                row[at] = (char, TEXT)
            elif colour in (WORKING, SUCCESS, WARNING, SECONDARY, SUBTLE):
                row[at] = (char, MUTED)
        if re.search(r'You +\d\d:\d\d', text):
            swap(row, 'You', 'You', TEXT)
        swap(row, '  warn', '', TEXT)
        # ^ The role is in the chat's header only: the time moves up to the name.
        head = re.search(r'\w+ \(lead\)  (?=\d\d:\d\d)', text)
        if head:
            name = head[0].split()[0]
            tail = ''.join(char for char, _ in row[head.end():]).rstrip()
            row[head.start() + len(name):] = [(' ', TEXT)] * (len(row) - head.start() - len(name))
            put(row, head.start() + len(name), ('  ' + tail)[:len(row) - head.start() - len(name)], MUTED)
        marks = re.search(r'!\d+ ✓\d+', text)
        if marks:
            swap(row, marks[0], str(len(MOCK['mine'])).rjust(len(marks[0])), YOURS)
    if screen == 'tasks':
        top = next(y for y, row in enumerate(inks) if 'Tasks of this chat' in line_of(row))
        left, right = line_of(inks[top]).index('┌') + 1, line_of(inks[top]).index('┐')
        for y, (task, title, state, stage, *_) in enumerate(MOCK['tasks'], top + 1):
            name = ('#%d %s' % (task, title)).ljust(44)
            put(inks[y], left, (name + state).ljust(right - left)[:right - left], TEXT)
            put(inks[y], left + 44, state, yours(state))
            put(inks[y], left + 44 + 12, chip(stage), MUTED)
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
        if screen == 'thread':
            tui.send(b'T')
            tui.wait_text(r'Threads +\d', 'the Threads list did not open', idle=1.5)
            def selected(text):
                return next((line for line in text.splitlines() if '▸' in line), '')
            for _ in range(8):
                was = selected(tui.text())
                if '#617' in was:
                    break
                tui.send(b'j')
                tui.wait_text(lambda text: selected(text) != was, 'the list did not move', idle=0.5)
            tui.send(b'\r')
            tui.wait_text(r'› Thread ·', 'the thread did not open', idle=1.5)
        elif screen != 'chat':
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
