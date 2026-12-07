"""`wsx chat` in a PTY over render.mjs's fixture, each state written as an HTML page of the painted
cells; render.mjs runs it and takes the pictures.
Arguments: `now` or `proposal`, the wsx binary, the project folder, the folder for the HTML.
"""
import html
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

mode, wsx, project, out = sys.argv[1:]


def hexed(colour):
    return '#%02x%02x%02x' % colour


def write(tui, name):
    rows = []
    for inks, fills in zip(tui.cells(colors=True), tui.cells()):
        spans = []
        for (char, colour), (_, bold, fill) in zip(inks, fills):
            style = 'color:%s' % (hexed(colour) if colour else '#d0d0d0')
            if fill:
                style += ';background:%s' % (hexed(fill) if isinstance(fill, tuple) else '#7aa2f7')
            if bold:
                style += ';font-weight:bold'
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    Path(out, '%s-%s.html' % (mode, name)).write_text(
        '<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
        '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace">%s</pre>' % '\n'.join(rows))
    print('--- %s-%s' % (mode, name))
    print(tui.text())


def open_thread(tui):
    # ^ Tab to the first task that has To check items; Enter opens its thread.
    tui.send('\t')
    tui.send('\t')
    tui.send('\r')
    tui.wait_text(r'pass if:', 'the thread did not open', idle=1)


for cols, rows in ((80, 30), (160, 36)):
    tui = TuiPty([wsx, 'chat'], project, dict(os.environ), rows=rows, cols=cols)
    try:
        # ^ Narrow starts on Home; wide has the chats beside the open one, and Enter gives it the keys.
        tui.wait_text(r'HOME|CHATS', 'Home did not open', idle=1)
        tui.send('\r')
        tui.wait_text(r'(?s)Usage screen\?.*asks you.*\(i\)message', 'the chat did not show its items', idle=1)
        if mode == 'now':
            write(tui, 'chat-%d' % cols)
            if cols == 80:
                open_thread(tui)
                write(tui, 'thread-%d' % cols)
        else:
            tui.wait_text(r'\(-\)fold', 'the footer does not offer the fold', idle=0.5)
            write(tui, 'unfolded-%d' % cols)
            tui.send('-')
            tui.wait_text(r'\(-\) show', 'the items did not fold', idle=1)
            write(tui, 'folded-%d' % cols)
            tui.send('i')
            tui.send('a-b')
            print(tui.wait_text(r'> a-b', 'a dash did not type in the message line', idle=1))
            if cols == 80:
                tui.send('\x7f\x7f\x7f\x1b')
                tui.wait_text(r'\(-\)show', 'the message line did not close', idle=0.5)
                tui.send('-')
                tui.wait_text(r'\(-\)fold', 'the items did not come back', idle=0.5)
                open_thread(tui)
                tui.send('-')
                tui.wait_text(r'3 to check  \(-\) show', 'the thread did not fold', idle=1)
                write(tui, 'thread-folded-%d' % cols)
                # ^ Leave the thread, then the chat, and open it again: it is still folded.
                tui.send('\x1b')
                tui.wait_text(r'2 ask you', 'the main chat did not stay folded', idle=0.5)
                tui.send('\x1b')
                tui.wait_text(r'HOME', 'Home did not come back', idle=0.5)
                tui.send('\r')
                print(tui.wait_text(r'2 ask you · 12 to check', 'the fold was not kept for the chat', idle=1))
    finally:
        tui.close()
