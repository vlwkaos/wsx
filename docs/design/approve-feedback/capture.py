#!/usr/bin/env python3
"""Today's screens and the mockups of docs/design/approve-feedback, from a wsx of its own under .work/af (its own
WSX_HOME and WSX_SOCKET): "today" pictures are real presses, "new" pictures draw the proposal over them (web at 390 px:
capture.mjs injects it with the chat's own classes; TUI at 80 columns: the captured cells are edited here and drawn by
deploy-running/capture.mjs). Build first
(`cargo build -p wsx -p wsx-daemon`), then, from the repository:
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


def stage(surface, others=False):
    """A project `demo` with an approval asked in the main chat, one whose command fails, and a task that waits to
    land with one thing to check. `others`: also a task that runs, one that stopped and a landed one, for the lists."""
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
    if others:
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
    for number, state in enumerate(("failed", "landed") if others else (), 3):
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
    log = store.parent / "chats/lead/log.jsonl"
    log.write_text("".join(json.dumps(entry) + "\n" for entries, _ in turns for entry in entries))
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


# ^ The TUI's theme colours (crates/wsx/src/ui/theme.rs).
TEXT, MUTED, ERROR = [224, 229, 237], [143, 152, 166], [234, 105, 126]


def line(*parts):
    """One row of 80 cells from (words, colour) parts."""
    cells = [[char, colour, None, False] for words, colour in parts for char in words]
    return (cells + [[" ", None, None, False]] * 80)[:80]


def words(row):
    return "".join(cell[0] for cell in row)


def at(rows, text, start=0):
    return next(number for number in range(start, len(rows)) if text in words(rows[number]))


def swap(rows, first, count, *new):
    """`new` in place of `count` rows from `first`; the screen keeps its height and its bottom lines."""
    out = rows[:first] + list(new) + rows[first + count:]
    spare = len(out) - len(rows)
    if spare > 0:
        del out[2:2 + spare]
    else:
        out[2:2] = [line()] * -spare
    return out


def cut(rows, text):
    """`text` taken out of the row that holds it; the words after it move left."""
    for number, row in enumerate(rows):
        start = words(row).find(text)
        if start >= 0:
            rows = rows[:number] + [(row[:start] + row[start + len(text):] + line())[:80]] + rows[number + 1:]
    return rows


def tui_pictures(lists=False):
    work, demo, env, run, daemon, service = stage("tui-lists" if lists else "tui", others=lists)
    cells = work / "tui"
    cells.mkdir()
    tui = None
    clock = time.strftime("%H:%M")

    def save(name, rows):
        (cells / f"tui-{name}-80.json").write_text(json.dumps(rows))
        print(f"--- {name}\n" + "\n".join(map(words, rows)))

    def screen(wait=1.5):
        time.sleep(wait)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(texts, styles)]
                    for texts, styles in zip(tui.view.grid, tui.view.styles)]
        # ^ No chat agent starts inside a task's boundary: the host's line that says so is not part of the screen.
        return [line() if "cannot start the chat agent" in words(row) else row for row in rows]

    def send(*keys):
        for key in keys:
            tui.send(key)
            time.sleep(0.6)

    def asked(rows, said, *under, turn=False):
        """The lead's reply that says `said`: `under` its words, in place of its thread bar or an earlier mockup's lines,
        and its heading without the id, saying `Your turn` only while `turn`."""
        body = at(rows, said)
        heading = [cell[:] for cell in rows[body - 1]]
        text = words(heading)
        if "Your turn" in text:
            kept = line(("Your turn  ", heading[text.index("Your turn")][1]))[:11] if turn else []
            moved = heading[:text.index("Your turn")] + kept + heading[re.search(r"\d\d:\d\d", text).start():]
            # ^ The words move up; the lit card's band stays where it is.
            heading = [[char, colour, cell[2], bold] for (char, colour, _, bold), cell in zip(moved + line(), heading)]
        end = next(number for number in range(body + 1, len(rows)) if not words(rows[number]).strip() or words(rows[number]).startswith((">", " >", "#")))
        return swap(rows[:body - 1] + [heading] + rows[body:], body + 1, end - body - 1, *under)

    def asks(command):
        return line(("   Approve run: " + command + "   ", TEXT), ("(y)approve  (n)deny", ERROR))

    def footer(rows, hints):
        """The status bar's hints, its badge and version kept."""
        number = at(rows, "☕")
        row = rows[number]
        tail = row[words(row).index("☕") - 1:]
        return rows[:number] + [row[:7] + line((hints, MUTED))[:73 - len(tail)] + tail] + rows[number + 1:]

    def marker(command):
        return line(("   ↳ ", MUTED), ("your turn", ERROR), (" · Approve run: " + command + "   ", TEXT), ("Enter: open", MUTED))

    def one_thread(rows, said, *under, turn=True):
        """The install's thread holding the asking bubble that says `said`, `under` its words: no second copy of
        the ask and no list of other asks below."""
        body = at(rows, "needs your approval")
        heading = rows[body - 1]
        text = words(heading)
        heading = (heading[:text.index("Your turn") + (9 if turn else -2)] + line()[:2] + heading[re.search(r"\d\d:\d\d", text).start():] + line())[:80]
        reply = (rows[body][:3] + line((said, TEXT)))[:80]
        end = at(rows, "> press i")
        return swap(rows[:body - 1] + [heading, reply] + rows[body + 1:], body + 1, end - body - 1, *under, line())

    def draw():
        subprocess.run([node, str(HERE.parent / "deploy-running/capture.mjs"), "--tui", str(cells), str(out)],
                       cwd=ROOT, env=browser, check=True, timeout=120)

    try:
        tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=28, cols=80)
        tui.wait_text(r"demo", "Home shows no chat row", seconds=30, idle=0.5)
        send("\r", "\t")
        if lists:
            send("t")
            save("g-today-tasks", screen())
            send("\r")
            save("h-today", screen())
            send("\x1b", "T")
            threads = screen()
            save("g-today-threads", threads)
            head = at(threads, "Threads")
            word = threads[at(threads, "your turn")]
            turn = word[words(word).index("your turn")][1]

            def row(state, tone, said, lit=False):
                cells = line(("▸   " if lit else "    ", TEXT), (f"{state:<13}", tone), (said, TEXT))
                return [[char, colour, word[0][2], bold] for char, colour, _, bold in cells] if lit else cells

            rows = [line(("Threads  5", TEXT), ("   all", MUTED)),
                    row("your turn", turn, "The install registers a login item · Approve run", lit=True),
                    row("your turn", turn, "#1 Search finds a chat by its title · check 2 things, Land"),
                    row("stopped", turn, "#3 Web push reaches the phone · it failed"),
                    row("in progress", TEXT, "#2 Chat titles keep their emoji · waiting for #1"),
                    row("live", MUTED, "#4 Home sorts chats by last message")]
            save("g-new", footer(threads[:head] + rows + threads[head + len(rows):], "Enter: open  (j/k)select  (tab)your turn  Esc: back"))
            draw()
            return
        today = screen()
        save("a-today", today)
        check, install = "./serve.sh check", "./serve.sh install"
        sandbox, approval = "outside my sandbox", "needs your approval"
        new = asked(asked(today, sandbox, marker(check), turn=True), approval, marker(install), turn=True)
        save("a-new", footer(new, "(i)message  (/)find  ([/])link  Enter: open  (T)hreads"))
        send("T", "\r")
        opened = screen()
        save("a-today-thread", opened)
        send("\x1b")

        def in_thread(said, *under, hints="(i)message  (/)find  Esc: back", turn=False):
            return footer(one_thread(opened, said, *under, turn=turn), hints)

        install_said = "The install registers a login item, so it needs your approval."
        check_said = "I have to run the check outside my sandbox. Approve it here."
        save("a-new-thread", in_thread(install_said, asks(install), hints="(y)approve  (n)deny  (i)message  Esc: back", turn=True))
        save("b-new-pending", in_thread(install_said, line(("   Approve run: " + install + "   ", TEXT), ("Approving…", MUTED)), turn=True))
        save("b-new-done", in_thread(install_said, line((f"   Approved run: {install} · {clock}", MUTED))))
        # ^ Tab lights the first card, the check's approval; the next one is the install's.
        send("\t", "y", "y")
        done = screen(6)
        assert any("a2 approved" in words(row) for row in done), "the install was not approved"
        save("b-today", done)
        save("c-new", in_thread(check_said, line((f"   Approved run: {check} · {clock} · failed (exit 1)", ERROR)),
                                line(("   port 4699 is in use", MUTED))))
        send("\x1b", "\r", "\t", "y", "y")
        done = screen(6)
        assert any("a1 approved" in words(row) for row in done), "the check was not approved"
        save("c-today", done)

        send("T", "\r")
        thread = screen()
        assert any("then Land." in words(row) for row in thread), "the task's thread did not open"
        save("d-today-before", thread)
        turn = thread[at(thread, "your turn ·")][0][1]

        def with_state(state, tone, ago):
            """The thread with the task's state on top in place of its task row; its ask keeps only what it asks."""
            card = at(thread, "#1: open, check 2 things")
            rows = swap(thread, card, 3, line(("Search finds a chat by its title", TEXT), ("  #1", MUTED)),
                        line((state, tone), (f" · {ago}", MUTED)),
                        line(("Search now matches a chat's title. The checks pass.", TEXT)),
                        line(("1 commit, 1 file · Checks 1 passed · (o) more", MUTED)))
            rows = [line() if "approved; running" in words(row) else row for row in rows]
            head = at(rows, "Check the 2 things below")
            return swap(rows, head + 1, at(rows, "The checks pass.", head) - head, line())

        shown = with_state("Ready: check 2 things, then Land", turn, "3m ago")
        save("h-new", shown)
        landed = with_state("Live", MUTED, "now")
        head = at(landed, "Check the 2 things below")
        landed = swap(landed, head, 1, line((f"  Landed #1 · {clock}", MUTED)))
        save("d-new-done", cut(landed, "(L)and  "))
        first = at(shown, "c1   #1")
        save("e-new", swap(shown, first, 2, shown[first], line((f"             Passed · {clock}", MUTED))))
        send("p")
        save("e-today", screen(4))
        send("L", "y")
        # ^ The task's detail opens for the Land; closed again, what the thread keeps.
        screen(8)
        send("\x1b")
        save("d-today", screen(2))
    finally:
        if tui:
            tui.close()
        stop(env, daemon, service)
    draw()


if __name__ == "__main__":
    web_pictures()
    web_pictures(lists=True)
    tui_pictures()
    tui_pictures(lists=True)
