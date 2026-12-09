"""The terminal pictures of README.md: the real `wsx chat` screens (the fixture and the screen reader of
docs/design/tui-home/capture.py, imported by path) with the changes of a private chat drawn over the chat's pane.
    cargo build -p wsx -p wsx-daemon && python3 -B docs/design/private-copy/capture.py
The words and keys of the changes row, the files view and the prompts are mockups; the frame, the colours and the footer are the build's.
Inside a task boundary Chrome cannot start its own sandbox: it runs with --no-sandbox.
"""
import subprocess
import sys
import time
from pathlib import Path

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'tui-home'))
import capture as base  # noqa: E402  (builds the fixture wsx under .work/tui-home)

ROWS = base.ROWS
GREEN, RED = (0x9e, 0xce, 0x6a), (0xf7, 0x76, 0x8e)


def shot(cols, open_chat):
    tui = base.TuiPty([str(base.wsx), 'chat'], base.projects[0][1], dict(base.env), rows=ROWS, cols=cols)
    try:
        time.sleep(3)
        if open_chat:
            tui.send('\r')
            tui.wait_text(r'press i to write', 'chat', 30, idle=0.5)
        time.sleep(0.6)
        return base.grid(tui)
    finally:
        tui.close(base.QUIT)


def colour_of(grid, *words):
    """The colour the build gives the first of `words` (a label, a muted line) that the screen shows."""
    for word in words:
        for row in grid:
            text = ''.join(cell[0] for cell in row)
            if word in text:
                return row[text.index(word)][1]
    raise SystemExit('%r is not on the screen' % (words,))


class Screen:
    def __init__(self, grid, cols):
        self.grid, self.cols = grid, cols
        self.x0 = 37 if cols > 100 else 0  # the chat's pane: right of the Home list when wide
        self.name, self.muted = colour_of(grid, 'Opal (lead)', 'Disk limits'), colour_of(grid, 'is not running', 'wsx ·')
        self.text = colour_of(grid, 'Anything left', 'Nothing.')
        self.version = [cell[:] for cell in grid[-1][-11:]]

    def clear(self, first, last, x0=None):
        for row in range(first, last + 1):
            for x in range(self.x0 if x0 is None else x0, self.cols):
                self.grid[row][x] = [' ', None, False]

    def put(self, row, x, parts, filled=False, x0=None):
        """Write [(text, colour)...] (or one string) at row, x of the pane."""
        x += self.x0 if x0 is None else x0
        for text, colour in [(parts, None)] if isinstance(parts, str) else parts:
            for char in text:
                if x < self.cols:
                    self.grid[row][x] = [char, colour or self.text, filled]
                x += 1

    def footer(self, text):
        self.clear(ROWS - 1, ROWS - 1, 0)
        self.put(ROWS - 1, 1, [(text, None)], x0=0)
        for index, cell in enumerate(self.version):
            self.grid[-1][self.cols - 11 + index] = cell


def chat(grid, cols, scene):
    s = Screen(grid, cols)
    if cols > 100:  # the Home list's first row is this chat
        s.clear(1, 2, 0)
        s.grid[1][36] = s.grid[2][36] = ['│', None, False]
        s.put(1, 0, [('diary · wsx · private', s.name)], x0=0)
        s.put(2, 2, [('3 files not applied', s.muted)], x0=0)
    s.clear(1, 32)
    s.put(1, 0, [('diary', s.name), (' · wsx · ', s.muted), ('local-model', s.text), (' · private', s.muted)])
    s.put(2, 0, [("Private: this chat's text stays on this Mac", s.muted)])
    s.put(19, 0, [('You', s.name), ('  21:02', s.muted)])
    s.put(20, 2, 'Write the Thursday appointment into the notes and drop the old plan.')
    s.put(22, 0, [('diary', s.name), ('  21:04', s.muted)])
    s.put(23, 2, 'Done in my copy of wsx: the notes file is new, the old plan is gone,')
    s.put(24, 2, 'and chats.rs has the reminder. Apply when you have looked.')
    if scene == 'refused':
        s.put(26, 0, [('Not applied: main changed crates/wsx-core/src/task/chats.rs', RED)])
        s.put(27, 0, [('since this copy was made. Nothing in your checkout was touched.', RED)])
        row = '3 files · +42 −7 · tell diary to update its copy, or drop it'
    else:
        row = '3 files · +42 −7 · your checkout has not changed'
    wide = ' ' * 6
    line = [('▸ changes' + wide, s.muted), (row, s.text)]
    s.put(30, 0, line, filled=True)
    s.put(32, 0, [('> press i to write a message', s.muted)])
    s.footer('CHAT  (A)pply  (D)rop  Enter: files  (r)eply  (i)message  (/)find' + ('  (S)hell  Esc: back  (j/k)scroll' if cols > 100 else ''))
    return s.grid


