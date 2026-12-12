#!/usr/bin/env python3
"""The built screens of the one Threads list and the main chat's "replying in" line, from a wsx of its own under .work/tl
(its own WSX_HOME and WSX_SOCKET): the web at 390 px (capture.mjs, real presses) and the TUI at 80 columns (the captured
cells drawn by ../deploy-running/capture.mjs). A script stands in for the chat's host and its lead, since no agent runs
inside a task's boundary. Build first (`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/thread-list/capture.py"""
import contextlib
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

base, out = ROOT / ".work/tl", HERE / "built"
shutil.rmtree(base, ignore_errors=True)
out.mkdir(exist_ok=True)
git_as = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]


def chat_host(chat_dir, tmpdir, busy, lead):
    """Answers on the chat's control socket (wsx-core `store::socket_for`) as its host. It takes an owner message into
    the log as read, and is busy until the file `lead` appears: then it writes the lead's reply to that message."""
    folder = Path(tmpdir) / f"wsx-{os.geteuid()}"
    folder.mkdir(mode=0o700, exist_ok=True)
    name = hashlib.sha256(str(chat_dir / "manager.sock").encode()).hexdigest()[:16]
    server = socket.socket(socket.AF_UNIX)
    server.bind(str(folder / f"m-{name}.sock"))
    server.listen()
    host = {"busy": busy, "said": None}

    def log(*entries):
        now = int(time.time() * 1000)
        with (chat_dir / "log.jsonl").open("a") as file:
            file.write("".join(json.dumps({"unix_ms": now, **entry}) + "\n" for entry in entries))

    def take(request):
        if request.get("action") != "say":
            return {}
        said = {key: request[key] for key in ("text", "quote", "thread") if request.get(key) is not None}
        host.update(busy=True, said={"id": 200, **said})
        log({"kind": "message", "from": "owner", **host["said"]}, {"kind": "delivered", "ids": [200]})
        return {"id": 200}

    def serve():
        while True:
            peer, _ = server.accept()
            # ^ A caller that only asks whether a host listens hangs up unread.
            with peer, contextlib.suppress(OSError):
                request = b""
                while part := peer.recv(4096):
                    request += part
                if not request:
                    continue
                answer = take(json.loads(request))
                peer.sendall(json.dumps({"ok": True, "busy": host["busy"], "message": "", **answer}).encode() + b"\n")

    def reply():
        while not lead.exists():
            time.sleep(0.2)
        host["busy"] = False
        said = host["said"]
        log({"kind": "reply", "id": 201, "answers": [said["id"]], "thread": said["thread"],
             "text": "Quiet posts push too now."})

    threading.Thread(target=serve, daemon=True).start()
    threading.Thread(target=reply, daemon=True).start()


