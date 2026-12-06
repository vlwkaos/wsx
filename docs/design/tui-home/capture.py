"""The pictures of README.md: today's TUI screens, real, from a fixture wsx of its own under
.work/tui-home, in a private PTY (scripts/tui_pty.py), at 80 and 160 columns. The proposed Home and
For you are drawn by `mock.py` over the same fixture's rows; no product file changes.
    cargo build -p wsx -p wsx-daemon && python3 -B docs/design/tui-home/capture.py
Inside a task boundary Chrome cannot start its own sandbox: it runs with --no-sandbox.
"""
import html
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

root = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(root / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

here = Path(__file__).resolve().parent
work = root / '.work/tui-home'
fixture = work / 'f'
wsx = root / 'target/debug/wsx'
QUIT = b'\x01q'

shutil.rmtree(fixture, ignore_errors=True)
home, wsx_home, bin_dir = fixture / 'h', fixture / 'w', fixture / 'bin'
for folder in (home, bin_dir, wsx_home / 'config/web', wsx_home / 'state'):
    folder.mkdir(parents=True, mode=0o700)
env = {
    'HOME': str(home), 'WSX_HOME': str(wsx_home), 'WSX_SOCKET': str(wsx_home / 'state/wsx.sock'),
    'WSX_DAEMON_BIN': str(root / 'target/debug/wsxd'), 'WSX_EXIT_WITH_PID': str(os.getpid()),
    'PATH': '%s:/usr/bin:/bin:/usr/sbin:/sbin' % bin_dir, 'SHELL': '/bin/sh', 'TERM': 'xterm-256color',
    'LANG': 'en_US.UTF-8', 'GIT_CEILING_DIRECTORIES': str(fixture),
}
# ^ No real agent may start from the fixture.
(bin_dir / 'claude').write_text('#!/bin/sh\nexec python3 %s "$@"\n' % (root / 'scripts/fake-claude-stream.py'))
(bin_dir / 'claude').chmod(0o755)

projects = []
for name in ('wsx', 'webapp'):
    folder = fixture / name
    folder.mkdir()
    git = lambda *argv: subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', *argv],
                                       cwd=folder, env=env, check=True, capture_output=True)
    git('init', '-q', '-b', 'main')
    (folder / 'wsx.config.yml').write_text('tasks: {}\n')
    git('add', '.')
    git('commit', '-q', '-m', 'start')
    projects.append((name, folder))
(wsx_home / 'config/config-v2.toml').write_text('resume_agents_on_restore = false\n' + ''.join(
    '[[projects]]\nname = "%s"\npath = %s\n' % (name, json.dumps(str(folder))) for name, folder in projects))


def cli(*argv):
    return subprocess.run([str(wsx), *argv], cwd=projects[0][1], env=env, check=True, capture_output=True, text=True).stdout


for chat, project in (('wsx', 'wsx'), ('lead-set-limits', 'wsx'), ('webapp', 'webapp'), ('release', 'webapp')):
    cli('chat', 'new', chat, '-p', project)
cli('chat', 'rename', 'lead-set-limits', 'Disk limits')
chats = wsx_home / 'state/tasks/chats'
GOALS = {'lead-set-limits': 'Every tuning number is a setting a lead can change', 'release': 'Ship the signup page this week'}
for chat, goal in GOALS.items():
    (chats / chat / 'goal.md').write_text(goal)

now = int(time.time() * 1000)


def log(chat, entries):
    with open(chats / chat / 'log.jsonl', 'a') as out:
        for minutes, entry in entries:
            out.write(json.dumps({**entry, 'unix_ms': now - minutes * 60_000}) + '\n')


owner = lambda i, text: {'kind': 'message', 'id': i, 'from': 'owner', 'text': text}
reply = lambda i, to, text: {'kind': 'reply', 'id': i, 'to': [to], 'text': text, 'quiet': False}
delivered = lambda i: {'kind': 'delivered', 'ids': [i]}
log('release', [(200, owner(41, 'When can the signup page ship?')), (200, delivered(41)),
                (196, reply(42, 41, 'Friday, once the form check passes.'))])
log('webapp', [(95, owner(31, 'Is the signup page up?')), (95, delivered(31)),
               (92, reply(32, 31, 'Yes. The signup page is live and its form check passes.'))])
log('lead-set-limits', [(48, owner(11, 'Make the free-disk reclaim limit something a lead can change.')), (48, delivered(11)),
                        (46, reply(12, 11, 'On it. One task: a lead-settable key with a 10 GB default.')),
                        (9, owner(14, 'Anything left on it?')), (9, delivered(14)),
                        (8, reply(15, 14, 'Nothing. `tasks.minFreeGb` stays its own key.'))])
