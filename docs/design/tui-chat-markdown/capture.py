"""The built-* pictures of README.md: real captures of `wsx chat` from a fixture wsx of its own under
.work/tui-chat-markdown, in a private PTY (scripts/tui_pty.py), at 80 and 160 columns.
    cargo build -p wsx -p wsx-daemon && python3 -B docs/design/tui-chat-markdown/capture.py
Inside a task boundary Chrome cannot start its own sandbox: it runs with --no-sandbox.
"""
import hashlib
import html
import json
import os
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

root = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(root / 'scripts'))
from tui_pty import TuiPty  # noqa: E402

here = Path(__file__).resolve().parent
work = root / '.work/tui-chat-markdown'
fixture = work / 'f'
wsx = root / 'target/debug/wsx'
QUIT = b'\x01q'

shutil.rmtree(fixture, ignore_errors=True)
home, wsx_home, bin_dir = fixture / 'h', fixture / 'w', fixture / 'bin'
for folder in (home, bin_dir, wsx_home / 'config/web', wsx_home / 'state', fixture / 't'):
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
now = int(time.time() * 1000)


def log(chat, entries):
    with open(chats / chat / 'log.jsonl', 'a') as out:
        for minutes, entry in entries:
            out.write(json.dumps({**entry, 'unix_ms': now - minutes * 60_000}) + '\n')


owner = lambda i, text: {'kind': 'message', 'id': i, 'from': 'owner', 'text': text}
reply = lambda i, to, text, asks=False: {'kind': 'reply', 'id': i, 'to': [to], 'text': text, 'quiet': False, 'asks': asks}
delivered = lambda i: {'kind': 'delivered', 'ids': [i]}

owner = lambda i, text: {'kind': 'message', 'id': i, 'from': 'owner', 'text': text}
reply = lambda i, to, text, asks=False: {'kind': 'reply', 'id': i, 'to': [to], 'text': text, 'quiet': False, 'asks': asks}
delivered = lambda i: {'kind': 'delivered', 'ids': [i]}
events = lambda i, *short: {'kind': 'message', 'id': i, 'from': 'events', 'text': '\n'.join(s['text'] for s in short), 'short': list(short)}
short = lambda text, task, state, checks=None: {k: v for k, v in {'text': text, 'task': task, 'state': state, 'checks': checks}.items() if v is not None}

MARKDOWN = """Done. The limit is a setting now: see [the limits page](files/docs/limits.md) and the [upstream notes](https://example.com/notes).

## What changed
- the key is **tasks.reclaimBelowGb**, default *10*
- `wsx config set` changes it at any time
> a lead may change any tuning number

| Key | Default |
|---|---|
| reclaimBelowGb | 10 |
| minFreeGb | 5 |

```rust
let limit = config.reclaim_below_gb();
```"""
LONG = ('Please make the free-disk reclaim limit a setting a lead can change at any time, keep tasks.minFreeGb as its own key, '
        'and tell me which files change before you start so that I can check the plan, ENDWORD')

log('release', [(200, owner(41, 'When can the signup page ship?')), (200, delivered(41)),
                (196, reply(42, 41, 'Friday, once the form check passes.'))])
log('lead-set-limits', [(48, owner(11, 'Make the free-disk reclaim limit something a lead can change.')), (48, delivered(11)),
                        (46, reply(12, 11, 'On it. One task: a lead-settable key with a 10 GB default.'))])
log('wsx', [(30, owner(1, 'Can every chat have a name I can remember?')), (30, delivered(1)),
            (28, reply(2, 1, 'Yes. Each chat gets a one-word name when it is made, and keeps it across restarts.')),
            (3, owner(3, 'Make the reclaim limit a setting.')), (3, delivered(3)),
            (2, reply(4, 3, MARKDOWN))])
log('webapp', [(95, owner(31, 'Is the signup page up?')), (95, delivered(31)),
               (92, reply(32, 31, 'Yes. The signup page is live and its form check passes.')),
               (9, owner(33, 'Ship the signup form and the receipt page.')), (9, delivered(33)),
               (7, reply(34, 33, 'Two tasks, working beside each other.')),
               (6, events(35, short('#12 working', 12, 'working'), short('#14 waiting', 14, 'waiting'),
                          short('#12 checks', 12, 'ready', [3, 4]), short('#15 waiting', 15, 'waiting')))])


def grid(tui):
    """The screen's cells as rows of [char, colour, filled]."""
    return [[[char, colour, filled] for (char, colour), (_, _, filled) in zip(inks, fills)]
            for inks, fills in zip(tui.cells(colors=True), tui.cells())]


def paint(cells, out):
    """Rows of [char, colour, filled] as an HTML page."""
    rows = []
    for line in cells:
        spans = []
        for char, colour, filled, *extra in line:
            ink = '#%02x%02x%02x' % colour if colour else '#d0d0d0'
            style = 'color:%s%s%s' % (ink, ';background:#7aa2f7' if filled else '', ';' + extra[0] if extra and extra[0] else '')
            if spans and spans[-1][0] == style:
                spans[-1][1] += char
            else:
                spans.append([style, char])
        rows.append(''.join('<span style="%s">%s</span>' % (style, html.escape(text)) for style, text in spans))
    Path(out).write_text('<!doctype html><meta charset="utf-8"><body style="margin:0;background:#101012">'
                         '<pre style="display:inline-block;margin:0;padding:12px;font:14px/18px Menlo,monospace">%s</pre>' % '\n'.join(rows))


