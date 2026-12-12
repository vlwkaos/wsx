#!/usr/bin/env python3
"""Captures a chat row's project on its first line (`web-income · iam-studio`, no agent's name) over its unread message, in a wsx of
its own under .work/hpl: the web at 390 px dark and light, a long project name cut (capture.mjs, which also runs the design
lint) and the TUI's Home and Activity at 80 columns, into built/. Build first (`cargo build -p wsx -p wsx-daemon`), then,
from the repository:
    python3 -B docs/design/home-project-line/capture.py"""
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

work, out = ROOT / ".work/hpl", HERE / "built"
shutil.rmtree(work, ignore_errors=True)
out.mkdir(exist_ok=True)
PROJECTS = (("iam-studio", "web-income", "Rowan"), ("brand-identity-design-system-2027", "launch-page", "Juniper"))
for name in ("w/state", "w/config", "h", "t", "tui", *(project for project, _, _ in PROJECTS)):
    (work / name).mkdir(parents=True, mode=0o700)
demo, cells = work / PROJECTS[0][0], work / "tui"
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


(work / "w/config/config-v2.toml").write_text("".join(f'[[projects]]\nname = "{project}"\npath = "{work / project}"\n' for project, _, _ in PROJECTS))
for project, _, _ in PROJECTS:
    (work / project / "wsx.config.yml").write_text("tasks:\n  minFreeGb: 0\n  chats: { model: fake-manager }\n")
    for argv in (("git", "init", "-q", "-b", "main"), ("git", "add", "."), ("git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-qm", "start")):
        subprocess.run(argv, cwd=work / project, env=env, check=True, capture_output=True)

daemon = web = None
try:
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    now = int(time.time() * 1000)
    for project, name, lead in PROJECTS:
        run("wsx", "chat", "new", f"main-{name}", "-p", project)  # ^ The project's first chat is its main chat.
        run("wsx", "chat", "new", name, "-p", project)
        run("wsx", "chat", "rename", name, "--lead", lead, "-p", project)
        chats = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith(f"{project}-")).parent / "chats"
        # ^ A short conversation, written as the host logs one (no agent starts inside a task's boundary); the lead's
        # answer is the chat's unread message.
        (chats / name / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in [
            {"id": 1, "unix_ms": now - 130_000, "kind": "message", "from": "owner", "text": "Where does the income page stand?"},
            {"id": 2, "unix_ms": now - 120_000, "kind": "reply", "answers": [1], "text": "The page is built; one nit left on the copy of the pricing table."},
        ]))

    tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=20, cols=80)
    try:
        tui.wait_text(r"web-income", "Home shows no chat row", seconds=30, idle=0.5)
        time.sleep(1)
        home_text = tui.text()

        def grab(name):
            with tui.view.lock:
                rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(line, styles)]
                        for line, styles in zip(tui.view.grid, tui.view.styles)]
            (cells / f"{name}.json").write_text(json.dumps(rows))

        grab("tui-home-80")
        tui.send(b"\t")
        tui.wait_text(r"Rowan: ", "Activity shows no row", seconds=30, idle=0.5)
        time.sleep(1)
        grab("tui-activity-80")
        print(home_text, tui.text(), sep="\n")
        assert "web-income · iam-studio" in home_text and "Rowan ·" not in home_text, home_text
        activity = tui.text().splitlines()
        first = next(at for at, line in enumerate(activity) if "web-income · main · iam-studio" in line)
        assert "Rowan: The page is built" in activity[first + 1] and "iam-studio" not in activity[first + 1], activity[first + 1]
        home = home_text.splitlines()
        first = next(at for at, line in enumerate(home) if "web-income · iam-studio" in line)
        assert "The page is built" in home[first + 1] and "iam-studio" not in home[first + 1], home[first + 1]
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