def files(grid, cols):
    s = Screen(grid, cols)
    s.clear(1, 32)
    s.put(1, 0, [('diary', s.name), (' · changes in its copy · ', s.muted), ('3 files +42 −7', s.text)])
    s.put(2, 0, [('copy at diary/wsx, main at a1b2c3d (unchanged)', s.muted)])
    for index, (kind, path, stat) in enumerate((('M', 'crates/wsx-core/src/task/chats.rs', '+30 −2'),
                                                ('A', 'docs/notes/appointments.md', '+12'),
                                                ('D', 'scratch/old-plan.txt', '−5'))):
        s.put(4 + index, 0, [('▸ ' if index == 0 else '  ', None), (kind + ' ' + path.ljust(46) + stat.rjust(7), None)], filled=index == 0)
    for index, (colour, text) in enumerate(((s.muted, '@@ -212,6 +212,34 @@ pub fn close(name: &str)'),
                                            (s.text, '     let dir = open_chat(name)?;'),
                                            (GREEN, '+    // The Thursday appointment, kept for the reminder.'),
                                            (GREEN, '+    remind(&dir, "Thursday", "appointment")?;'),
                                            (s.text, '     hand_back(&dir)'),
                                            (RED, '-    let _ = reminders(&dir);'))):
        s.put(9 + index, 0, [(text[:cols - 2], colour)])
    s.footer('CHANGES  (j/k)file  (A)pply  (D)rop  Esc: back')
    return s.grid


def close(grid, cols):
    s = Screen(grid, cols)
    s.clear(2, 9, 0)
    s.put(2, 0, [('diary · wsx · private', s.name), ('  3 files not applied', s.muted)], x0=0)
    s.put(3, 2, [('Opal: copy kept until you decide', s.muted)], x0=0)
    s.put(4, 0, [('Disk limits · wsx · Opal', s.name)], x0=0)
    s.footer('Close diary? 3 files are not applied.  (A)pply  (D)rop  Esc: cancel')
    return s.grid


if __name__ == '__main__':
    work = base.work
    pages = {}
    for cols in (80, 160):
        pages['chat-%d' % cols] = chat(shot(cols, True), cols, 'chat')
    pages['refused-80'] = chat(shot(80, True), 80, 'refused')
    pages['files-80'] = files(shot(80, True), 80)
    pages['close-80'] = close(shot(80, False), 80)
    for name, cells in pages.items():
        base.paint(cells, work / ('copy-%s.html' % name))
    chrome = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
    for name in pages:
        cols = int(name.rsplit('-', 1)[1])
        subprocess.run([chrome, '--headless=new', '--no-sandbox', '--disable-gpu', '--hide-scrollbars',
                        '--window-size=%d,%d' % (cols * 8.45 + 30, ROWS * 18 + 30),
                        '--screenshot=%s' % (here / ('tui-%s.png' % name)), 'file://%s' % (work / ('copy-%s.html' % name))],
                       check=True, capture_output=True)
    print(sorted(p.name for p in here.glob('tui-*.png')))
