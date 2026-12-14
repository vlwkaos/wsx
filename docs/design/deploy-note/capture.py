#!/usr/bin/env python3
"""The built screens of a deploy's end note and the sheet it opens (web at 390 px, real presses), from a wsx of its own
under .work/dn (its own WSX_HOME and WSX_SOCKET). A script stands in for the chat's host, since no agent runs inside a
task's boundary. Build first (`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/deploy-note/capture.py"""
import contextlib
import hashlib
import json
import os
import shutil
import socket
import subprocess
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
base, out = ROOT / ".work/dn", HERE / "built"
shutil.rmtree(base, ignore_errors=True)
out.mkdir(exist_ok=True)
git_as = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]


def chat_host(chat_dir, tmpdir):
    """Answers on the chat's control socket (wsx-core `store::socket_for`) as an idle host."""
    folder = Path(tmpdir) / f"wsx-{os.geteuid()}"
    folder.mkdir(mode=0o700, exist_ok=True)
    name = hashlib.sha256(str(chat_dir / "manager.sock").encode()).hexdigest()[:16]
    server = socket.socket(socket.AF_UNIX)
    server.bind(str(folder / f"m-{name}.sock"))
    server.listen()

    def serve():
        while True:
            peer, _ = server.accept()
            with peer, contextlib.suppress(OSError):
                while peer.recv(4096):
                    pass
                peer.sendall(json.dumps({"ok": True, "busy": False, "message": ""}).encode() + b"\n")

    threading.Thread(target=serve, daemon=True).start()


work = base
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
    return done.stdout.strip()


def wsxd():
    return subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def stage():
    """A project `demo` with a history of commits, two landed tasks, and a main chat that ends with three deploy notes:
    one that put both tasks live (its range starts at the previous deploy), one of no task (its commits only) and a
    failed one (its output). A deploy record of the failed one holds its output."""
    (work / "w/config/config-v2.toml").write_text(f'[[projects]]\nname = "demo"\npath = "{demo}"\n')
    (demo / "wsx.config.yml").write_text(
        'tasks:\n  minFreeGb: 0\n  land: { auto: false }\n  agent: { model: fake-model }\n'
        '  chats: { model: fake-manager }\n  lead: { name: Rowan }\n')
    run("git", "init", "-q", "-b", "main")
    ids = []
    for subject in ("start", "web: the chat chip opens its thread", "chats: a deploy note carries its tasks",
                    "docs: deploy and release", "dev.sh: the lead comment is right", "docs: the composer line limit",
                    "tests: a range lists its commits"):
        run(*git_as, "commit", "-q", "--allow-empty", "-m", subject)
        ids.append(run("git", "rev-parse", "HEAD"))
    daemon = wsxd()
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    run("wsx", "chat", "new", "lead", "-p", "demo")
    titles = ["Chat chip opens its thread", "Deploy note in the main chat"]
    for title in titles:
        run("wsx", "task", "new", title, "--title", title, "-p", "demo")
    run("wsx", "daemon", "stop", "--force")
    daemon.wait(timeout=30)
    store = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-"))
    now = int(time.time() * 1000)
    for number in (1, 2):
        path = store / f"{number}/task.json"
        record = json.loads(path.read_text())
        record.update(state="landed", created_unix_ms=now - 90 * 60_000, state_unix_ms=now - 40 * 60_000,
                      updated_unix_ms=now - 40 * 60_000)
        record.pop("waiting", None)
        path.write_text(json.dumps(record))
    failed_at = now - 5 * 60_000
    (store / "deploys.jsonl").write_text(json.dumps({
        "kind": "deploy", "commit": ids[6], "exit": 1, "unix_ms": failed_at, "duration_ms": 9000,
        "output": "error: linking with `cc` failed: exit status: 1\nld: library not found for -lssl\n"
                  "deploy command exited 1"}) + "\n")

    def said(minutes, number, text, **fields):
        at = now - int(minutes * 60_000)
        kind = fields.pop("kind", "reply" if "answers" in fields else "message")
        who = {"from": "owner"} if kind == "message" else {}
        entry = {"unix_ms": at, "kind": kind, "id": number, "text": text, **who, **fields}
        return [entry, {"unix_ms": at + 1, "kind": "delivered", "ids": [number]}] if kind == "message" else [entry]

    def ended(minutes, number, **fields):
        return [{"unix_ms": now - int(minutes * 60_000), "kind": "deploy_ended", "id": number, "release": False, **fields}]

    entries = [
        *said(80, 10, "Ship the chip and the note."),
        *said(79, 11, "Both landed. Deploying them.", answers=[10]),
        *ended(60, 12, ok=True, commit=ids[3], live=[1, 2], since=ids[0], at=now - 60 * 60_000),
        *said(30, 13, "Tidying the docs next."),
        *said(29, 14, "Done: two small commits.", answers=[13]),
        *ended(20, 15, ok=True, commit=ids[5], live=[], since=ids[3], at=now - 20 * 60_000),
        *ended(5, 16, ok=False, commit=ids[6], live=[], since=ids[5], at=failed_at),
    ]
    chat_dir = store.parent / "chats/lead"
    (chat_dir / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in entries))
    daemon = wsxd()
    chat_host(chat_dir, env["TMPDIR"])
    time.sleep(2)
    return daemon


# ^ Chrome's own sandbox cannot start inside a task's boundary.
chrome = base / "chrome"
chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
chrome.chmod(0o755)
browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(base)}

daemon, web = None, None
try:
    daemon = stage()
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    site = work / "site.toml"
    site.write_text(f'id = "dn"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
                    '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "files_read", "chat_send", "session_start"]\n'
                    'agent_command = ["/bin/sh"]\n')
    site.chmod(0o600)
    web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=demo, env=env, stdout=subprocess.DEVNULL,
                           stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
    time.sleep(2)
    code = run("wsx", "web", "pair", "--site", site).splitlines()[0].rsplit(" ", 1)[1]
    subprocess.run([shutil.which("node"), str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out)],
                   cwd=ROOT, env=browser, check=True, timeout=300)
finally:
    if web:
        web.terminate()
    subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
    if daemon:
        daemon.terminate()
