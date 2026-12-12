#!/usr/bin/env python3
"""The built Settings > Notifications at 390 px (capture.mjs) and a tap on a notification in a real browser (tap.mjs), in a wsx of its own under .work/n640. Build first
(`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/notifications/capture.py"""
import os
import shutil
import socket
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
work = ROOT / ".work/n640"
shutil.rmtree(work, ignore_errors=True)
for name in ("w/state", "w/config/web", "h", "wsx", "t"):
    (work / name).mkdir(parents=True, mode=0o700)
project = work / "wsx"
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


(work / "w/config/config-v2.toml").write_text(f'[[projects]]\nname = "wsx"\npath = "{project}"\n')
subprocess.run(["git", "init", "-q", "-b", "main"], cwd=project, env=env, check=True)
subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "--allow-empty", "-m", "start"],
               cwd=project, env=env, check=True)
daemon = web = None
try:
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    run("status", "--json")
    run("chat", "new", "wsx", "-p", "wsx")
    vapid = run("web", "vapid")
    key = next(line.split('"')[1] for line in vapid.splitlines() if line.strip().startswith("private_key"))
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    site = work / "w/config/web/mock.toml"
    site.write_text(
        f'id = "mock"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files", "terminal"]\n'
        '[access]\nprojects = "all"\ncapabilities = ["chat_send", "task_view", "task_act", "push", "terminal_view"]\n'
        f'[push]\nsubject = "mailto:owner@example.invalid"\nprivate_key = "{key}"\n')
    site.chmod(0o600)
    # ^ Chrome's own sandbox cannot start inside a task's boundary.
    chrome = work / "chrome"
    chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
    chrome.chmod(0o755)
    browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(work)}
    web = subprocess.Popen([wsx, "web", "serve", "mock"], cwd=project, env=env, stdout=subprocess.DEVNULL,
                           stderr=(work / "web.log").open("a"))
    time.sleep(2)
    code = run("web", "pair", "--site", "mock").splitlines()[0].rsplit(" ", 1)[1]
    subprocess.run([shutil.which("node"), str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(HERE)],
                   cwd=ROOT, env=browser, check=True, timeout=240)
    # ^ A tap in a real browser: the worker's own handler moves an open page to the notification's place.
    code = run("web", "pair", "--site", "mock").splitlines()[0].rsplit(" ", 1)[1]
    subprocess.run([shutil.which("node"), str(HERE / "tap.mjs"), f"http://127.0.0.1:{port}", code],
                   cwd=ROOT, env=browser, check=True, timeout=240)
finally:
    if web and web.poll() is None:
        web.terminate()
    if daemon and daemon.poll() is None:
        subprocess.run([wsx, "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
        daemon.terminate()
