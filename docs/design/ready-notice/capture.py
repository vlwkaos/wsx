#!/usr/bin/env python3
"""Stages three ready tasks (#1 with two To check items, #2 with none, #3 that changed nothing) in a wsx of their own
under .work/rn and captures them: the web at 390 and 1280 px (capture.mjs) and the TUI (scripts/tui_pty.py), into built/.
It asserts the TUI's For you rows, thread footers and the question `L` asks, and ends tasks the way the screens offer:
Close in the web's thread of #3, `L`, `y` in the TUI's thread of #2, and the same on a #4 that changed nothing.
`wsx` creates the tasks; their Ready state is written into the store here, as a task agent cannot start inside another
sandbox. Build first (`cargo build -p wsx -p wsx-daemon`), then, from the repository:
    python3 -B docs/design/ready-notice/capture.py"""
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

work, out = ROOT / ".work/rn", HERE / "built"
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
git_as = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]


def run(*argv, cwd=demo):
    done = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, capture_output=True, text=True, timeout=90)
    assert done.returncode == 0, (argv, done.stdout, done.stderr)
    return done.stdout


(work / "w/config/config-v2.toml").write_text(f'[[projects]]\nname = "demo"\npath = "{demo}"\n')
(demo / "wsx.config.yml").write_text(
    'tasks:\n  minFreeGb: 0\n  land: { auto: false }\n  agent: { model: fake-model }\n  checks:\n    - "true"\n  chats: { model: fake-manager }\n')
run("git", "init", "-q", "-b", "main")
run("git", "add", ".")
run(*git_as, "commit", "-qm", "start")

TASKS = [
    {
        "title": "Search finds a chat by its title",
        "commits": [("search: match chat titles", ["search.rs", "search.js"]), ("search: show the title in the row", ["search.css"])],
        "changed": ["Search finds a chat by its title, not only by its messages", "The result row shows the title"],
        "summary": "Search now matches a chat's title and shows it in the result row. The checks pass.",
        "verify": [
            ("The title fits one line in a search row on a phone", "chat-390-light.png", "a long title ends in … and the time stays on the line"),
            ("The matched words stand out in the title", "threads-390-light.png", "you see why the row matched without reading it whole"),
        ],
    },
    {
        "title": "A failed push is sent once more",
        "commits": [("push: retry a failed send once", ["push.rs"])],
        "changed": ["A push that fails is sent once more after a minute"],
        "summary": "A failed push is sent once more after a minute; a second failure is logged. The checks pass.",
        "verify": [],
    },
    {
        "title": "Why the search is slow",
        "commits": [],
        "changed": [],
        "summary": "The search reads every log on each key: an index of titles would fix it. Nothing was changed.",
        "verify": [],
    },
]

def stage(number, task, entered):
    """Write task `number` into the store as ready; its To check items go to `items`."""
    folder = store / str(number)
    record = json.loads((folder / "task.json").read_text())
    copy = Path(record["working_copy"])
    paths = []
    for subject, files in task["commits"]:
        for name in files:
            (copy / name).write_text(subject + "\n")
        run("git", "add", *files, cwd=copy)
        run(*git_as, "commit", "-qm", subject, cwd=copy)
        paths += files
    commit = run("git", "rev-parse", "HEAD", cwd=copy).strip()
    run("git", "update-ref", f"refs/wsx/task/{number}/r1", commit, cwd=copy)
    made = entered - 20 * 60_000
    record.update(state="ready", revision=1, paths=paths, paths_total=len(paths), commits=len(task["commits"]), created_unix_ms=made, state_unix_ms=entered,
                  updated_unix_ms=entered)
    record.pop("waiting", None)
    (folder / "task.json").write_text(json.dumps(record))
    verify = []
    for at, (check, picture, pass_if) in enumerate(task["verify"], 1):
        shot = f"shot{at}.png"
        shutil.copy(ROOT / "docs/design/task-asks/built" / picture, copy / shot)
        (folder / "captures").mkdir(exist_ok=True)
        shutil.copy(copy / shot, folder / "captures" / f"r1-{at}-1.png")
        verify.append({"check": check, "where": "/#/search", "captures": [shot], "poster": "", "pass_if": pass_if})
        items.append({"id": f"c{len(items) + 1}", "task": number, "revision": 1, "commit": commit, "check": check, "where": "/#/search",
                      "captures": [f"captures/r1-{at}-1.png"], "pass_if": pass_if, "state": "open", "unix_ms": entered - 1})
        # ^ The host collects the items before the task turns ready (host.rs `checked_revision`).
    result = {"status": "done", "summary": task["summary"], "decisions": [], "changed": task["changed"], "evidence": [], "human_verify": verify,
              "left_open": [], "artifacts": [], "notes": "", "memo": ""}
    (folder / "result.json").write_text(json.dumps({"revision": 1, "result": result, "checks": [
        {"command": "true", "exit": 0, "timed_out": False, "output": "", "ms": 900}], "denials": []}))
    before = [{**json.loads(line), "unix_ms": made} for line in (folder / "log.jsonl").read_text().splitlines()]
    with (folder / "log.jsonl").open("w") as log:
        log.writelines(json.dumps(event) + "\n" for event in before)
        for event in ({"kind": "result", "status": "done", "summary": task["summary"]},
                      {"kind": "revision", "revision": 1, "commit": commit, "base": record["base"], "paths_total": len(paths)}):
            log.write(json.dumps({"unix_ms": entered, **event}) + "\n")


