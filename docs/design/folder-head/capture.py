#!/usr/bin/env python3
"""Captures web Home with folder headings at 390 px, dark and light, in a wsx of its own under .work/fh: two folders (Later folded,
with its unread dot) and chats of no folder. Run on the build to compare: `python3 -B docs/design/folder-head/capture.py <label>` writes
built/<label>-dark.png, built/<label>-light.png and built/<label>-measure.json (the headings' height from the page) and runs the design lint.
Build first (`cargo build -p wsx -p wsx-daemon`)."""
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

label = sys.argv[1]
from tui_pty import TuiPty  # noqa: E402

work, out = ROOT / ".work/fh", HERE / "built"
shutil.rmtree(work, ignore_errors=True)
out.mkdir(exist_ok=True)
for name in ("w/state", "w/config", "h", "demo", "t"):
    (work / name).mkdir(parents=True, mode=0o700)
demo = work / "demo"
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
    folders = {"alpha": "Work", "beta": "Work", "gamma": "Work", "delta": "Later", "epsilon": None, "zeta": None}
    for name in folders:
        run("wsx", "chat", "new", name, "-p", "demo")
    chats = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-")).parent / "chats"
    now = int(time.time() * 1000)
    # ^ Short conversations, written as the host logs one: no agent starts inside a task's boundary.
    for at, name in enumerate(folders):
        (chats / name / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in [
            {"id": 1, "unix_ms": now - (at + 1) * 60_000 - 10_000, "kind": "message", "from": "owner", "text": f"Check part {name}."},
            {"id": 2, "unix_ms": now - (at + 1) * 60_000, "kind": "reply", "answers": [1], "text": f"Part {name} is fine."},
        ]))
        if folders[name]:
            (chats / name / "folder").write_text(folders[name])

    # ^ The wsx TUI is what registers the config's projects with wsxd: open it once, so the web lists them.
    tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=18, cols=80)
    try:
        tui.wait_text(r"epsilon", "Home shows the chats", seconds=30, idle=0.5)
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
    browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(work), "WSX_FH_PROJECT": next(path.name for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-"))}
    node = shutil.which("node")
    subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out), label], cwd=ROOT, env=browser, check=True, timeout=300)
finally:
    if web:
        web.terminate()
    if daemon and daemon.poll() is None:
        subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
        daemon.terminate()
