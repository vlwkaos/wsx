#!/usr/bin/env python3
"""The Threads list of a chat with two tasks that wait for the owner to check, from a wsx of its own under
.work/trw (its own WSX_HOME and WSX_SOCKET), at 390 px in the dark (capture.mjs). Build first
(`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/thread-row-words/capture.py"""
import json
import os
import shutil
import socket
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
base, out = ROOT / ".work/trw", HERE / "built"
shutil.rmtree(base, ignore_errors=True)
out.mkdir(exist_ok=True)
git_as = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]

work = base / "s"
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
daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
deadline = time.monotonic() + 30
while not Path(env["WSX_SOCKET"]).exists():
    assert time.monotonic() < deadline, "wsxd did not start"
    time.sleep(0.1)
run("wsx", "chat", "new", "lead", "-p", "demo")
titles = ["Search finds a chat by its title", "Settings keep their place after a reload", "Web push says who wrote", "Old chats get a title"]
for title in titles:
    run("wsx", "task", "new", title, "--title", title, "-p", "demo")
# ^ Ends the task host, so nothing writes the records while they are staged.
run("wsx", "daemon", "stop", "--force")
daemon.wait(timeout=30)

store = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-"))
now = int(time.time() * 1000)
# ^ #1 and #2 are ready with items to check (one and three); #3 is the lead's turn; #4 is landed.
items = {1: ["The search box finds a chat by a word of its title\nOn the phone too."],
         2: ["The scroll position stays after a reload", "The open panel is the one you left", "The theme does not flash"]}
lines, n = [], 0
for task, texts in items.items():
    path = store / f"{task}/task.json"
    record = json.loads(path.read_text())
    record.update(state="ready", revision=1, created_unix_ms=now - 90 * 60_000, state_unix_ms=now - 20 * 60_000 * task,
                  updated_unix_ms=now - 20 * 60_000 * task)
    record.pop("waiting", None)
    path.write_text(json.dumps(record))
    for text in texts:
        n += 1
        at = now - (25 * task + n) * 60_000
        lines.append({"id": f"c{n}", "task": task, "revision": 1, "commit": "abc", "check": text, "where": "web 390 px",
                      "pass_if": "it does", "state": "open", "unix_ms": at, "added_unix_ms": at})
for task, state in ((3, "working"), (4, "landed")):
    path = store / f"{task}/task.json"
    record = json.loads(path.read_text())
    record.update(state=state, created_unix_ms=now - 90 * 60_000, state_unix_ms=now - 5 * 60_000 * task,
                  updated_unix_ms=now - 5 * 60_000 * task)
    record.pop("waiting", None)
    path.write_text(json.dumps(record))
(store / "checks.jsonl").write_text("".join(json.dumps(line) + "\n" for line in lines))
chat_dir = store.parent / "chats/lead"
entries = [{"unix_ms": now - 100 * 60_000, "kind": "message", "id": 1, "from": "owner", "text": "Start the three."},
           {"unix_ms": now - 100 * 60_000 + 1, "kind": "delivered", "ids": [1]},
           {"unix_ms": now - 99 * 60_000, "kind": "reply", "id": 2, "answers": [1], "text": "Started #1, #2 and #3."},
           {"unix_ms": now - 8 * 60_000, "kind": "reply", "id": 3, "answers": [1], "thread": "task-3",
            "text": "Reading how a push names its writer."},
           {"unix_ms": now - 9 * 60_000, "kind": "message", "id": 4, "from": "events", "text": "#4 landed",
            "short": [{"task": 4, "text": "#4 landed", "state": "landed"}]},
           {"unix_ms": now - 7 * 60_000, "kind": "reply", "id": 5, "answers": [1], "thread": "task-4",
            "text": "Old chats have a title now."},
           {"unix_ms": now - 6 * 60_000, "kind": "thread_read", "key": "task-4"}]
(chat_dir / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in entries))
daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(2)

chrome = base / "chrome"
chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
chrome.chmod(0o755)
browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(base)}
web = None
try:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    site = work / "site.toml"
    site.write_text(f'id = "trw"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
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
    daemon.terminate()