daemon = web = None
try:
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    run("wsx", "chat", "new", "lead", "-p", "demo")
    for task in TASKS:
        run("wsx", "task", "new", task["title"], "--title", task["title"], "-p", "demo")
    # ^ Ends the task hosts, so nothing writes the records while they are staged.
    run("wsx", "daemon", "stop", "--force")
    daemon.wait(timeout=30)

    store = next(path for path in (work / "w/state/tasks").iterdir() if path.name.startswith("demo-"))
    now = int(time.time() * 1000)
    items = []
    for number, task in enumerate(TASKS, 1):
        stage(number, task, now - (len(TASKS) + 1 - number) * 4 * 60_000)
    (store / "checks.jsonl").write_text("".join(json.dumps(item) + "\n" for item in items))

    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(3)

    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    site = work / "site.toml"
    site.write_text(f'id = "rn"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
                    '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "files_read", "media_download", "chat_send"]\n')
    site.chmod(0o600)
    web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=demo, env=env, stdout=subprocess.DEVNULL,
                           stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
    time.sleep(2)
    code = run("wsx", "web", "pair", "--site", site).splitlines()[0].rsplit(" ", 1)[1]
    # ^ Chrome's own sandbox cannot start inside a task's boundary either.
    chrome = work / "chrome"
    chrome.write_text('#!/bin/sh\nexec "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --no-sandbox "$@"\n')
    chrome.chmod(0o755)
    node = shutil.which("node")
    browser = {**os.environ, "CHROME_BIN": str(chrome), "WSX_TEST_WORK": str(work)}

    cells = work / "tui"
    cells.mkdir()

    def state(number):
        return json.loads((store / str(number) / "task.json").read_text())["state"]

    def open_chat():
        tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=30, cols=100)
        tui.wait_text(r"demo", "Home shows no chat row", seconds=30, idle=0.5)
        return tui

    def save(tui, name):
        time.sleep(0.8)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(line, styles)]
                    for line, styles in zip(tui.view.grid, tui.view.styles)]
        while rows and all(cell[0] == " " and not cell[2] for cell in rows[-1]):
            rows.pop()
        (cells / f"tui-{name}-100.json").write_text(json.dumps(rows))
        print(f"--- {name}\n{tui.text()}")

    def thread(tui, number):
        # ^ The Threads list's order follows what happened last: try its rows until the task's thread shows.
        for down in range(len(TASKS) + 2):
            tui.send("T")
            tui.wait_text(r"Threads\s+\d", "the Threads list did not open", seconds=10, idle=0.3)
            tui.send("j" * down + "\r")
            time.sleep(1)
            if re.search(rf"#{number} \(lead\)", tui.text()):
                return
            tui.send("\x1b")
            time.sleep(0.8)
        raise AssertionError(f"the thread of #{number} did not open:\n{tui.text()}")

    def enter(tui):
        tui.send("\r")
        tui.wait_text(r"press i|\(i\)message", "the chat did not open", seconds=30, idle=0.5)

    def footer(tui):
        return next(line for line in reversed(tui.text().splitlines()) if line.strip())

    def shows(tui, what):
        assert what in tui.text(), f"no {what!r} on the screen:\n{tui.text()}"
        print(f"TUI shows: {what}")

    def ask(tui, number, verb):
        """`L` in the thread of `number` asks first; `n` drops it, `Esc` is the thread again."""
        thread(tui, number)
        tui.send("L")
        tui.wait_text(rf"{verb} #{number}\? \(y\)es  \(n\)o", f"L did not ask to {verb}", seconds=10, idle=0.5)
        shows(tui, f"{verb} #{number}? (y)es  (n)o")
        save(tui, f"thread-{number}-L")
        tui.send("n")
        time.sleep(0.8)
        assert f"{verb} #{number}?" not in tui.text() and state(number) == "ready", (state(number), tui.text())
        tui.send("\x1b")
        time.sleep(0.8)
        shows(tui, f"#{number} (lead)")
        tui.send("\x1b")
        time.sleep(0.8)

    tui = open_chat()
    try:
        shows(tui, "#1: Check 2: The title fits one line in a search row on a phone")
        save(tui, "home")
        tui.send("\t")
        tui.wait_text(r"! #1", "For you did not open", seconds=10, idle=0.5)
        for row in ("! #1: Check 2: The title fits one line in a search row on a phone · Search finds a chat by its title",
                    "! #2: open and Land, nothing to check · A failed push is sent once more",
                    "! #3: open and close it, it changed nothing · Why the search is slow"):
            shows(tui, row)
        save(tui, "foryou")
        for _ in range(2):  # ^ past Routines, back to Home
            tui.send("\t")
            time.sleep(0.5)
        enter(tui)
        save(tui, "chat")
        for number, key in ((3, "(L)close"), (2, "(L)and"), (1, "(L)and")):
            thread(tui, number)
            assert footer(tui).split()[1].startswith(key), (key, footer(tui))
            print(f"TUI thread of #{number}: the footer's first key is {key}")
            if number == 1:
                text = tui.text()
                assert text.index("Check the 2 things below, then Land.") < text.index("c1   #1"), text
                print("TUI thread of #1: the ask is above the items to check")
            save(tui, f"thread-{number}")
            tui.send("\x1b")
            time.sleep(0.8)
        ask(tui, 1, "Land")
        ask(tui, 3, "Close")
    finally:
        tui.close()

    subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out)], cwd=ROOT, env=browser, check=True, timeout=300)
    assert state(3) == "closed", state(3)
    print("web Close on #3: closed")

    def end(number, verb, ended):
        tui = open_chat()
        try:
            enter(tui)
            thread(tui, number)
            tui.send("L")
            tui.wait_text(rf"{verb} #{number}\? \(y\)es", f"L did not ask to {verb}", seconds=10, idle=0.5)
            tui.send("y")
            deadline = time.monotonic() + 60
            while state(number) != ended:
                assert time.monotonic() < deadline, (state(number), tui.text())
                time.sleep(0.5)
            print(f"TUI L then y on #{number}: {ended}")
        finally:
            tui.close()

    end(2, "Land", "landed")
    # ^ A second task that changed nothing, staged after the pictures, for the TUI's own close.
    empty = {**TASKS[2], "title": "Why the push is late"}
    run("wsx", "task", "new", empty["title"], "--title", empty["title"], "-p", "demo")
    run("wsx", "daemon", "stop", "--force")
    daemon.wait(timeout=30)
    stage(4, empty, int(time.time() * 1000))
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(3)
    end(4, "Close", "closed")
    assert state(1) == "ready", state(1)
    subprocess.run([node, str(HERE / "capture.mjs"), "--tui", str(cells), str(out)], cwd=ROOT, env=browser, check=True, timeout=120)
finally:
    if web:
        web.terminate()
    if daemon and daemon.poll() is None:
        subprocess.run([str(ROOT / "target/debug/wsx"), "daemon", "stop", "--force"], env=env, capture_output=True, timeout=60)
        daemon.terminate()
