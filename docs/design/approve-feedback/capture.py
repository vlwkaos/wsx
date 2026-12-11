#!/usr/bin/env python3
"""The built screens of docs/design/approve-feedback, from a wsx of its own under .work/af (its own WSX_HOME and
WSX_SOCKET): the web at 390 px (capture.mjs, real presses) and the TUI at 80 columns (the captured cells drawn by
deploy-running/capture.mjs). Build first (`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/approve-feedback/capture.py"""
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

base, out = ROOT / ".work/af", HERE / "built"
shutil.rmtree(base, ignore_errors=True)
out.mkdir(exist_ok=True)
git_as = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]
INSTALL = "Approve run: ./serve.sh install"


def stage(surface):
    """A project `demo` with a task that waits to land with two things to check, one that runs, one that stopped and a
    landed one; in its main chat two asks for a run (one whose command fails), a reply that answered in the task's
    thread (a card) and a thread read days ago (past)."""
    work = base / surface
    for name in ("w/state", "w/config", "h", "demo", "t"):
        (work / name).mkdir(parents=True, mode=0o700)
    demo = work / "demo"
    env = {
        "HOME": str(work / "h"), "WSX_HOME": str(work / "w"), "WSX_SOCKET": str(work / "w/state/wsx.sock"),
        "WSX_DAEMON_BIN": str(ROOT / "target/debug/wsxd"), "WSX_EXIT_WITH_PID": str(os.getpid()), "TMPDIR": str(work / "t"),
        "PATH": f"{ROOT / 'target/debug'}:/usr/bin:/bin", "SHELL": "/bin/sh", "TERM": "xterm-256color",
        "LANG": "en_US.UTF-8", "GIT_CEILING_DIRECTORIES": str(work),
    }

    def run(*argv, cwd=demo):
        done = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, capture_output=True, text=True, timeout=90)
        assert done.returncode == 0, (argv, done.stdout, done.stderr)
        return done.stdout

    (work / "w/config/config-v2.toml").write_text(f'[[projects]]\nname = "demo"\npath = "{demo}"\n')
    (demo / "wsx.config.yml").write_text(
        'tasks:\n  minFreeGb: 0\n  land: { auto: false }\n  agent: { model: fake-model }\n  checks:\n    - "true"\n'
        '  chats: { model: fake-manager }\n')
    (demo / "serve.sh").write_text('#!/bin/sh\nsleep 1\ncase $1 in\ninstall) echo installed ;;\n'
                                   '*) echo "port 4699 is in use" >&2; exit 1 ;;\nesac\n')
    (demo / "serve.sh").chmod(0o755)
    run("git", "init", "-q", "-b", "main")
    run("git", "add", ".")
    run(*git_as, "commit", "-qm", "start")
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    run("wsx", "chat", "new", "lead", "-p", "demo")
    titles = ["Search finds a chat by its title"]
    titles += ["Chat titles keep their emoji", "Web push reaches the phone", "Home sorts chats by last message"]
    for number, title in enumerate(titles, 1):
        run("wsx", "task", "new", title, "--title", title, "-p", "demo", *(["--after", "1", "--because", "needs"] if number == 2 else []))
    # ^ Ends the task hosts, so nothing writes the records while they are staged.
    run("wsx", "daemon", "stop", "--force")
    daemon.wait(timeout=30)

    store = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-"))
    now = int(time.time() * 1000)
    folder = store / "1"
    record = json.loads((folder / "task.json").read_text())
    copy = Path(record["working_copy"])
    (copy / "search.rs").write_text("search: match chat titles\n")
    run("git", "add", "search.rs", cwd=copy)
    run(*git_as, "commit", "-qm", "search: match chat titles", cwd=copy)
    commit = run("git", "rev-parse", "HEAD", cwd=copy).strip()
    run("git", "update-ref", "refs/wsx/task/1/r1", commit, cwd=copy)
    entered = now - 3 * 60_000
    record.update(state="ready", revision=1, paths=["search.rs"], paths_total=1, commits=1, created_unix_ms=entered - 600_000,
                  state_unix_ms=entered, updated_unix_ms=entered)
    record.pop("waiting", None)
    (folder / "task.json").write_text(json.dumps(record))
    # ^ #2 stays as made: it waits for #1, so it is in progress.
    for number, state in enumerate(("failed", "landed"), 3):
        path = store / str(number) / "task.json"
        other = json.loads(path.read_text())
        other.update(state=state, created_unix_ms=entered - 500_000 + number, state_unix_ms=entered - 60_000 * number,
                     updated_unix_ms=entered - 60_000 * number)
        other.pop("waiting", None)
        path.write_text(json.dumps(other))
    checks = [{"check": check, "where": "/#/search", "captures": [], "poster": "", "pass_if": pass_if} for check, pass_if in (
        ("A long chat title ends in … on a phone", "the time stays on the line"),
        ("The matched words stand out in the title", "you see why the row matched"))]
    (folder / "result.json").write_text(json.dumps({"revision": 1, "result": {
        "status": "done", "summary": "Search now matches a chat's title. The checks pass.", "decisions": [],
        "changed": ["Search finds a chat by its title"], "evidence": [], "human_verify": checks, "left_open": [],
        "artifacts": [], "notes": "", "memo": ""}, "checks": [
        {"command": "true", "exit": 0, "timed_out": False, "output": "", "ms": 900}], "denials": []}))
    with (folder / "log.jsonl").open("a") as log:
        for event in ({"kind": "result", "status": "done", "summary": "Search now matches a chat's title."},
                      {"kind": "revision", "revision": 1, "commit": commit, "base": record["base"], "paths_total": 1}):
            log.write(json.dumps({"unix_ms": entered, **event}) + "\n")
    (store / "checks.jsonl").write_text("".join(json.dumps(
        {"id": f"c{at}", "task": 1, "revision": 1, "commit": commit, **{key: check[key] for key in ("check", "where", "pass_if")},
         "captures": [], "state": "open", "unix_ms": entered - 1}) + "\n" for at, check in enumerate(checks, 1)))

    # ^ Two turns of the main chat that each ask for a run; the request is stamped inside its turn.
    def asked(request, number, said, argv, why, reply, minutes):
        at = now - minutes * 60_000
        return [
            {"unix_ms": at, "kind": "message", "id": number, "from": "owner", "text": said},
            {"unix_ms": at + 1, "kind": "delivered", "ids": [number]},
            {"unix_ms": at + 20_000, "kind": "reply", "id": number + 1, "answers": [number], "text": reply, "asks": True},
        ], {"kind": "request", "id": request, "action": "run", "chat": "lead",
            "run": {"argv": argv, "cwd": str(demo), "why": why}, "unix_ms": at + 10_000}

    turns = [
        asked("a1", 101, "Check the web server's port.", ["./serve.sh", "check"], "reads the port the server would take",
              "I have to run the check outside my sandbox. Approve it here.", 9),
        asked("a2", 103, "Install the web server as a service.", ["./serve.sh", "install"], "registers a login item",
              "The install registers a login item, so it needs your approval.", 2),
    ]

    def said(minutes, number, text, **fields):
        at = now - minutes * 60_000
        kind = fields.pop("kind", "message")
        who = {"from": "owner"} if kind == "message" else {}
        entry = {"unix_ms": at, "kind": kind, "id": number, "text": text, **who, **fields}
        return [entry, {"unix_ms": at + 1, "kind": "delivered", "ids": [number]}] if who else [entry]

    old, days = "reply-51", 5 * 24 * 60
    past = [*said(days, 50, "How do chat titles sort?"),
            *said(days - 1, 51, "By the last message.", kind="reply", answers=[50]),
            *said(days - 2, 52, "And a title with an emoji?", quote=51, thread=old),
            *said(days - 3, 53, "It keeps its place.", kind="reply", answers=[52], thread=old),
            {"unix_ms": now - (days - 4) * 60_000, "kind": "thread_read", "key": old}]
    answered = [*said(4, 110, "Is the title search ready?"),
                *said(3, 111, "Yes: it matches titles now. Two things to check below.", kind="reply", answers=[110], thread="task-1"),
                *said(3, 112, "", kind="reply", answers=[110], see=111)]
    log = store.parent / "chats/lead/log.jsonl"
    entries = [*past, *turns[0][0], *answered, *turns[1][0]]
    log.write_text("".join(json.dumps(entry) + "\n" for entry in entries))
    (store / "approvals.jsonl").write_text("".join(json.dumps(request) + "\n" for _, request in turns))
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # ^ The repo's service, as an opened chat starts it: it writes the chat's lines about decisions and runs.
    service = subprocess.Popen([str(ROOT / "target/debug/wsx"), "task", "repo-host", store.name], cwd=demo, env=env,
                               stdout=subprocess.DEVNULL, stderr=(work / "repo.log").open("w"))
    time.sleep(5)
    assert service.poll() is None, (work / "repo.log").read_text()
    return work, demo, env, run, daemon, service


