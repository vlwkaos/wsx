"""The real TUI over render.mjs's fixture, its main chat and then a named chat open, each written
as an HTML page of the painted cells. render.mjs runs it (`render.mjs tui`) from a binary built with the label change in
tui-mock.patch, which no commit applies:
    git apply docs/design/agent-names/tui-mock.patch && cargo build -p wsx -p wsx-daemon
    node docs/design/agent-names/render.mjs tui
    git apply -R docs/design/agent-names/tui-mock.patch
Arguments: the wsx binary, the project folder, the two HTML files to write.
"""
import html
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

wsx, project, main_file, chat_file = sys.argv[1:]


def write(out):
    rows = []
    for inks, fills in zip(tui.cells(colors=True), tui.cells()):
        spans = []
        for (char, colour), (_, _, filled) in zip(inks, fills):
            ink = '#%02x%02x%02x' % colour if colour else '#d0d0d0'
            # ^ The screen keeps only whether a cell is filled (the mode badge), not the fill's colour.
            style = 'color:%s%s' % (ink, ';background:#7aa2f7' if filled else '')
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    Path(out).write_text(
        '<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
        '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace">%s</pre>' % '\n'.join(rows))


tui = TuiPty([wsx], project, dict(os.environ), rows=30, cols=100)
try:
    tui.wait_text(r'webapp', 'the TUI did not list the projects', idle=0.5)
    # ^ `t` opens the tasks of the selected project (the first, wsx), `m` its main chat.
    tui.send('t')
    tui.wait_text(r'\(m\)lead', 'the task list did not open', idle=0.5)
    tui.send('m')
    print(tui.wait_text(r'Otter has it', 'the main chat did not open', idle=1))
    write(main_file)
    # ^ `^g` gives the keys to the rail of chats; `j` and Enter open the one under the lead's.
    tui.send('\x07')
    tui.send('j')
    tui.send('\r')
    print(tui.wait_text(r'Anything left on it', 'the named chat did not open', idle=1))
    write(chat_file)
finally:
    tui.close(b'\x01q')