def stage(surface, answered=True):
    """A project `demo` whose lead chat has a thread in each state of the list: one that asks the owner, one the owner
    just answered (the lead's turn reads it), a landed task with an unread reply, a quiet one and a past one. Not
    `answered`: the owner has not answered yet, so no turn runs."""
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
        'tasks:\n  minFreeGb: 0\n  land: { auto: false }\n  agent: { model: fake-model }\n'
        '  chats: { model: fake-manager }\n  lead: { name: Rowan }\n')
    run("git", "init", "-q", "-b", "main")
    run("git", "add", ".")
    run(*git_as, "commit", "-qm", "start")
    wsxd = lambda: subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    daemon = wsxd()
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    run("wsx", "chat", "new", "lead", "-p", "demo")
    title = "Search finds a chat by its title"
    run("wsx", "task", "new", title, "--title", title, "-p", "demo")
    # ^ Ends the task host, so nothing writes the record while it is staged.
    run("wsx", "daemon", "stop", "--force")
    daemon.wait(timeout=30)

    store = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-"))
    now = int(time.time() * 1000)
    path = store / "1/task.json"
    record = json.loads(path.read_text())
    record.update(state="landed", created_unix_ms=now - 30 * 60_000, state_unix_ms=now - 7 * 60_000,
                  updated_unix_ms=now - 7 * 60_000)
    record.pop("waiting", None)
    path.write_text(json.dumps(record))

    def said(minutes, number, text, **fields):
        at = now - int(minutes * 60_000)
        kind = fields.pop("kind", "reply" if "answers" in fields else "message")
        who = {"from": "owner"} if kind == "message" else {}
        entry = {"unix_ms": at, "kind": kind, "id": number, "text": text, **who, **fields}
        return [entry, {"unix_ms": at + 1, "kind": "delivered", "ids": [number]}] if kind == "message" else [entry]

    def read(minutes, key):
        return [{"unix_ms": now - int(minutes * 60_000), "kind": "thread_read", "key": key}]

    old, days = "reply-51", 5 * 24 * 60
    entries = [
        *said(days, 50, "How do chat titles sort?"),
        *said(days - 1, 51, "By the last message.", answers=[50]),
        *said(days - 2, 52, "And a title with an emoji?", quote=51, thread=old),
        *said(days - 3, 53, "It keeps its place.", answers=[52], thread=old),
        *read(days - 4, old),
        *said(55, 60, "Which Node version do we ship?"),
        *said(54, 61, "Node 22.", answers=[60]),
        *said(50, 62, "On CI too?", quote=61, thread="reply-61"),
        *said(49, 63, "Yes, CI runs 22 as well.", answers=[62], thread="reply-61"),
        *read(48, "reply-61"),
        {"unix_ms": now - 25 * 60_000, "kind": "message", "id": 70, "from": "events", "text": "#1 landed",
         "short": [{"task": 1, "text": "#1 landed", "state": "landed"}]},
        *said(20, 80, "Plan the web push."),
        *said(19, 81, "Web push: the service worker first, then the page.", answers=[80]),
        *said(16, 82, "Go on.", quote=81, thread="reply-81"),
        *said(12, 90, "Old chats have no title. Rename them?"),
        *said(11, 91, "I can name each from its first message. Keep the old name in the log?", answers=[90], asks=True),
        *said(9, 71, "Yes, land it.", thread="task-1"),
        *said(6, 72, "Search matches chat titles now, on the phone too.", answers=[71], thread="task-1"),
        *said(3, 83, "Should a quiet post push too, or only a reply that asks you?", answers=[82], thread="reply-81", asks=True),
        *(said(1, 92, "Yes, keep the old name.", quote=91, thread="reply-91") if answered else []),
    ]
    chat_dir = store.parent / "chats/lead"
    (chat_dir / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in entries))
    daemon = wsxd()
    chat_host(chat_dir, env["TMPDIR"], answered, work / "lead-replies")
    time.sleep(2)
    return work, demo, env, run, daemon


def stop(env, daemon):
    subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
    daemon.terminate()


# ^ Chrome's own sandbox cannot start inside a task's boundary.
chrome = base / "chrome"
base.mkdir(parents=True, exist_ok=True)
chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
chrome.chmod(0o755)
browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(base)}
node = shutil.which("node")


def web_pictures(journey):
    """`screens`: the built screens. `answer`: the owner answers a thread by real presses and the lead replies."""
    work, demo, env, run, daemon = stage(journey, answered=journey == "screens")
    web = None
    try:
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        site = work / "site.toml"
        site.write_text(f'id = "tl"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
                        '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "files_read", "chat_send", "session_start"]\n'
                        'agent_command = ["/bin/sh"]\n')
        site.chmod(0o600)
        web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=demo, env=env, stdout=subprocess.DEVNULL,
                               stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
        time.sleep(2)
        code = run("wsx", "web", "pair", "--site", site).splitlines()[0].rsplit(" ", 1)[1]
        subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out), journey,
                        str(work / "lead-replies")], cwd=ROOT, env=browser, check=True, timeout=300)
    finally:
        if web:
            web.terminate()
        stop(env, daemon)


def tui_pictures():
    work, demo, env, run, daemon = stage("tui")
    cells = work / "tui"
    cells.mkdir()
    tui = None

    def screen(name, wait=2.0):
        time.sleep(wait)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(texts, styles)]
                    for texts, styles in zip(tui.view.grid, tui.view.styles)]
        (cells / f"tui-{name}-80.json").write_text(json.dumps(rows))
        print(f"--- {name}\n" + "\n".join("".join(cell[0] for cell in row).rstrip() for row in rows))

    try:
        tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=34, cols=80)
        tui.wait_text(r"demo", "Home shows no chat row", seconds=30, idle=0.5)
        tui.send("\r")
        tui.wait_text(r"Rowan · in thread", "the chat shows no replying line", seconds=30, idle=0)
        screen("chat-replying")
        tui.send("T")
        tui.wait_text(r"Threads\s+\d", "the Threads list did not open", seconds=10, idle=0)
        screen("threads")
    finally:
        if tui:
            tui.close()
        stop(env, daemon)
    subprocess.run([node, str(HERE.parent / "deploy-running/capture.mjs"), "--tui", str(cells), str(out)],
                   cwd=ROOT, env=browser, check=True, timeout=120)


if __name__ == "__main__":
    web_pictures("screens")
    web_pictures("answer")
    tui_pictures()
