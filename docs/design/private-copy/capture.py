"""The pictures of README.md: the built `wsx chat` and web client on a private chat whose copy has changes.
    cargo build -p wsx -p wsx-daemon && python3 -B docs/design/private-copy/capture.py
The fixture and the screen reader are docs/design/tui-home/capture.py's. No agent runs: the copy is cloned
and edited here, and recorded as the chat's host records it (`tasks/copies/<chat>.json`).
In a task boundary Chrome needs --no-sandbox for the web pictures: CHROME_BIN=a wrapper that adds it.
"""
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

here = Path(__file__).resolve().parent
sys.path.insert(0, str(here.parent / 'tui-home'))
import capture as base  # noqa: E402  (builds the fixture wsx under .work/tui-home)

ROWS = base.ROWS
main = base.projects[0][1]
config = base.wsx_home / 'config/config-v2.toml'
config.write_text(config.read_text() + '\n[[agents]]\nname = "local"\ncommand = ["pi"]\nadapter = "pi"\n'
                  'model = "lan/m"\nmay = ["answer"]\n')
(base.home / '.pi/agent').mkdir(parents=True)
(base.home / '.pi/agent/models.json').write_text(json.dumps({'providers': {'lan': {'baseUrl': 'http://127.0.0.1:9/v1'}}}))
(base.bin_dir / 'pi').symlink_to(base.root / 'scripts/fake-pi-rpc.py')


def git(folder, *argv):
    return subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', *argv],
                          cwd=folder, env=base.env, check=True, capture_output=True, text=True).stdout.strip()


(main / 'docs').mkdir()
(main / 'docs/plan.md').write_text('# Plan\n\n- Taxes in March\n- Dentist\n')
(main / 'old-plan.txt').write_text('call the clinic\n')
git(main, 'add', '.')
git(main, 'commit', '-q', '-m', 'notes')
base.cli('chat', 'new', 'diary', '--agent', 'local', '--private')
copy = base.chats / 'diary/repo'
git(main, 'clone', '-q', '--local', '--no-hardlinks', str(main), str(copy))
(copy / 'docs/plan.md').write_text('# Plan\n\n- Taxes by 14 March\n- Dentist, Tuesday 9:30\n')
(copy / 'docs/appointments.md').write_text('# Appointments\n\n- Dentist: Tuesday 9:30\n- Car service: Friday\n')
(copy / 'old-plan.txt').unlink()
copies = base.chats.parent / 'copies'
copies.mkdir(mode=0o700)
(copies / 'diary.json').write_text(json.dumps({'main': os.path.realpath(main), 'base': git(main, 'rev-parse', 'HEAD')}))
base.log('diary', [(4, base.owner(61, 'Put the dentist and the car service in an appointments note, and tidy the plan.')),
                   (4, base.delivered(61)),
                   (2, base.reply(62, 61, 'Done in my copy of wsx: the appointments note is new, the old plan is gone and '
                                          'docs/plan.md has the dates. Apply when you have looked.'))])


def tui(cols, argv=('chat',)):
    return base.TuiPty([str(base.wsx), *argv], main, dict(base.env), rows=ROWS, cols=cols)


def picture(session, name, wanted, work):
    session.wait_text(wanted, '%s: %r not shown' % (name, wanted), 30, idle=0.8)
    base.paint(base.grid(session), work / (name + '.html'))


work = base.fixture
for cols in (80, 160):
    session = tui(cols)
    try:
        session.wait_text(r'diary', 'home', 30, idle=0.8)
        if cols == 80:
            session.send('d')
            picture(session, 'tui-close-80', r'Close diary\?', work)
            session.send('\x1b')
            time.sleep(0.5)
        session.send('\r')
        picture(session, 'tui-chat-%d' % cols, r'3 files changed', work)
        if cols == 80:
            session.send('\r')
            picture(session, 'tui-files-80', r'appointments\.md', work)
            session.send('\x1b')
            time.sleep(0.5)
            session.send('A')
            picture(session, 'tui-apply-80', r'y/n', work)
            session.send('n')
    finally:
        session.close(base.QUIT)

chrome = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
for page in sorted(work.glob('tui-*.html')):
    cols = int(page.stem.rsplit('-', 1)[1])
    subprocess.run([chrome, '--headless=new', '--no-sandbox', '--disable-gpu', '--hide-scrollbars',
                    '--window-size=%d,%d' % (cols * 8.45 + 30, ROWS * 18 + 30),
                    '--screenshot=%s' % (here / (page.stem + '.png')), 'file://%s' % page],
                   check=True, capture_output=True)

# The web: `wsx web serve` on the same fixture, a paired headless Chrome (web.mjs).
port = 4700 + os.getpid() % 200
site = base.wsx_home / 'config/web/shots.toml'
site.write_text('''id = "shots"
name = "wsx"
port = %d
public_origin = "http://127.0.0.1:%d"
panels = ["chat"]
theme = "default"

[access]
projects = "all"
capabilities = ["chat_send", "task_view", "task_act"]
''' % (port, port))
site.chmod(0o600)
server = subprocess.Popen([str(base.wsx), 'web', 'serve', 'shots'], cwd=main, env=base.env,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
try:
    time.sleep(2)
    said = subprocess.run([str(base.wsx), 'web', 'pair', 'shots'], cwd=main, env=base.env, capture_output=True, text=True)
    print(said.stdout, said.stderr)
    code = re.search(r'[A-Z0-9]{4}[A-Z0-9-]{3,}', said.stdout)
    # ^ The owner's own change to a file the copy changed too: Apply is refused.
    subprocess.run(['node', str(here / 'web.mjs'), 'http://127.0.0.1:%d' % port, code.group(0),
                    str(main / 'docs/plan.md')], check=True)
finally:
    server.terminate()
    server.wait()
print(sorted(p.name for p in here.glob('*.png')))