def stop(env, daemon, service):
    service.terminate()
    subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
    daemon.terminate()


# ^ Chrome's own sandbox cannot start inside a task's boundary.
chrome = base / "chrome"
base.mkdir(parents=True, exist_ok=True)
chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
chrome.chmod(0o755)
browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(base)}
node = shutil.which("node")


def web_pictures(lists=False):
    work, demo, env, run, daemon, service = stage("lists" if lists else "web", others=lists)
    web = None
    try:
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        site = work / "site.toml"
        site.write_text(f'id = "af"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
                        '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "files_read", "chat_send", "session_start"]\n'
                        'agent_command = ["/bin/sh"]\n')
        site.chmod(0o600)
        web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=demo, env=env, stdout=subprocess.DEVNULL,
                               stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
        time.sleep(2)
        code = run("wsx", "web", "pair", "--site", site).splitlines()[0].rsplit(" ", 1)[1]
        subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out), *(["lists"] if lists else [])], cwd=ROOT,
                       env=browser, check=True, timeout=300)
    finally:
        if web:
            web.terminate()
        stop(env, daemon, service)


def web_pictures():
    work, demo, env, run, daemon, service = stage("web")
    web = None
    try:
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        site = work / "site.toml"
        site.write_text(f'id = "af"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
                        '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "files_read", "chat_send", "session_start"]\n'
                        'agent_command = ["/bin/sh"]\n')
        site.chmod(0o600)
        web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=demo, env=env, stdout=subprocess.DEVNULL,
                               stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
        time.sleep(2)
        code = run("wsx", "web", "pair", "--site", site).splitlines()[0].rsplit(" ", 1)[1]
        subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out)], cwd=ROOT,
                       env=browser, check=True, timeout=300)
    finally:
        if web:
            web.terminate()
        stop(env, daemon, service)


