#!/usr/bin/env python3
"""The pictures of README.md, in a wsx of its own under .work/tm: the web at 390 px (capture.mjs) and the TUI at
80 columns. `today` is the built screens as they are; `after` is a mockup, no product code changed: the same screens
edited. A stand-in for the chat host answers the status call, since no agent starts inside a task's boundary.
Build first (`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/thread-model/capture.py"""
import hashlib
import json
import os
import shutil
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "scripts"))
from tui_pty import TuiPty  # noqa: E402

work = ROOT / ".work/tm"
shutil.rmtree(work, ignore_errors=True)
for name in ("w/state", "w/config/web", "h", "wsx", "t", "cells"):
    (work / name).mkdir(parents=True, mode=0o700)
project, cells = work / "wsx", work / "cells"
env = {
    "HOME": str(work / "h"), "WSX_HOME": str(work / "w"), "WSX_SOCKET": str(work / "w/state/wsx.sock"),
    "WSX_DAEMON_BIN": str(ROOT / "target/debug/wsxd"), "WSX_EXIT_WITH_PID": str(os.getpid()), "TMPDIR": str(work / "t"),
    "PATH": f"{ROOT / 'target/debug'}:/usr/bin:/bin", "SHELL": "/bin/sh", "TERM": "xterm-256color", "LANG": "en_US.UTF-8",
    "GIT_CEILING_DIRECTORIES": str(work),
}
wsx = str(ROOT / "target/debug/wsx")


def run(*argv):
    done = subprocess.run([wsx, *argv], cwd=project, env=env, capture_output=True, text=True, timeout=90)
    assert done.returncode == 0, (argv, done.stdout, done.stderr)
    return done.stdout


# The conversation: two threads, one asking thread, then two thread messages the running turn read and one message
# that came while the lead writes its last text.
NOW = int(time.time() * 1000)
HEADER = "On the header's state line only, so nothing moves."
SOUNDS = "Three sounds: question, done and stopped."
TUI_TOO = "Does it show in the TUI too?"
SILENT = "Can the stopped sound be off?"


def owner(id, minutes, text, **more):
    return {"id": id, "unix_ms": NOW - int(minutes * 60_000), "kind": "message", "from": "owner", "text": text, **more}


def reply(id, minutes, to, text, **more):
    return {"id": id, "unix_ms": NOW - int(minutes * 60_000), "kind": "reply", "to": to, "text": text, **more}


def delivered(minutes, *ids):
    return {"unix_ms": NOW - int(minutes * 60_000), "kind": "delivered", "ids": list(ids)}


BEFORE = [
    owner(1, 21, "Where should a running deploy show?"), delivered(21, 1), reply(2, 20, [1], HEADER),
    owner(3, 16, "Which sounds are there?"), delivered(16, 3), reply(4, 15, [3], SOUNDS),
    owner(5, 12, "Is the search fix ready?"), delivered(12, 5),
    reply(6, 11, [5], "It waits for you in #1."),
    owner(7, 3, f"> {HEADER}\n\n{TUI_TOO}", quote=2, thread="reply-2"), delivered(3, 7),
    owner(8, 2, f"> {SOUNDS}\n\n{SILENT}", quote=4, thread="reply-4"), delivered(2, 8),
    {"unix_ms": NOW - 60_000, "kind": "agent", "text": "$ rg -n deploying crates", "said": False},
]
SCENES = {
    "working": (True, [*BEFORE, owner(9, 0.5, "And what is left for today?")]),
    "answered": (False, [*BEFORE, reply(10, 0.5, [7, 8], f"> {TUI_TOO}\n\nYes, the TUI header has the same line.\n\n"
                                       f"> {SILENT}\n\nYes. Each sound has its own switch in Settings.", quote=7)]),
}

# ^ The TUI `after`: crates/wsx/src/ui/theme.rs colours.
MUTED, WORKING = (143, 152, 166), (137, 220, 158)


def line_of(row):
    return "".join(cell[0] for cell in row)


def write(row, at, text, colour):
    row[at:at + len(text)] = [[char, list(colour), None, False] for char in text]


def after_tui(rows, screen):
    """The built screen edited into the proposal: a working thread's bar has the working spinner, a message says
    Read or Waiting beside its time."""
    for at, row in enumerate(rows):
        text = line_of(row)
        if "↳" in text and "lead working" in text:
            # ^ The state words take the spinner; the newest words give up its two cells.
            end = text.index("lead working") + len("lead working")
            row[end:] = [[" ", list(MUTED), None, False]] * 2 + [cell for cell in row[end:]]
            write(row, end, " ⠹", WORKING)
            del row[len(text):]
    marks = {TUI_TOO: "Read"} if screen == "thread" else {"And what is left for today?": "Waiting"}
    for words, mark in marks.items():
        for at, row in enumerate(rows):
            if line_of(row).strip() == words:
                head = next(y for y in range(at - 1, -1, -1) if "You" in line_of(rows[y]))
                end = len(line_of(rows[head]).rstrip())
                write(rows[head], end, f"  {mark}", MUTED)
    return rows