def shoot(cols, rows, name_steps):
    """Run `wsx chat`, send each (wait regex, keys), and write the screen after each step named."""
    tui = TuiPty([str(wsx), 'chat'], projects[0][1], dict(env), rows=rows, cols=cols)
    try:
        for name, found, keys in name_steps:
            tui.wait_text(found, '%s: %r not shown' % (name, found), 30, idle=0.5)
            time.sleep(0.6)
            if name:
                paint(grid(tui), work / ('%s-%d.html' % (name, cols)))
            if keys:
                tui.send(keys)
    finally:
        tui.close(QUIT)


def stand_in(chat):
    """Answer `chat`'s host socket as a host whose lead works (`ChatDir::socket_path`)."""
    name = hashlib.sha256(str(chats / chat / 'manager.sock').encode()).hexdigest()[:16]
    folder = Path(env['TMPDIR']) / ('wsx-%d' % os.geteuid())
    folder.mkdir(mode=0o700, exist_ok=True)
    server = socket.socket(socket.AF_UNIX)
    server.bind(str(folder / ('m-%s.sock' % name)))
    server.listen()

    def serve():
        while True:
            peer, _ = server.accept()
            with peer:
                peer.makefile().readline()
                peer.sendall(b'{"ok":true,"busy":true,"message":""}\n')

    threading.Thread(target=serve, daemon=True).start()


ROWS = 34

if __name__ == '__main__':
    for cols in (80, 160):
        shoot(cols, ROWS, [
            ('built-home', r'HOME|CHATS', '\r'),
            ('built-markdown', r'press i to write', 'i' + LONG),
            ('built-compose', r'ENDWORD', ''),
        ])
        shoot(cols, ROWS, [('', r'HOME|CHATS', 'j'), ('', r'HOME|CHATS', '\r'), ('built-events', r'#12', '')])
    # ^ A lead that works: a stand-in answers the webapp chat's host socket with `busy`, as a
    # real host does (the task's boundary starts none).
    stand_in('webapp')
    spinner = '[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏]'
    for cols in (80, 160):
        shoot(cols, ROWS, [
            ('', spinner, 'j'),
            ('built-busy-home', spinner, '\r'),
            ('built-busy-chat', 'is working', ''),
        ])
    # ^ Attachments: the fixture's one web site is the store; a sent message with a file above, a
    # dropped picture and a long paste on the message line.
    site = wsx_home / 'config/web/owner.toml'
    site.write_text((root / 'docs/examples/wsx.site.toml').read_text().replace('<tailnet>', 'example'))
    site.chmod(0o600)
    picture = fixture / 'failing form.png'
    picture.write_bytes(b'\x89PNG\r\n\x1a\n' + bytes(3000))
    log('wsx', [(1, owner(5, 'The form fails like this.\n\n[attached files]\n/m/%s.png (form.png)' % ('0' * 64))),
                (1, delivered(5))])
    paste = lambda text: '\x1b[200~%s\x1b[201~' % text
    for cols in (80, 160):
        shoot(cols, ROWS, [
            ('', r'HOME|CHATS', '\r'),
            ('', r'press i to write', 'i'),
            ('', r'Attached:', paste(str(picture).replace(' ', '\\ '))),
            ('', r'KB\)', paste('error: the form check failed\r' * 40)),
            ('', r'pasted text', 'Why does it fail?'),
            ('built-attach', r'Why does it fail', ''),
        ])
    # ^ Folders last: they change Home's order, which the steps above go by.
    for chat in ('lead-set-limits', 'release'):
        (chats / chat / 'folder').write_text('Later')
    for cols in (80, 160):
        shoot(cols, ROWS, [
            ('built-folders', r'▾ Later', 'h'),
            ('built-folded', r'▸ Later \(2\)', 'j'),
            ('', r'▸ Later', '\r'),
            ('', r'press i to write', 'iPlease ask @'),
            ('built-lists', r'@release|@webapp|@lead', ''),
        ])
    chrome = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
    for page in sorted(work.glob('built-*.html')):
        cols = int(page.stem.rsplit('-', 1)[1])
        # ^ A headless screenshot fails now and then: it is taken again.
        for attempt in range(5):
            shot = subprocess.run([chrome, '--headless=new', '--no-sandbox', '--disable-gpu', '--hide-scrollbars',
                                   '--window-size=%d,%d' % (cols * 8.45 + 30, ROWS * 18 + 30),
                                   '--screenshot=%s' % (here / (page.stem + '.png')), 'file://%s' % page],
                                  capture_output=True)
            if shot.returncode == 0:
                break
        shot.check_returncode()
    print(sorted(p.name for p in here.glob('*.png')))
