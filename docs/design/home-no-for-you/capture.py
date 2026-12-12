#!/usr/bin/env python3
"""Captures Home with no For you entry, in a wsx of its own under .work/hn: the web at 390 px dark (capture.mjs, which also
asserts that the list starts with the chats and runs the design lint) and the TUI at 80 columns, into built/. Build first
(`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/home-no-for-you/capture.py"""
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
sys.path.insert(0, str(ROOT / "scripts"))
from tui_pty import TuiPty  # noqa: E402

work, out = ROOT / ".work/hn", HERE / "built"
shutil.rmtree(work, ignore_errors=True)
out.mkdir(exist_ok=True)
for name in ("w/state", "w/config", "h", "demo", "t", "tui"):
    (work / name).mkdir(parents=True, mode=0o700)
demo, cells = work / "demo", work / "tui"
env = {
    "HOME": str(work / "h"), "WSX_HOME": str(work / "w"), "WSX_SOCKET": str(work / "w/state/wsx.sock"),
    "WSX_DAEMON_BIN": str(ROOT / "target/debug/wsxd"), "WSX_EXIT_WITH_PID": str(os.getpid()), "TMPDIR": str(work / "t"),
    "PATH": f"{ROOT / 'target/debug'}:/usr/bin:/bin", "SHELL": "/bin/sh", "TERM": "xterm-256color", "LANG": "en_US.UTF-8",
    "GIT_CEILING_DIRECTORIES": str(work),
}


def run(*argv):
    done = subprocess.run(list(map(str, argv)), cwd=demo, env=env, capture_output=True, text=True, timeout=90)
    assert done.returncode == 0, (argv, done.stdout, done.stderr)
    return done.stdout


(work / "w/config/config-v2.toml").write_text(f'[[projects]]\nname = "demo"\npath = "{demo}"\n')
(demo / "wsx.config.yml").write_text(
    "tasks:\n  minFreeGb: 0\n  chats: { model: fake-manager }\n"
    )
run("git", "init", "-q", "-b", "main")
run("git", "add", ".")
run("git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-qm", "start")

daemon = web = None
try:
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    for name in ("lead", "qa"):
        run("wsx", "chat", "new", name, "-p", "demo")
    chats = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-")).parent / "chats"
    now = int(time.time() * 1000)
    # ^ Short conversations, written as the host logs one: no agent starts inside a task's boundary.
    for name, words, ago in (("lead", ("Land the search fix.", "Landed. Nothing else waits."), 5), ("qa", ("Check the empty state.", "It reads right; one nit on the copy."), 40)):
        (chats / name / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in [
            {"id": 1, "unix_ms": now - ago * 60_000 - 10_000, "kind": "message", "from": "owner", "text": words[0]},
            {"id": 2, "unix_ms": now - ago * 60_000, "kind": "reply", "to": [1], "text": words[1]},
        ]))

    tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=18, cols=80)
    try:
        tui.wait_text(r"qa", "Home shows no chat row", seconds=30, idle=0.5)
        time.sleep(1)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(line, styles)]
                    for line, styles in zip(tui.view.grid, tui.view.styles)]
        (cells / "tui-home-80.json").write_text(json.dumps(rows))
        screen = tui.text()
        print(screen)
        assert "For you" not in screen and "FOR YOU" not in screen, screen
        assert "Home" in screen and "Activity" in screen and "Routines" in screen, screen
    finally:
        tui.close()

    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    site = work / "site.toml"
    site.write_text(f'id = "dr"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files", "terminal"]\n'
                    '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "chat_send", "terminal_view", "terminal_input", "session_start"]\nagent_command = ["/bin/sh"]\n')
    site.chmod(0o600)
    web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=demo, env=env, stdout=subprocess.DEVNULL,
                           stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
    time.sleep(2)
    code = run("wsx", "web", "pair", "--site", site).splitlines()[0].rsplit(" ", 1)[1]
    # ^ Chrome's own sandbox cannot start inside a task's boundary either.
    chrome = work / "chrome"
    chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
    chrome.chmod(0o755)
    browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(work)}
    node = shutil.which("node")
    subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out)], cwd=ROOT, env=browser, check=True, timeout=300)
    subprocess.run([node, str(HERE / "capture.mjs"), "--tui", str(cells), str(out)], cwd=ROOT, env=browser, check=True, timeout=120)
finally:
    if web:
        web.terminate()
    if daemon and daemon.poll() is None:
        subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
        daemon.terminate()