def terminal(scene, screen):
    """One screen of the built TUI as cell rows; `screen`: the chat or the deploy thread. A busy lead's spinner keeps
    painting, so no wait asks for a quiet screen."""
    tui = TuiPty([wsx, "chat"], str(project), env, rows=30, cols=80)
    try:
        tui.wait_text(r"Rowan", "Home shows no chat", seconds=30)
        time.sleep(1)
        tui.send("\r")
        tui.wait_text(r"press i to write", "the chat did not open", seconds=30)
        if screen == "thread":
            tui.send("T")
            tui.wait_text(r"Threads", "no Threads list")
            for _ in range(6):
                chosen = next((line for line in tui.text().splitlines() if "▸" in line), "")
                if "header" in chosen:
                    break
                tui.send("j")
                time.sleep(0.5)
            tui.send("\r")
            tui.wait_text(r"› Thread", "the thread did not open")
        time.sleep(1)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(line, styles)]
                    for line, styles in zip(tui.view.grid, tui.view.styles)]
        print(f"--- {scene} {screen}\n{tui.text()}")
        return rows
    finally:
        tui.close()


(work / "w/config/config-v2.toml").write_text(f'resume_agents_on_restore = false\n[[projects]]\nname = "wsx"\npath = "{project}"\n')
subprocess.run(["git", "init", "-q", "-b", "main"], cwd=project, env=env, check=True)
subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "--allow-empty", "-m", "start"],
               cwd=project, env=env, check=True)

busy = True
daemon = web = host = None
try:
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    run("status", "--json")
    run("chat", "new", "wsx", "-p", "wsx")
    chat = work / "w/state/tasks/chats/wsx"
    meta = json.loads((chat / "chat.json").read_text())
    # ^ One task that waits for the owner: the Your turn thread beside the two the lead works on.
    store = meta["repos"][0]
    task = work / "w/state/tasks" / store / "1"
    task.mkdir(parents=True, mode=0o700)
    (task / "task.json").write_text(json.dumps({
        "id": 1, "project": "wsx", "project_id": store, "project_path": str(project), "default_branch": "main", "base": "abc",
        "branch": "wsx/t1", "working_copy": str(work / "t1"), "pane_id": None, "adapter": "claude", "model": "opus", "checks": [],
        "agent_session": None, "state": "waiting", "waiting": {"on": "owner", "reason": "pick the search order"}, "revision": 1,
        "title": "Search lists the newest first", "created_by": "chat:wsx", "created_unix_ms": NOW - 3_600_000,
        "updated_unix_ms": NOW - 660_000, "state_unix_ms": NOW - 660_000,
    }))
    (chat / "chat.json").write_text(json.dumps({**meta, "lead": "Rowan"}))

    # ^ The stand-in host: the chat's socket (store.rs `socket_for`) answers the status call.
    sockets = work / "t" / f"wsx-{os.geteuid()}"
    sockets.mkdir(mode=0o700, exist_ok=True)
    host = socket.socket(socket.AF_UNIX)
    host.bind(str(sockets / f"m-{hashlib.sha256(os.fsencode(chat / 'manager.sock')).hexdigest()[:16]}.sock"))
    host.listen()

    def answer():
        while True:
            try:
                connection, _ = host.accept()
            except OSError:
                return
            with connection:
                while connection.recv(4096):
                    pass
                connection.sendall(json.dumps({"ok": True, "busy": busy, "message": ""}).encode())

    threading.Thread(target=answer, daemon=True).start()

    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    (work / "w/config/web/mock.toml").write_text(
        f'id = "mock"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files", "terminal"]\n'
        '[access]\nprojects = "all"\ncapabilities = ["chat_send", "chat_answer", "task_view", "task_act", "terminal_view", "terminal_input"]\n')
    (work / "w/config/web/mock.toml").chmod(0o600)
    # ^ Chrome's own sandbox cannot start inside a task's boundary.
    chrome = work / "chrome"
    chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
    chrome.chmod(0o755)
    browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(work)}
    node = shutil.which("node")

    for scene, (busy, entries) in SCENES.items():
        (chat / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in entries))
        web = subprocess.Popen([wsx, "web", "serve", "mock"], cwd=project, env=env, stdout=subprocess.DEVNULL,
                               stderr=(work / "web.log").open("a"))
        time.sleep(2)
        code = run("web", "pair", "--site", "mock").splitlines()[0].rsplit(" ", 1)[1]
        subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(HERE), scene],
                       cwd=ROOT, env=browser, check=True, timeout=240)
        web.terminate()
        web.wait()
        # ^ The answered thread reads the same in the terminal: its chat alone is drawn.
        for screen in ("chat", "thread") if scene == "working" else ("chat",):
            rows = terminal(scene, screen)
            name = f"{scene}-{screen}-tui-80"
            if scene == "working":
                (cells / f"{name}-today.json").write_text(json.dumps(rows))
                (cells / f"{name}-after.json").write_text(json.dumps(after_tui(rows, screen)))
            else:
                (cells / f"{name}.json").write_text(json.dumps(rows))
    # ^ The painter of the deploy-running pictures.
    subprocess.run([node, str(ROOT / "docs/design/deploy-running/capture.mjs"), "--tui", str(cells), str(HERE)],
                   cwd=ROOT, env=browser, check=True, timeout=180)
finally:
    if host:
        host.close()
    if web and web.poll() is None:
        web.terminate()
    if daemon and daemon.poll() is None:
        subprocess.run([wsx, "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
        daemon.terminate()
