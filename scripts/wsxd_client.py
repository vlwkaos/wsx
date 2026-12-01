"""A wsxd client for the test scripts: one JSON line per message over the Unix socket
(crates/wsx-core/src/runtime/protocol.rs). Import it from a script in this folder."""
import json
from pathlib import Path
import re
import signal
import socket
import subprocess
import sys
import threading
import weakref

ROOT = Path(__file__).resolve().parents[1]
# ^ Read from the source, so a protocol change needs no script edit.
PROTOCOL = int(re.search(r"PROTOCOL_VERSION: u32 = (\d+);",
                         (ROOT / "crates/wsx-core/src/runtime/protocol.rs").read_text()).group(1))
HELLO = json.dumps({"method": "hello", "params": {"protocol": PROTOCOL}}).encode() + b"\n"
BUFFERS = weakref.WeakKeyDictionary()



def end_on_sigterm():
    """Make SIGTERM raise SystemExit, so a run that scripts/scenario.py stops (SIGTERM to its process
    group) or that is stopped by hand still runs its `finally`: its wsxd stops, `reap` ends its
    agents and its folder is removed. With Python's default handler the process ends at once and
    leaves all three behind."""
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))

def reap(folder, wsx=ROOT / "target" / "debug" / "wsx"):
    """Stop every process that still names the run's folder in its arguments or environment, with
    its descendants (`wsx task reap`, libproc, no `ps`): a pane's agent or a check's shell left
    the run's process groups, so a group stop misses it. Call it when a run ends, after its
    wsxd stops. ref: docs/tasks.md "Scenarios" """
    try:
        done = subprocess.run([str(wsx), "task", "reap", str(folder)], capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired) as error:
        print("reap %s: %s" % (folder, error), file=sys.stderr)
        return
    if done.returncode:
        print("reap %s: %s" % (folder, done.stderr.strip()), file=sys.stderr)


def host_screens(path):
    """Print the screens of the hidden host sessions (`task-...`, not a task's own `task-<n>`): a host
    writes its progress there, and a failed run's wsxd stops after it (and a deploy removes its copy)."""
    try:
        snapshot = call(path, "snapshot")["data"]
        hosts = {session["id"]: session["label"] for session in snapshot["sessions"]
                 if session["label"].startswith("task-") and not re.fullmatch(r"task-\d+(-hand)?", session["label"])}
        labels = {pane["id"]: hosts[pane["session_id"]] for pane in snapshot["panes"] if pane["session_id"] in hosts}
        frames = call(path, "frames", {"pane_ids": sorted(labels)})["data"]["frames"] if labels else []
    except (OSError, RuntimeError, KeyError, ValueError) as error:
        print("host screens: %s" % error, file=sys.stderr)
        return
    for frame in frames:
        cols = frame["cols"]
        rows = ["".join(cell[0] for cell in frame["cells"][row * cols:(row + 1) * cols]).rstrip() for row in range(frame["rows"])]
        print("== host screen %s" % labels.get(frame["pane_id"], frame["pane_id"]), file=sys.stderr)
        for row in rows:
            if row:
                print("   " + row, file=sys.stderr)
    sys.stderr.flush()


def fixture(source):
    """A fixture program's source with `PROTOCOL` set: it runs on its own and cannot import this."""
    return source.replace("@PROTOCOL@", str(PROTOCOL))


def send(client, method, params=None):
    request = {"method": method}
    if params is not None:
        request["params"] = params
    client.sendall(json.dumps(request).encode() + b"\n")


def recv_line(client):
    data = BUFFERS.get(client, b"")
    while b"\n" not in data:
        chunk = client.recv(65536)
        if not chunk:
            raise RuntimeError("wsxd closed response")
        data += chunk
        if len(data) > 32 * 1024 * 1024:
            raise RuntimeError("oversized response")
    line, remainder = data.split(b"\n", 1)
    BUFFERS[client] = remainder
    return json.loads(line)


def connect(path, timeout=5):
    """A connection that said hello. The caller closes it."""
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        client.settimeout(timeout)
        client.connect(str(path))
        client.sendall(HELLO)
        hello = recv_line(client)
        assert hello["type"] == "hello", hello
    except BaseException:
        client.close()
        raise
    return client


def call(path, method, params=None, timeout=5):
    """One request on its own connection, and its answer."""
    with connect(path, timeout) as client:
        send(client, method, params)
        return recv_line(client)


stream_send_lock = threading.Lock()


def send_stream(stream, message):
    with stream_send_lock:
        stream.sendall(json.dumps(message).encode() + b"\n")


def heartbeat_streams(streams, done):
    """Renew each stream's lease every second until `done`; a stream wsxd ended is skipped.

    Close a stream under `stream_send_lock`, so a heartbeat never reaches a reused descriptor."""
    while not done.wait(1):
        for stream in list(streams):
            try:
                send_stream(stream, {"type": "heartbeat"})
            except OSError:
                pass