log('wsx', [(30, owner(1, 'Can every chat have a name I can remember?')), (30, delivered(1)),
           (28, reply(2, 1, 'Yes. Each chat gets a one-word name when it is made, and keeps it across restarts.'))])


def grid(tui):
    """The screen's cells as rows of [char, colour, filled]."""
    return [[[char, colour, filled] for (char, colour), (_, _, filled) in zip(inks, fills)]
            for inks, fills in zip(tui.cells(colors=True), tui.cells())]


def paint(cells, out):
    """Rows of [char, colour, filled] as an HTML page."""
    rows = []
    for line in cells:
        inks = [(char, colour) for char, colour, _ in line]
        fills = [(0, 0, filled) for _, _, filled in line]
        spans = []
        for (char, colour), (_, _, filled) in zip(inks, fills):
            ink = '#%02x%02x%02x' % colour if colour else '#d0d0d0'
            style = 'color:%s%s' % (ink, ';background:#7aa2f7' if filled else '')
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    Path(out).write_text('<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
                         '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace">%s</pre>' % '\n'.join(rows))


def shoot(name, cols, rows, steps):
    """Run the TUI, send each (wait regex, keys), write the last screen as <name>-<cols>.html."""
    tui = TuiPty([str(wsx)], projects[0][1], dict(env), rows=rows, cols=cols)
    try:
        for found, keys in steps:
            tui.wait_text(found, '%s: %r not shown' % (name, found), 30, idle=0.5)
            if keys:
                tui.send(keys)
        time.sleep(0.6)
        paint(grid(tui), work / ('%s-%d.html' % (name, cols)))
    finally:
        tui.close(QUIT)


# ^ The proposed screens: drawn over the cells, in the TUI's colours (ui/theme.rs). No product code draws them.
TEXT, MUTED, SUBTLE, ACCENT = (224, 229, 237), (143, 152, 166), (99, 108, 123), (102, 153, 255)
GREEN, AMBER, RED, TEAL = (88, 190, 112), (226, 190, 118), (234, 105, 126), (91, 199, 188)
ROWS = 34


def blank(cols):
    return [[[' ', None, False] for _ in range(cols)] for _ in range(ROWS)]


def put(cells, row, col, text, ink=TEXT, filled=False, width=None):
    """Write `text` at row/col, clipped to `width` columns with an ellipsis."""
    limit = len(cells[row]) - col if width is None else min(width, len(cells[row]) - col)
    if len(text) > limit:
        text = text[:max(limit - 1, 0)] + '\u2026'
    for i, char in enumerate(text):
        cells[row][col + i] = [char, ink, filled]


def fill(cells, row, col, width, filled=True):
    for i in range(col, col + width):
        cells[row][i][2] = filled
        if filled and cells[row][i][0] != ' ':
            cells[row][i][1] = TEXT


def right(cells, row, text, ink=MUTED, margin=1):
    put(cells, row, len(cells[row]) - margin - len(text), text, ink)


def tabs(cells, current):
    """Row 0 of the three lead-mode screens."""
    col = 0
    for name, count in (('Home', ''), ('For you', ' 3'), ('Sessions', '')):
        label = ' %s%s ' % (name, count)
        put(cells, 0, col, label, TEXT, filled=name == current)
        if count and name != current:
            put(cells, 0, col + 1 + len(name) + 1, count.strip(), AMBER)
        col += len(label) + 1


def footer(cells, badge, hints):
    last = ROWS - 1
    for i in range(len(cells[last])):
        cells[last][i] = [' ', None, False]
    put(cells, last, 0, ' %s ' % badge, TEXT, filled=True)
    put(cells, last, len(badge) + 3, hints, MUTED)
    right(cells, last, 'v0.43.0', SUBTLE, 2)


# Home's rows: what `task::chats::open_rows` gives every project, newest first (the web's Home rows).
# (name, projects, time, marks, message line, ink of the message line, asks)
HOME = [
    ('Disk limits', 'wsx', '8m', '', 'Nothing. `tasks.minFreeGb` stays its own key.', MUTED, False),
    ('wsx', '', '28m', '\u25c6 1', 'Yes. Each chat gets a one-word name when it is made, and keeps it across restarts.', MUTED, False),
    ('webapp', '', '1h', '', 'Yes. The signup page is live and its form check passes.', MUTED, False),
    ('release', 'webapp', '3h', '? 1', 'Asks: ship the signup page on Friday or on Monday?', AMBER, True),
]


