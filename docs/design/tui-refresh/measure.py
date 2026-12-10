#!/usr/bin/env python3
"""Record the TUI's live indicators frame by frame and time keys to frames (docs/design/tui-refresh).

    python3 -B docs/design/tui-refresh/measure.py [--bin DIR] [--out FILE]

`--bin` holds the `wsx` and `wsxd` to measure (default target/debug). The fixture: 20 projects,
2 idle sessions each, 3 fake agents in `p00` that report working and done in turn, and a chat
`long` of 3000 messages whose host stands in as a socket that answers busy, every second answer
after 2.5 s (past the TUI's status wait).
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import socket
import statistics
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts"))
import tui_pty  # noqa: E402

SPIN = {"◎": "●", "◉": "●"}  # the working spinner's frames are one state
PROJECTS, IDLE, AGENTS, MESSAGES = 20, 2, 3, 3000
END_SYNC = b"\x1b[?2026l"


def project_id(name, path):
    return f"{name}-{hashlib.sha256(str(path).encode()).hexdigest()[:8]}"


class Recorder(tui_pty.TuiPty):
    """A TuiPty that keeps each synchronized frame: its end time and the screen it leaves."""

    def __init__(self, *args, **kwargs):
        self.frames = []  # (monotonic end, rows of (char, (bold, background, colour)))
        self.frame_bytes = []
        super().__init__(*args, **kwargs)

    def read(self):
        pending = 0
        try:
            while chunk := os.read(self.master, 65536):
                self.raw.extend(chunk)
                while (at := chunk.find(END_SYNC)) >= 0:
                    head, chunk = chunk[:at + len(END_SYNC)], chunk[at + len(END_SYNC):]
                    self.view.feed(head)
                    with self.view.lock:
                        rows = [list(zip(row, styles)) for row, styles in zip(self.view.grid, self.view.styles)]
                    self.frames.append((time.monotonic(), rows))
                    self.frame_bytes.append(pending + len(head))
                    pending = 0
                if chunk:
                    self.view.feed(chunk)
                    pending += len(chunk)
                self.last_output = time.monotonic()
        except OSError:
            pass
        finally:
            os.close(self.master)


def row_text(row):
    return "".join(char for char, _ in row)


def indicators(rows):
    """The live indicators of one frame, by name: (word or glyph, colour)."""
    found = {}
    for row in rows:
        text = row_text(row)
        for n in range(AGENTS):
            label = f"agent-{n}"
            at = text.find(label)
            if at > 0:
                marks = [(SPIN.get(c, c), style[2]) for c, style in row[:at]
                         if not c.isspace() and not c.isalnum() and c not in "│├└─┬┼▾▸▶▼~"]
                found[label] = tuple(marks)
        if "(lead) is" in text:
            found["lead"] = ("working" if "is working" in text else
                             "not running" if "not running" in text else text.strip(),)
        if "Terminal frame unavailable" in text:
            found["notice"] = ("frame unavailable",)
    found.setdefault("notice", ("none",))
    return found


def flips(frames, since, owner=()):
    """A→B→A changes of each indicator after `since`, and those with no owner change while B
    showed (from 1 s before B to 1 s after it): those are not real."""
    seqs = {}
    for at, rows in frames:
        if at < since:
            continue
        for name, value in indicators(rows).items():
            seq = seqs.setdefault(name, [])
            if not seq or seq[-1][1] != value:
                seq.append((at, value))
    out = {}
    for name, seq in seqs.items():
        changes = [at for at, label in owner if label == name]
        back = [(seq[i - 1][0], seq[i][0]) for i in range(2, len(seq)) if seq[i][1] == seq[i - 2][1]]
        out[name] = {"aba": len(back),
                     "not_real": sum(1 for b, e in back if not any(b - 1 <= at <= e + 1 for at in changes))}
    return out, {name: [v for _, v in seq] for name, seq in seqs.items()}


def watch_owner(call, stop, owner):
    """Each agent's reported state as wsxd holds it: (time of change, label)."""
    last = {}
    while not stop.is_set():
        try:
            snap = call("snapshot")["data"]
        except OSError:
            break
        labels = {s["id"]: s["label"] for s in snap["sessions"]}
        for pane in snap["panes"]:
            label = labels.get(pane["session_id"], "")
            state = (pane.get("agent") or {}).get("state")
            if label.startswith("agent-") and last.get(label) != state:
                last[label] = state
                owner.append((time.monotonic(), label))
        time.sleep(0.05)


