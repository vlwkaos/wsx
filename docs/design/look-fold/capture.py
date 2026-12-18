#!/usr/bin/env python3
"""A task's thread with three looks of five pictures (wsx 9051), rendered by the real web from a wsx of its own under
.work/lf (its own WSX_HOME and WSX_SOCKET): parts 5 and 6 of task #721 (docs/tasks.md "Looks"). Run it as
    python3 -B docs/design/look-fold/capture.py <name>
after `cargo build -p wsx -p wsx-daemon`; the pictures go to .work/look/look-fold-<name>-*.png. Build first."""
import json
import os
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
base, out = ROOT / ".work/lf", ROOT / ".work/look"
shutil.rmtree(base, ignore_errors=True)
out.mkdir(parents=True, exist_ok=True)
git_as = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]
NAME = "demo"

work = base / "w"
for sub in ("h", "w/config", "w/state", "t"):
    (work / sub).mkdir(parents=True, mode=0o700, exist_ok=True)
env = {
    "HOME": str(work / "h"), "WSX_HOME": str(work / "w"), "WSX_SOCKET": str(work / "w/state/wsx.sock"),
    "WSX_DAEMON_BIN": str(ROOT / "target/debug/wsxd"), "WSX_EXIT_WITH_PID": str(os.getpid()), "TMPDIR": str(work / "t"),
    "PATH": f"{ROOT / 'target/debug'}:/usr/bin:/bin", "SHELL": "/bin/sh", "TERM": "xterm-256color",
    "LANG": "en_US.UTF-8", "GIT_CEILING_DIRECTORIES": str(work),
}


def run(*argv, cwd):
    done = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, capture_output=True, text=True, timeout=90)
    assert done.returncode == 0, (argv, done.stdout, done.stderr)
    return done.stdout


folder = work / NAME
folder.mkdir(mode=0o700)
(work / "w/config/config-v2.toml").write_text(f'[[projects]]\nname = "{NAME}"\npath = "{folder}"\n')
(folder / "wsx.config.yml").write_text(
    'tasks:\n  minFreeGb: 0\n  land: { auto: false }\n  agent: { model: fake-model }\n'
    '  chats: { model: fake-manager }\n  lead: { name: Beaver }\n')
run("git", "init", "-q", "-b", "main", cwd=folder)
run("git", "add", ".", cwd=folder)
run(*git_as, "commit", "-qm", "start", cwd=folder)
daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
deadline = time.monotonic() + 30
while not Path(env["WSX_SOCKET"]).exists():
    assert time.monotonic() < deadline, "wsxd did not start"
    time.sleep(0.1)
run("wsx", "chat", "new", NAME, "-p", NAME, cwd=folder)
run("wsx", "daemon", "stop", "--force", cwd=folder)
daemon.wait(timeout=30)

chat_dir = work / "w/state/tasks/chats" / NAME
meta = json.loads((chat_dir / "chat.json").read_text())
(chat_dir / "chat.json").write_text(json.dumps({**meta, "owner_lead": "Beaver"}))
project_id = meta["repos"][0]
now = int(time.time() * 1000)


def at(minutes, **entry):
    return {"unix_ms": now - int(minutes * 60_000), **entry}


entries = [
    at(30, kind="message", id=20, text="화면을 개선해줘", **{"from": "owner"}),
    at(30, kind="delivered", ids=[20]),
    at(29, kind="reply", id=21, answers=[20], text="#1로 화면을 개선하는 작업을 시작했습니다. 끝나면 알려드릴게요."),
]
# ^ Three looks of the one task, five pictures each: three in a row without words, words, two more.
PICS = [f"look{n}-{k}.png" for n in (1, 2, 3) for k in range(5)]
WORDS = {1: ("목업입니다", "상세 화면"), 2: ("만들었습니다", "상세 화면은 이렇게 바뀌었습니다"), 3: ("리뷰 뒤에 고쳤습니다", "상세 화면")}
for n in (1, 2, 3):
    names = [f"captures/look{n}-{k}.png" for k in range(5)]
    parts = [{"kind": "text", "text": WORDS[n][0]}, *({"kind": "picture", "name": name} for name in names[:3]),
             {"kind": "text", "text": WORDS[n][1]}, *({"kind": "picture", "name": name} for name in names[3:])]
    entries += [
        at(25 - 8 * (n - 1), kind="message", id=30 + n, text=f"#1 showed the owner 5: {WORDS[n][0]}", **{"from": "events"},
           short=[{"task": 1, "text": WORDS[n][0], "wakes": False, "pictures": names, "parts": parts}]),
    ]
entries += [
    at(6, kind="message", id=40, text="#1 is ready", **{"from": "events"}, short=[{"task": 1, "text": "ready", "wakes": True}]),
    at(6, kind="reply", id=41, answers=[40], post=True, text="#1 is ready: 화면을 개선했습니다."),
]
(chat_dir / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in entries))


def record(topic):
    return {
        "id": 1, "project": NAME, "project_id": project_id, "project_path": str(folder), "default_branch": "main",
        "base": "abc", "branch": "wsx/t1", "working_copy": str(work / "copy"), "pane_id": None, "adapter": "claude",
        "model": "m", "checks": [], "agent_session": None, "state": "working", "revision": 0, "created_by": f"chat:{NAME}",
        "created_unix_ms": now - 5 * 60_000, "updated_unix_ms": now - 60_000, "topic": topic, "title": "화면 개선",
    }


task = work / "w/state/tasks" / project_id / "1"
task.mkdir(parents=True, mode=0o700)
(task / "captures").mkdir(mode=0o700)
(task.parent / "next").write_text("2")


def png(width, height, rgb, rows):
    """A portrait screen: a header bar and `rows` list rows on a light page."""
    import zlib
    import struct
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for x in range(width):
            px = (240, 240, 244)
            if y < 56:
                px = rgb
            elif y > 90 and (y - 90) % 70 < 52 and (y - 90) // 70 < rows and 20 < x < width - 20:
                px = (255, 255, 255) if x > 90 else tuple(min(255, c + 40) for c in rgb)
            raw += bytes(px)
    def chunk(tag, data):
        body = tag + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(raw))) + chunk(b"IEND", b""))


for n, rgb in ((1, (60, 120, 200)), (2, (220, 150, 40)), (3, (50, 160, 100))):
    for k in range(5):
        (task / "captures" / f"look{n}-{k}.png").write_bytes(png(240, 520, rgb, 3 + k))

chrome = base / "chrome"
chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
chrome.chmod(0o755)
browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(base)}

daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(2)
run("wsx", "status", cwd=folder)
web = None
try:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    site = work / "site.toml"
    site.write_text(f'id = "tr"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
                    '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "files_read", "chat_send", "session_start"]\n'
                    'agent_command = ["/bin/sh"]\n')
    site.chmod(0o600)
    web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=folder, env=env, stdout=subprocess.DEVNULL,
                           stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
    time.sleep(2)
    for topic, name in (("reply-21", sys.argv[1]),):
        (task / "task.json").write_text(json.dumps(record(topic)))
        code = run("wsx", "web", "pair", "--site", site, cwd=folder).splitlines()[0].rsplit(" ", 1)[1]
        subprocess.run([shutil.which("node"), str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out), name,
                        NAME, topic], cwd=ROOT, env=browser, check=True, timeout=300)
finally:
    if web:
        web.terminate()
    subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
    daemon.terminate()