def home(cols):
    cells = blank(cols)
    tabs(cells, 'Home')
    row = 2
    for index, (name, projects, when, marks, line, ink, asks) in enumerate(HOME):
        selected = index == 0
        put(cells, row, 1, '\u25b8' if selected else ' ', ACCENT)
        put(cells, row, 3, name, AMBER if asks else TEXT)
        if projects:
            put(cells, row, 4 + len(name), '\u00b7 ' + projects, SUBTLE)
        right(cells, row, when, SUBTLE)
        if marks:
            right(cells, row, marks, AMBER, margin=len(when) + 3)
        put(cells, row + 1, 3, line, ink, width=cols - 5)
        if selected:
            for r in (row, row + 1):
                fill(cells, r, 0, cols)
        row += 3 if False else 2
    footer(cells, 'HOME', '(j/k)move (enter)open (n)ew (x)dismiss (tab)next (?)' if cols < 100 else
           '(j/k)move (enter)open chat (n)ew chat (x)dismiss (tab)For you (t)sessions (u)sage (?)help')
    return cells


# For you: a band per chat, the rows `needs::for_you` gives, with the keys the chat shows for each.
FOR_YOU = [
    ('release', 'webapp', [('?', AMBER, 'Ship the signup page on Friday or on Monday?', '(r)eply (d)ismiss')]),
    ('webapp', '', [('\u25c6', TEAL, 'To check: the signup form on a phone', '(p)ass (f)ail (r)eply (x)skip')]),
    ('wsx', '', [('!', RED, 'Approval: git push origin wsx/t593', '(y)es (n)o'),
                 ('\u25c6', TEAL, 'To check: the agent names in the TUI', '(p)ass (f)ail (r)eply (x)skip')]),
]


def for_you(cols):
    cells = blank(cols)
    tabs(cells, 'For you')
    row, first = 2, True
    for name, projects, items in FOR_YOU:
        put(cells, row, 1, name, TEXT)
        if projects:
            put(cells, row, 2 + len(name), '\u00b7 ' + projects, SUBTLE)
        row += 1
        for mark, ink, text, keys in items:
            put(cells, row, 3, mark, ink)
            if cols >= 100:
                put(cells, row, 5, text, TEXT, width=cols - 8 - len(keys) - 2)
                right(cells, row, keys, MUTED)
            else:
                put(cells, row, 5, text, TEXT, width=cols - 6)
                put(cells, row + 1, 5, keys, MUTED)
                row += 1
            if first:
                for r in range(row - (1 if cols < 100 else 0), row + 1):
                    fill(cells, r, 0, cols)
                first = False
            row += 1
        row += 1
    footer(cells, 'FOR YOU', '(j/k)move (enter)open at item (tab)Sessions (?)help' if cols < 100 else
           '(j/k)move (enter)open the chat at the item  the keys of the row  (tab)Sessions (t)home (?)help')
    return cells


def sessions(base):
    """The real workspace with the tab row on top: its blank row under the group chips makes room."""
    cells = [list(map(list, line)) for line in base]
    cells = [[[' ', None, False] for _ in cells[0]]] + cells[:-2] + cells[-1:]
    tabs(cells, 'Sessions')
    put(cells, ROWS - 1, 12, '(t)home', MUTED)
    return cells