def selected_label(rows):
    """The tree row drawn with a background: the selection."""
    for row in rows:
        tree = row[:32]
        if tree[0][0] == "│" and any(style[1] for c, style in tree if not c.isspace() and c not in "│"):
            words = [w for w in row_text(tree).replace("│", " ").split() if w[0].isalnum()]
            return words[-1] if words else None
    return None


def stand_in_host(path, stop, calls):
    """A chat host that is busy; every second status answer comes after the TUI's wait."""
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    os.chmod(path.parent, 0o700)
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(str(path))
    server.listen(8)
    server.settimeout(0.2)

    def answer(conn, late):
        try:
            conn.recv(65536)
            if late:
                time.sleep(2.5)
            conn.sendall(json.dumps({"ok": True, "busy": True, "message": "0 message(s) waiting"}).encode())
        except OSError:
            pass
        finally:
            conn.close()

    while not stop.is_set():
        try:
            conn, _ = server.accept()
        except socket.timeout:
            continue
        calls.append(time.monotonic())
        threading.Thread(target=answer, args=(conn, len(calls) % 2 == 0), daemon=True).start()
    server.close()


def setup(work, bins):
    if work.exists():
        shutil.rmtree(work)
    home, state, tmp = work / "home", work / "state", Path(f"/tmp/wsxr-{os.getpid()}")
    for path in (home, state, tmp, work / "projects"):
        path.mkdir(parents=True, exist_ok=True)
    os.chmod(tmp, 0o700)
    os.chmod(work, 0o700)
    (state / "wsx").mkdir(mode=0o700)
    env = {k: v for k, v in os.environ.items() if not k.startswith("WSX_")}
    env.update({
        "HOME": str(home), "XDG_STATE_HOME": str(state), "XDG_CONFIG_HOME": str(work / "config"),
        "XDG_CACHE_HOME": str(work / "cache"), "TMPDIR": str(tmp), "WSX_EXIT_WITH_PID": str(os.getpid()),
        "WSX_SOCKET": str(state / "wsx" / "wsx.sock"), "WSX_DAEMON_BIN": str(bins / "wsxd"),
        "SHELL": "/bin/sh", "TERM": "xterm-256color", "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
        "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_NOSYSTEM": "1",
    })
    config = home / "Library" / "Application Support" / "wsx"
    config.mkdir(parents=True)
    lines = ["resume_agents_on_restore = false"]
    paths = []
    for n in range(PROJECTS):
        path = work / "projects" / f"p{n:02}"
        path.mkdir()
        subprocess.run(["git", "init", "-q", "-b", "main", str(path)], check=True, env=env)
        subprocess.run(["git", "-C", str(path), "-c", "user.name=t", "-c", "user.email=t@e",
                        "commit", "-q", "--allow-empty", "-m", "start"], check=True, env=env)
        lines += ["[[projects]]", f'name = "p{n:02}"', f"path = {json.dumps(str(path))}"]
        paths.append(path)
    (config / "config-v2.toml").write_text("\n".join(lines) + "\n")
    # ^ The long chat: `p00`'s main chat, its log written as the chat host writes it.
    tasks = state / "wsx" / "tasks"
    pid = project_id("p00", paths[0])
    chat = tasks / "chats" / "long"
    chat.mkdir(parents=True)
    (chat / "chat.json").write_text(json.dumps({"repos": [pid]}))
    (tasks / pid).mkdir(parents=True)
    (tasks / pid / "home.json").write_text(json.dumps({"chat": "long"}))
    t0 = 1_700_000_000_000
    with open(chat / "log.jsonl", "w") as log:
        for i in range(MESSAGES):
            kind = {"kind": "message", "from": "owner"} if i % 2 == 0 else {"kind": "reply", "to": [i]}
            log.write(json.dumps({"unix_ms": t0 + i * 1000, "id": i + 1, **kind,
                                  "text": f"line {i} of the long chat, with words enough to wrap a little at eighty columns"}) + "\n")
    host = tmp / f"wsx-{os.getuid()}" / f"m-{hashlib.sha256(str(chat / 'manager.sock').encode()).hexdigest()[:16]}.sock"
    return env, paths, host


