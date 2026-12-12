#!/usr/bin/env python3
"""The built screens of a lead-to-lead talk (task 638), from a wsx of its own under .work/pt (its own WSX_HOME and
WSX_SOCKET): iam-studio's main chat (lead Beaver) and wsx's (lead Rowan). Rowan wrote to Beaver, then Beaver to wsx. The
web at 390 px, dark and light, the talk cards folded and opened (capture.mjs, real presses); the TUI at 80 columns
(the captured cells drawn by ../deploy-running/capture.mjs). Build first (`cargo build -p wsx -p wsx-daemon`), then, from
the repository:
    python3 -B docs/design/peer-talk/capture.py"""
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

base, out = ROOT / ".work/pt", HERE / "built"
shutil.rmtree(base, ignore_errors=True)
out.mkdir(exist_ok=True)
git_as = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid"]


def stage(surface):
    """Two projects, each with a main chat named for it; the log of `iam-studio` holds the talk."""
    work = base / surface
    for sub in ("h", "w/config", "w/state", "t"):
        (work / sub).mkdir(parents=True, mode=0o700, exist_ok=True)
    env = {
        "HOME": str(work / "h"), "WSX_HOME": str(work / "w"), "WSX_SOCKET": str(work / "w/state/wsx.sock"),
        "WSX_DAEMON_BIN": str(ROOT / "target/debug/wsxd"), "WSX_EXIT_WITH_PID": str(os.getpid()), "TMPDIR": str(work / "t"),
        "PATH": f"{ROOT / 'target/debug'}:/usr/bin:/bin", "SHELL": "/bin/sh", "TERM": "xterm-256color",
        "LANG": "en_US.UTF-8", "GIT_CEILING_DIRECTORIES": str(work),
    }
    names = {"iam-studio": "Beaver", "wsx": "Rowan"}
    folders = {name: work / name for name in names}

    def run(*argv, cwd):
        done = subprocess.run(list(map(str, argv)), cwd=cwd, env=env, capture_output=True, text=True, timeout=90)
        assert done.returncode == 0, (argv, done.stdout, done.stderr)
        return done.stdout

    projects = "".join(f'[[projects]]\nname = "{name}"\npath = "{folder}"\n' for name, folder in folders.items())
    (work / "w/config/config-v2.toml").write_text(projects)
    for name, folder in folders.items():
        folder.mkdir(mode=0o700)
        (folder / "wsx.config.yml").write_text(
            f'tasks:\n  minFreeGb: 0\n  land: {{ auto: false }}\n  agent: {{ model: fake-model }}\n'
            f'  chats: {{ model: fake-manager }}\n  lead: {{ name: {names[name]} }}\n')
        run("git", "init", "-q", "-b", "main", cwd=folder)
        run("git", "add", ".", cwd=folder)
        run(*git_as, "commit", "-qm", "start", cwd=folder)
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 30
    while not Path(env["WSX_SOCKET"]).exists():
        assert time.monotonic() < deadline, "wsxd did not start"
        time.sleep(0.1)
    for name, folder in folders.items():
        run("wsx", "chat", "new", name, "-p", name, cwd=folder)
    run("wsx", "daemon", "stop", "--force", cwd=folders["wsx"])
    daemon.wait(timeout=30)

    chats = work / "w/state/tasks/chats"
    for name, lead in names.items():
        # ^ The name the owner gave each chat's lead (`chat.json` `owner_lead`).
        file = chats / name / "chat.json"
        file.write_text(json.dumps({**json.loads(file.read_text()), "owner_lead": lead}))
    chat_dir = chats / "iam-studio"
    now = int(time.time() * 1000)

    def at(minutes, **entry):
        return {"unix_ms": now - int(minutes * 60_000), **entry}

    entries = [
        at(6, kind="message", id=1, text="Ask wsx how deploy picks the commit.", **{"from": "owner"}),
        at(6, kind="delivered", ids=[1]),
        at(5, kind="message", id=2, text="Beaver, wsx 7521 asks how iam-studio runs `wsx project deploy`. Does it pass a commit, or take main's head?", **{"from": "chat:wsx"}),
        at(4, kind="sent", to="chat:wsx", text="It takes main's head, no commit flag. I'll write that in the project's README."),
        at(3, kind="reply", id=3, answers=[1], text="Told wsx: iam-studio deploys main's head."),
    ]
    (chat_dir / "log.jsonl").write_text("".join(json.dumps(entry) + "\n" for entry in entries))
    daemon = subprocess.Popen([str(ROOT / "target/debug/wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(2)
    run("wsx", "status", cwd=folders["wsx"])  # ^ A client's sync tells the new wsxd of the projects.
    return work, folders["iam-studio"], env, run, daemon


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


def web_pictures():
    work, demo, env, run, daemon = stage("web")
    web = None
    try:
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        site = work / "site.toml"
        site.write_text(f'id = "pt"\nname = "wsx"\nport = {port}\npublic_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files"]\n'
                        '[access]\nprojects = "all"\ncapabilities = ["task_view", "task_act", "files_read", "chat_send", "session_start"]\n'
                        'agent_command = ["/bin/sh"]\n')
        site.chmod(0o600)
        web = subprocess.Popen(["wsx", "web", "serve", "--site", str(site)], cwd=demo, env=env, stdout=subprocess.DEVNULL,
                               stderr=(work / "web.log").open("w"), executable=str(ROOT / "target/debug/wsx"))
        time.sleep(2)
        code = run("wsx", "web", "pair", "--site", site, cwd=demo).splitlines()[0].rsplit(" ", 1)[1]
        subprocess.run([node, str(HERE / "capture.mjs"), f"http://127.0.0.1:{port}", code, str(out)], cwd=ROOT, env=browser,
                       check=True, timeout=300)
    finally:
        if web:
            web.terminate()
        stop(env, daemon)


def lead_color(key):
    """theme::lead_color: one of four from the key's hash (a `chat:` prefix off), the same for every message of a lead."""
    hash_ = 0
    for char in key.removeprefix("chat:"):
        hash_ = (hash_ * 31 + ord(char)) & 0xFFFFFFFF
    return [[226, 190, 118], [91, 199, 188], [240, 137, 196], [169, 209, 106]][hash_ % 4]


def check_tui(screens):
    """What the owner reads in the terminal: each direction's head with its count, `Talked to` gone, the other chat's name
    in its lead's color, each opened message as `Name: text` in its writer's lead color (this chat's lead has one too, not
    the owner's accent), no `(lead)` line under the head."""
    lines = {name: ["".join(cell[0] for cell in row) for row in rows] for name, rows in screens.items()}

    def color(name, line, word):
        at = lines[name][line].index(word)
        return list(screens[name][line][at][1])

    def at(name, text):
        found = [i for i, line in enumerate(lines[name]) if text in line]
        assert found, f"{name}: no line with {text!r}:\n" + "\n".join(lines[name])
        return found[0]

    for name in screens:
        assert not any("Talked to" in line for line in lines[name]), f"{name} still says Talked to"
    for head in ("from wsx · 1 message  Show", "to wsx · 1 message  Show"):
        at("folded", head)
    received, sent = at("opened", "from wsx · 1 message  Hide"), at("opened", "to wsx · 1 message  Hide")
    assert "Rowan: " in lines["opened"][received + 1] and "Beaver: " in lines["opened"][sent + 1], lines["opened"]
    assert not any("(lead)" in line for line in lines["opened"][received : sent + 3]), lines["opened"]
    rowan, beaver, accent = lead_color("wsx"), lead_color("iam-studio"), [102, 153, 255]
    assert color("opened", received, "wsx") == rowan and color("opened", sent, "wsx") == rowan
    assert color("opened", received + 1, "Rowan") == rowan and color("opened", sent + 1, "Beaver") == beaver
    assert beaver != accent and rowan != accent
    print("TUI checks: from/to heads, no Talked to, name colors, `Name: text` lines")


def tui_pictures():
    work, demo, env, run, daemon = stage("tui")
    cells = work / "tui"
    cells.mkdir()
    tui = None
    screens = {}

    def screen(name, wait=1.5):
        time.sleep(wait)
        with tui.view.lock:
            rows = [[[char, style[2], style[1] or None, style[0]] for char, style in zip(texts, styles)]
                    for texts, styles in zip(tui.view.grid, tui.view.styles)]
        rows = rows[: max(i for i, row in enumerate(rows) if "".join(cell[0] for cell in row).strip()) + 1]
        (cells / f"tui-{name}-80.json").write_text(json.dumps(rows))
        screens[name] = rows
        print(f"--- {name}\n" + "\n".join("".join(cell[0] for cell in row).rstrip() for row in rows))

    try:
        tui = TuiPty([str(ROOT / "target/debug/wsx"), "chat"], str(demo), env, rows=24, cols=80)
        tui.wait_text(r"iam-studio", "Home shows no chat row", seconds=30, idle=0.5)
        tui.send("j")
        tui.send("\r")
        tui.wait_text(r"Beaver", "the chat shows no lead", seconds=30, idle=0.5)
        screen("folded")
        # ^ `]` steps to a link and Enter opens it: the last card's Show first, then `[` to the one before it.
        for keys in ("]", "\r", "[", "\r"):
            tui.send(keys)
            time.sleep(0.6)
        screen("opened")
        check_tui(screens)
    finally:
        if tui:
            tui.close()
        stop(env, daemon)
    subprocess.run([node, str(HERE.parent / "deploy-running/capture.mjs"), "--tui", str(cells), str(out)],
                   cwd=ROOT, env=browser, check=True, timeout=120)


if __name__ == "__main__":
    web_pictures()
    tui_pictures()