def chat(base, cols):
    """The real chat with a back row, the rail of every open chat, and the chat's tasks."""
    cells = [list(map(list, line)) for line in base]
    for i in range(len(cells[0])):
        cells[0][i] = [' ', None, False]
    put(cells, 0, 0, '\u2039 Home', ACCENT)
    if cols >= 130:
        for r in range(1, 9):
            put(cells, r, 0, ' ' * 22)
        put(cells, 1, 0, 'Chats', SUBTLE)
        for r, (name, marks) in enumerate((('wsx', '\u25c6 1'), ('Disk limits', ''), ('webapp', ''), ('release', '? 1')), 3):
            put(cells, r, 0, '\u25b8' if r == 3 else ' ', ACCENT)
            put(cells, r, 2, name, TEXT if r == 3 else MUTED)
            if marks:
                put(cells, r, 21 - len(marks), marks, AMBER if '?' in marks else TEAL)
        put(cells, 8, 0, '  For you', MUTED)
        put(cells, 8, 14, '3', AMBER)
    tasks = [('#593', 'A name for every chat\'s agent', 'waits for you \u00b7 4m', AMBER),
             ('#588', 'The @ and # lists, two lines', 'working \u00b7 6m', GREEN),
             ('#571', 'A free-disk limit any lead can set', 'ready \u00b7 landing next', TEAL)]
    if cols >= 120:
        left = cols - 42
        for r in range(1, ROWS - 3):
            put(cells, r, left, ' ' * 42)
            put(cells, r, left, '\u2502', SUBTLE)
        put(cells, 1, left + 2, 'Tasks of this chat', SUBTLE)
        for i, (number, title, state, ink) in enumerate(tasks):
            put(cells, 3 + i * 3, left + 2, number, SUBTLE)
            put(cells, 3 + i * 3, left + 7, title, TEXT, width=34)
            put(cells, 4 + i * 3, left + 7, state, ink)
        put(cells, 13, left + 2, '(t) pick, Enter detail', SUBTLE)
    else:
        row = 2
        put(cells, row, 0, ' ' * cols)
        put(cells, row, 1, '3 tasks', SUBTLE)
        put(cells, row, 10, '#593 waits for you', AMBER)
        put(cells, row, 29, '#588 working', GREEN)
        right(cells, row, '(t)asks', MUTED)
    last = ROWS - 1
    hints = '(i)message (/)find (t)asks (o)verview (m)edia Esc: Home ^g chats (?)help'
    for i in range(cols):
        cells[last][i] = [' ', None, False]
    put(cells, last, 0, ' CHAT ', TEXT, filled=True)
    put(cells, last, 7, hints if cols >= 100 else '(i)msg (/)find (t)asks Esc: Home (?)', MUTED)
    right(cells, last, 'v0.43.0', SUBTLE, 2)
    return cells


def tasks_of_chat(cols):
    """`t` in a chat: its tasks, the list the web's chat shows; Enter is the task's detail."""
    cells = blank(cols)
    put(cells, 0, 0, '\u2039 wsx', ACCENT)
    put(cells, 0, 8, 'Tasks of this chat', SUBTLE)
    for i, (number, title, state, ink) in enumerate((
            ('#593', 'A name for every chat\'s agent', 'waits for you \u00b7 4m', AMBER),
            ('#588', 'The @ and # lists, two lines', 'working \u00b7 6m', GREEN),
            ('#571', 'A free-disk limit any lead can set', 'ready \u00b7 landing next', TEAL))):
        r = 2 + i * 2
        put(cells, r, 1, '\u25b8' if i == 0 else ' ', ACCENT)
        put(cells, r, 3, number, SUBTLE)
        put(cells, r, 8, title, TEXT, width=cols - 30)
        right(cells, r, state, ink)
        if i == 0:
            fill(cells, r, 0, cols)
    footer(cells, 'TASKS', '(j/k)move (enter)detail (S)hell Esc: chat (?)help')
    return cells


if __name__ == '__main__':
    for cols in (80, 160):
        shoot('today-sessions', cols, ROWS, [('webapp', None)])
        shoot('today-tasks', cols, ROWS, [('webapp', 't')])
        shoot('today-chat', cols, ROWS, [('webapp', 't'), (r'\(m\)', 'm')])
    # ^ The real workspace and chat are the bases of the proposed Sessions and chat screens.
    for cols in (80, 160):
        page = lambda name: work / ('%s-%d.html' % (name, cols))
        tui = TuiPty([str(wsx)], projects[0][1], dict(env), rows=ROWS, cols=cols)
        try:
            tui.wait_text('webapp', 'workspace not shown', 30, idle=0.5)
            time.sleep(0.5)
            base_sessions = grid(tui)
            tui.send('t')
            tui.wait_text(r'\(m\)', 'tasks not shown', 30, idle=0.5)
            tui.send('m')
            tui.wait_text('Can every chat', 'chat not shown', 30, idle=0.5)
            time.sleep(0.5)
            base_chat = grid(tui)
        finally:
            tui.close(QUIT)
        paint(home(cols), page('home'))
        paint(for_you(cols), page('for-you'))
        paint(sessions(base_sessions), page('sessions'))
        paint(chat(base_chat, cols), page('chat'))
        paint(tasks_of_chat(cols), page('chat-tasks'))
    chrome = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
    for page in sorted(work.glob('*.html')):
        cols = int(page.stem.rsplit('-', 1)[1])
        subprocess.run([chrome, '--headless=new', '--no-sandbox', '--disable-gpu', '--hide-scrollbars',
                        '--window-size=%d,%d' % (cols * 8.45 + 30, ROWS * 18 + 30),
                        '--screenshot=%s' % (here / (page.stem + '.png')), 'file://%s' % page],
                       check=True, capture_output=True)
    print(sorted(p.name for p in here.glob('*.png')))