def tui_pictures():
    work, demo, env, run, daemon, service = stage("tui")
    cells = work / "tui"
    cells.mkdir()
    tui = None

    def screen(name, wait=2.0):
        time.sleep(wait)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(texts, styles)]
                    for texts, styles in zip(tui.view.grid, tui.view.styles)]
        # ^ No chat agent starts inside a task's boundary: the host's line that says so is not part of the screen.
        rows = [[] if "cannot start the chat agent" in "".join(cell[0] for cell in row) else row for row in rows]
        (cells / f"tui-{name}-80.json").write_text(json.dumps(rows))
        print(f"--- {name}\n" + "\n".join("".join(cell[0] for cell in row).rstrip() for row in rows))

    def send(*keys):
        for key in keys:
            tui.send(key)
            time.sleep(0.8)

    try:
        tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=30, cols=80)
        tui.wait_text(r"demo", "Home shows no chat row", seconds=30, idle=0.5)
        send("\r", "\t")
        screen("a-asked")

        def footer():
            with tui.view.lock:
                return "".join(tui.view.grid[-1])

        for _ in range(8):
            if "(y)" in footer():
                break
            send("\t")
        send("y", "y")
        screen("b-decided", 6)
        send("T")
        screen("g-threads")
        send("j", "\r")
        screen("h-thread")
    finally:
        if tui:
            tui.close()
        stop(env, daemon, service)
    subprocess.run([node, str(HERE.parent / "deploy-running/capture.mjs"), "--tui", str(cells), str(out)],
                   cwd=ROOT, env=browser, check=True, timeout=120)


if __name__ == "__main__":
    web_pictures()
    tui_pictures()
