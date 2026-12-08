"""The built TUI over render.mjs's fixture (.work/reply-pick/f, left there by render.mjs): the chat's
open question and `r` on it (today), the thread of that question with the composer in it, and the
main chat with a thread's bar (the proposal's screens), each written as an HTML page of the painted
cells. render.mjs's `tui` argument runs it.
Arguments: the wsx binary, the fixture folder, the output folder (prefix `tui-`).
"""
import html
import json
import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[4] / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

wsx, fixture, out = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
project = fixture / 'wsx'
log = fixture / 'w/state/tasks/chats/wsx/log.jsonl'
env = dict(HOME=str(fixture / 'h'), WSX_HOME=str(fixture / 'w'), WSX_SOCKET=str(fixture / 'w/state/wsx.sock'),
           WSX_DAEMON_BIN=str(Path(wsx).with_name('wsxd')), WSX_EXIT_WITH_PID=str(os.getpid()), SHELL='/bin/sh',
           TERM='xterm-256color', LANG='en_US.UTF-8', PATH='/usr/bin:/bin:/usr/sbin:/sbin')
subprocess.run([wsx, 'daemon', 'recover'], cwd=project, env=env, check=True, capture_output=True)
now = int(time.time() * 1000)
ROOT = 'Two tasks run: #3 fixes the login redirect and #4 writes the fees CSV.'
ASK = '#4 is ready with its checks green. Land it now, or wait for the review?'


def stage(entries):
    log.write_text(''.join(json.dumps({**entry, 'unix_ms': now - minutes * 60_000}) + '\n' for minutes, entry in entries))


owner = lambda id, text, **more: {'kind': 'message', 'id': id, 'from': 'owner', 'text': text, **more}
reply = lambda id, to, text, **more: {'kind': 'reply', 'id': id, 'to': [to], 'text': text, 'quiet': False, **more}
delivered = lambda id: {'kind': 'delivered', 'ids': [id]}
START = [(40, owner(1, 'What runs now?')), (40, delivered(1)), (38, reply(2, 1, ROOT))]
# ^ Today: a question of the lead's is open; `r` on it writes an answer that quotes it, in the main chat.
stage(START + [(10, reply(4, 1, ASK, asks=True))])


def hex_of(colour, plain):
    return '#%02x%02x%02x' % colour if isinstance(colour, tuple) else plain


def write(name):
    rows = []
    for inks, fills in zip(tui.cells(colors=True), tui.cells()):
        spans = []
        for (char, colour), (_, bold, fill) in zip(inks, fills):
            style = 'color:%s%s%s' % (hex_of(colour, '#d0d0d0'), ';font-weight:bold' if bold else '',
                                      ';background:%s' % hex_of(fill, '#6699ff') if fill else '')
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    (out / ('tui-%s.html' % name)).write_text(
        '<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012"><style>pre span{display:inline-block;height:18px;vertical-align:top}</style>'
        '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace;background:#101012">%s</pre>' % '\n'.join(rows))


def session(steps):
    global tui
    tui = TuiPty([wsx, 'chat'], project, env, rows=22, cols=90)
    try:
        tui.wait_text(r'wsx', 'Home did not list the chat', idle=1)
        tui.send(b'\r')
        tui.wait_text(r'press i to write a message', 'the chat did not open', idle=1)
        steps()
    finally:
        tui.close(b'\x01q')


def key(keys, shows):
    tui.send(keys)
    tui.wait_text(shows, 'after %r the screen has no %r' % (keys, shows), idle=1)


def today():
    key(b'r', r'Reply to “#4 is ready')
    write('today-r')


def thread():
    # ^ The proposal's `r` on an open question: the thread the question opens, the message line in it.
    key(b'\r', r'(?s)Thread|thread')
    key(b'i', r'\bEnter: send')
    tui.send(b'Wait for the review.')
    time.sleep(0.5)
    write('after-thread')


session(today)
session(thread)
# ^ The exchange written in the thread, and a later main-chat message: the main chat shows the root and its bar.
AFTER = [(9, owner(3, 'Wait for the review.', thread='reply-4')), (9, delivered(3)), (8, reply(5, 3, 'Waiting: the review runs now.'))]
stage(START + [(10, reply(4, 1, ASK, asks=True))] + AFTER + [(5, owner(6, 'What did the morning digest say about disk?')), (5, delivered(6)), (4, reply(7, 6, 'Disk is at 61 %; nothing to clean yet.'))])
session(lambda: write('after-main'))