def start_daemon(env, bins):
    socket_path = Path(env["WSX_SOCKET"])
    daemon = subprocess.Popen([str(bins / "wsxd")], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    deadline = time.monotonic() + 10
    while not socket_path.exists() and time.monotonic() < deadline:
        time.sleep(0.05)

    def call(method, params=None):
        source = (ROOT / "crates/wsx-core/src/runtime/protocol.rs").read_text()
        hello = {"protocol": int(re.search(r"PROTOCOL_VERSION: u32 = (\d+);", source).group(1))}
        with socket.socket(socket.AF_UNIX) as client:
            client.settimeout(5)
            client.connect(str(socket_path))
            replies = client.makefile("r")
            for request in ({"method": "hello", "params": hello}, {"method": method, "params": params}):
                if request["params"] is None:
                    del request["params"]
                client.sendall(json.dumps(request).encode() + b"\n")
                reply = json.loads(replies.readline())
            return reply
    return daemon, call


def sessions(call, paths):
    assert call("synchronize_projects", {"projects": [
        {"path": str(p), "name": p.name, "worktrees": [{"path": str(p), "branch": "main"}]} for p in paths
    ]})["type"] == "ack"
    worktrees = {w["path"]: w["id"] for w in call("snapshot")["data"]["worktrees"]}
    agent = ('while :; do "$WSX_AGENT_REPORT_BIN" agent report "$WSX_PANE_ID" --provider codex '
             '--state working --lifecycle; echo working-{n}; sleep 3; "$WSX_AGENT_REPORT_BIN" agent report '
             '"$WSX_PANE_ID" --provider codex --state done --lifecycle; echo done-{n}; sleep 3; done')
    for p in paths:
        commands = [(f"agent-{n}", ["/bin/sh", "-c", agent.format(n=n)]) for n in range(AGENTS)] if p.name == "p00" else []
        commands += [(f"idle-{p.name}-{n}", ["/bin/sh", "-c", f"echo pane-{p.name}-{n}; exec cat"]) for n in range(IDLE)]
        for label, command in commands:
            made = call("session_create", {"worktree_id": worktrees[str(p)], "label": label,
                                           "command": command, "rows": 22, "cols": 80})
            assert made["type"] == "created", made


def key_times(tui, keys, rounds, settle=0.25):
    """Key-to-frame: from a key's write to the end of the first frame after it."""
    out = {}
    for key in keys:
        samples = []
        for _ in range(rounds):
            count = len(tui.frames)
            sent = time.monotonic()
            tui.send(key)
            deadline = sent + 3
            while len(tui.frames) == count and time.monotonic() < deadline:
                time.sleep(0.001)
            if len(tui.frames) > count:
                samples.append((tui.frames[count][0] - sent) * 1000)
            time.sleep(settle)
        out[key] = samples
    return out


def preview_times(tui, steps):
    """Key-to-preview in session mode: from `j` onto a session row to the frame whose preview
    shows that session's own text."""
    samples = []
    for _ in range(steps):
        sent = time.monotonic()
        count = len(tui.frames)
        tui.send("j")
        deadline, done, label = sent + 3, None, None
        while time.monotonic() < deadline and done is None:
            for at, rows in tui.frames[count:]:
                label = selected_label(rows) or label
                if label and label.startswith("idle-") and any(
                        f"pane-{label[5:]}" in row_text(r[32:]) for r in rows):
                    done = at
                    break
            if label and not label.startswith("idle-") and time.monotonic() > sent + 0.3:
                break
            time.sleep(0.005)
        if done:
            samples.append((done - sent) * 1000)
        time.sleep(0.05)
    return samples


def summary(samples):
    if not samples:
        return None
    ordered = sorted(samples)
    return {"n": len(ordered), "median_ms": round(statistics.median(ordered), 1),
            "p95_ms": round(ordered[min(len(ordered) - 1, int(0.95 * len(ordered)))], 1)}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--bin", default=str(ROOT / "target" / "debug"))
    parser.add_argument("--out")
    parser.add_argument("--seconds", type=float, default=20)
    args = parser.parse_args()
    bins = Path(args.bin).resolve()
    work = ROOT / ".work" / "tui-refresh"
    env, paths, host = setup(work, bins)
    daemon, call = start_daemon(env, bins)
    stop, calls = threading.Event(), []
    report = {}
    try:
        sessions(call, paths)
        # ── Session mode: watch the agents, then time keys.
        tui = Recorder([str(bins / "wsx")], cwd=str(paths[0]), env=env, rows=40, cols=120)
        tui.wait_text(r"agent-2", "the workspace lists the agents", seconds=30, idle=0.5)
        owner = []
        watcher = threading.Thread(target=watch_owner, args=(call, stop, owner), daemon=True)
        watcher.start()
        since = time.monotonic()
        time.sleep(args.seconds)
        count, seqs = flips(tui.frames, since, owner)
        report["session"] = {"owner_changes": len([1 for at, _ in owner if at >= since])}
        frames = [b for (at, _), b in zip(tui.frames, tui.frame_bytes) if at >= since]
        report["session"] |= {"flips": count, "states": {k: len(v) for k, v in seqs.items()},
                             "frames_per_s": round(len(frames) / args.seconds, 1),
                             "bytes_per_frame": round(statistics.mean(frames)) if frames else 0}
        keys = key_times(tui, ["j", "k", "l", "h"], 30, settle=0.05)
        report["session"]["key_to_frame"] = {k: summary(v) for k, v in keys.items()}
        report["session"]["key_to_frame_all"] = summary([s for v in keys.values() for s in v])
        tui.send("k" * 80)
        time.sleep(1)
        report["session"]["key_to_preview"] = summary(preview_times(tui, 40))
        (work / "session-screen.txt").write_text(tui.text())
        tui.close("q")
        # ── Chat mode: the stand-in host answers; open the long chat and watch its header.
        server = threading.Thread(target=stand_in_host, args=(host, stop, calls), daemon=True)
        server.start()
        chat = Recorder([str(bins / "wsx"), "chat"], cwd=str(paths[0]), env=env, rows=40, cols=120)
        chat.wait_text(r"long|p00", "Home lists the long chat", seconds=30, idle=0.5)
        keys = key_times(chat, ["j", "k"], 20, settle=0.05)
        enter = key_times(chat, ["\r"], 1)["\r"]
        chat.wait_text(r"\(lead\)", "the chat shows its lead", seconds=20)
        since = time.monotonic()
        time.sleep(args.seconds)
        count, seqs = flips(chat.frames, since)
        report["chat"] = {"flips": count, "states": seqs.get("lead", []), "status_calls": len(calls)}
        keys.update(key_times(chat, ["k", "j"], 20, settle=0.05))
        report["chat"]["key_to_frame"] = {repr(k): summary(v) for k, v in keys.items()}
        report["chat"]["key_to_frame_all"] = summary([s for v in keys.values() for s in v])
        report["chat"]["enter_ms"] = enter
        (work / "chat-screen.txt").write_text(chat.text())
        chat.close("\x1bq")
    finally:
        stop.set()
        daemon.terminate()
    text = json.dumps(report, indent=1, default=str)
    print(text)
    if args.out:
        Path(args.out).write_text(text + "\n")


if __name__ == "__main__":
    main()
