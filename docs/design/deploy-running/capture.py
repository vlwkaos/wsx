#!/usr/bin/env python3
"""Captures the chat while a deploy runs and after it (live, failed: those two end notes are staged), dark and light on the web, in a wsx of its own under .work/dr: the web at 390 px
(capture.mjs, with the keyboard closed and open) and the TUI at 80 columns, into built/. The deploy
is a real `wsx project deploy` whose command waits for a file. Build first (`cargo build -p wsx -p wsx-daemon`), then,
from the repository:
    python3 -B docs/design/deploy-running/capture.py"""
import json
import os
import re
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

work, out = ROOT / ".work/dr", HERE / "built"
shutil.rmtree(work, ignore_errors=True)
out.mkdir(exist_ok=True)
for name in ("w/state", "w/config", "h", "demo", "t", "tui"):
    (work / name).mkdir(parents=True, mode=0o700)
demo, go, cells = work / "demo", work / "go", work / "tui"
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
    "tasks:\n  minFreeGb: 0\n  chats: { model: fake-manager }\n  deploy:\n"
    f"    command: 'while [ ! -e {go} ]; do sleep 0.2; done'\n")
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
    run("wsx", "chat", "new", "lead", "-p", "demo")
    store = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-"))
    log = store.parent / "chats/lead/log.jsonl"
    now = int(time.time() * 1000)
    # ^ No agent starts inside a task's boundary, and the lead would take a turn on a deploy's news and say it stopped: the
    # project is stopped (`wsx project stop`), so only an owner message starts a turn.
    (store / "stopped.json").write_text(json.dumps({"since_ms": now}))
    # ^ A short conversation, written as the host logs one: no agent starts inside a task's boundary.
    conversation = [
        {"id": 1, "unix_ms": now - 600_000, "kind": "message", "from": "owner", "text": "Land the search fix."},
        {"unix_ms": now - 595_000, "kind": "delivered", "ids": [1]},
        {"id": 2, "unix_ms": now - 590_000, "kind": "reply", "answers": [1], "text": "Landed. The deploy runs after it."},
    ]
    log.write_text("".join(json.dumps(entry) + "\n" for entry in conversation))
    base_size = log.stat().st_size

    def since(minutes):
        """The running record, as if its run had started `minutes` ago."""
        record = store / "deploying.json"
        deadline = time.monotonic() + 30
        while not record.exists():
            assert time.monotonic() < deadline, "no running record"
            time.sleep(0.1)
        value = json.loads(record.read_text())
        value["since_unix_ms"] -= minutes * 60_000
        record.write_text(json.dumps(value))

    def save(tui, name):
        time.sleep(1)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(line, styles)]
                    for line, styles in zip(tui.view.grid, tui.view.styles)]
        (cells / f"tui-{name}-80.json").write_text(json.dumps(rows))
        print(f"--- {name}\n{tui.text()}")
        return tui.text().splitlines()

    tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=18, cols=80)
    try:
        tui.wait_text(r"demo", "Home shows no chat row", seconds=30, idle=0.5)
        tui.send("\r")
        tui.wait_text(r"Landed\. The deploy runs", "the chat did not open", seconds=30, idle=0.5)
        def until(label, text):
            deadline = time.monotonic() + 30
            while text not in tui.text():
                assert time.monotonic() < deadline, f"{label}: {tui.text()}"
                time.sleep(0.5)

        run("wsx", "project", "deploy", "-p", "demo")
        since(7)
        tui.wait_text(r"> deploying [0-9a-f]{8} · 7m", "no deploy words over the message line", seconds=30, idle=0.5)
        running = save(tui, "running")
        assert sum("deploying" in line for line in running) == 1, f"the deploy is on more than one line: {running}"
        at = next(n for n, line in enumerate(running) if "deploying" in line)
        assert re.match(r"\s*> deploying [0-9a-f]{8} · 7m", running[at]), f"the deploy line is not the words: {running[at]!r}"
        assert at == len(running) - 3, f"the deploy line is not the row over the message line: {running}"
        kept = log.stat().st_size
        go.touch()
        until("the end note", "\u2713 deployed")
        # ^ One deploy is one note: the real end gives way to the entry each state stages (a deploy that put task 640 live: no
        # task lands in this fixture).
        os.truncate(log, kept)
        with log.open("a") as out_log:
            out_log.write(json.dumps({"unix_ms": int(time.time() * 1000), "kind": "deploy_ended", "release": False, "ok": True,
                                      "commit": "51b6aecd0000", "live": [640]}) + "\n")
        until("the live note", "\u2713 #640 live")
        assert "deploying " not in tui.text(), tui.text()
        live = save(tui, "live")
        os.truncate(log, kept)
        with log.open("a") as out_log:
            out_log.write(json.dumps({"unix_ms": int(time.time() * 1000), "kind": "deploy_ended", "release": False, "ok": False,
                                      "commit": "51b6aecd0000"}) + "\n")
        until("the failure", "\u2717 deploy failed")
        failed = save(tui, "failed")
        print("TUI: the deploy is the row over the message line, none on the key bar; it ends as the notes",
              [line.strip() for line in live + failed if "\u2713" in line or "\u2717" in line])
    finally:
        tui.close()

    # ^ The web starts from the short conversation again.
    os.truncate(log, base_size)
    go.unlink(missing_ok=True)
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
    wsx = json.dumps({"cwd": str(demo), "env": env, "go": str(go), "record": str(store / "deploying.json"), "log": str(log)})
    subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out), wsx], cwd=ROOT, env=browser, check=True, timeout=300)
    subprocess.run([node, str(HERE / "capture.mjs"), "--tui", str(cells), str(out)], cwd=ROOT, env=browser, check=True, timeout=120)
finally:
    go.touch()
    if web:
        web.terminate()
    if daemon and daemon.poll() is None:
        subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
        daemon.terminate()
