"""The pictures of README.md: real captures of `wsx chat` in a private PTY (scripts/tui_pty.py) from
a fixture wsx of its own under .work/tui-mermaid. Each shows one chat reply holding one mermaid block
of this repository's docs, drawn by the wsx binary given.

    cargo build -p wsx -p wsx-daemon && python3 -B docs/design/tui-mermaid/capture.py built

argv: the pictures' prefix, then the binary (default target/debug/wsx).
Inside a task boundary Chrome cannot start its own sandbox: it runs with --no-sandbox.
"""
import html
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

root = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(root / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

here = Path(__file__).resolve().parent
work = root / '.work/tui-mermaid'
fixture = work / 'f'
prefix = sys.argv[1]
wsx = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else root / 'target/debug/wsx'
# name: (document, which of its mermaid blocks, columns, rows)
SHOTS = {
    'left-right': ('docs/design/tui-home/README.md', 0, 124, 24),
    'top-down': ('docs/design/tui-refresh/README.md', 0, 124, 96),
    'state': ('docs/design/model-levels.md', 0, 124, 30),
    'narrow': ('docs/design/tui-home/README.md', 0, 80, 50),
    'too-wide': ('docs/secrets.md', 1, 100, 24),
}

shutil.rmtree(fixture, ignore_errors=True)
home, wsx_home, bin_dir = fixture / 'h', fixture / 'w', fixture / 'bin'
for folder in (home, bin_dir, wsx_home / 'config', wsx_home / 'state', fixture / 't'):
    folder.mkdir(parents=True, mode=0o700)
env = {
    'HOME': str(home), 'WSX_HOME': str(wsx_home), 'WSX_SOCKET': str(wsx_home / 'state/wsx.sock'),
    'WSX_DAEMON_BIN': str(root / 'target/debug/wsxd'), 'WSX_EXIT_WITH_PID': str(os.getpid()),
    'PATH': '%s:/usr/bin:/bin:/usr/sbin:/sbin' % bin_dir, 'SHELL': '/bin/sh', 'TERM': 'xterm-256color',
    'LANG': 'en_US.UTF-8', 'GIT_CEILING_DIRECTORIES': str(fixture), 'TMPDIR': str(fixture / 't'),
}
# ^ No real agent may start from the fixture.
(bin_dir / 'claude').write_text('#!/bin/sh\nexec python3 %s "$@"\n' % (root / 'scripts/fake-claude-stream.py'))
(bin_dir / 'claude').chmod(0o755)

project = fixture / 'wsx'
project.mkdir()
git = lambda *argv: subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', *argv],
                                   cwd=project, env=env, check=True, capture_output=True)
git('init', '-q', '-b', 'main')
(project / 'wsx.config.yml').write_text('tasks: {}\n')
git('add', '.')
git('commit', '-q', '-m', 'start')
# ^ The one-screen chat at every width, so the whole terminal is the diagram's room.
(wsx_home / 'config/config-v2.toml').write_text(
    'resume_agents_on_restore = false\n[chat]\nwide_columns = 999\n[[projects]]\nname = "wsx"\npath = %s\n'
    % json.dumps(str(project)))
subprocess.run([str(wsx), 'chat', 'new', 'wsx', '-p', 'wsx'], cwd=project, env=env, check=True, capture_output=True)


def block(document, nth):
    return re.findall(r'^```mermaid\n(.*?)^```', (root / document).read_text(), re.S | re.M)[nth]


def paint(tui, out):
    """The screen's cells as an HTML page."""
    rows = []
    for inks, fills in zip(tui.cells(colors=True), tui.cells()):
        spans = []
        for (char, colour), (_, bold, filled) in zip(inks, fills):
            style = 'color:%s%s%s' % ('#%02x%02x%02x' % colour if colour else '#d0d0d0',
                                      ';background:#242b37' if filled else '', ';font-weight:bold' if bold else '')
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    out.write_text('<!doctype html><meta charset="utf-8"><body style="margin:0;background:#08090b">'
                   '<pre style="margin:0;padding:12px;font:14px/17px Menlo,monospace">%s</pre>' % '\n'.join(rows))


chrome = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
for name, (document, nth, cols, rows) in SHOTS.items():
    now = int(time.time() * 1000)
    entries = [{'kind': 'message', 'id': 1, 'from': 'owner', 'text': 'How does it move?'},
               {'kind': 'delivered', 'ids': [1]},
               {'kind': 'reply', 'id': 2, 'to': [1], 'quiet': False, 'asks': False,
                'text': 'Like this.\n\n```mermaid\n%s```' % block(document, nth)}]
    (wsx_home / 'state/tasks/chats/wsx/log.jsonl').write_text(
        ''.join(json.dumps({**entry, 'unix_ms': now - 60_000 + i}) + '\n' for i, entry in enumerate(entries)))
    tui = TuiPty([str(wsx), 'chat'], project, dict(env), rows=rows, cols=cols)
    try:
        tui.wait_text(r'HOME|CHATS', 'home not shown', 30, idle=0.5)
        time.sleep(0.6)
        tui.send('\r')
        tui.wait_text(r'mermaid|needs \d+ columns', 'the reply not shown', 30, idle=0.8)
        time.sleep(0.8)
        page = work / ('%s-%s.html' % (prefix, name))
        paint(tui, page)
    finally:
        tui.close(b'\x01q')
    picture = here / ('%s-%s.png' % (prefix, name))
    # ^ A headless screenshot fails now and then: it is taken again.
    for _ in range(5):
        shot = subprocess.run([chrome, '--headless=new', '--no-sandbox', '--disable-gpu', '--hide-scrollbars',
                               '--window-size=%d,%d' % (cols * 8.45 + 30, rows * 17 + 30),
                               '--screenshot=%s' % picture, 'file://%s' % page], capture_output=True)
        if shot.returncode == 0:
            break
    shot.check_returncode()
    print(picture.relative_to(root))
