#!/usr/bin/env python3
"""Terminal hot-path benchmark (docs/design/hot-paths/README.md). Run it through bench-terminal.sh.

Each cell starts a fresh wsxd of one build under .work/bench, runs one case and reads wsxd's
(and `wsx web serve`'s) CPU time from the kernel (`proc_pidinfo`: `ps` is refused in the task
boundary). CPU time, never wall time, is the number to compare: the machine's load varies.
Runs alternate between the builds, so a before and an after see the same minutes.
"""
import argparse
import ctypes
import json
import os
import random
import shutil
import socket
import statistics
import subprocess
import sys
import threading
import time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORK = os.path.join(REPO, ".work", "bench")
PROTOCOL = 16

_libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
_libc = ctypes.CDLL("/usr/lib/libSystem.dylib")


class _Timebase(ctypes.Structure):
    _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]


class _TaskInfo(ctypes.Structure):
    _fields_ = [(name, ctypes.c_uint64) for name in (
        "virtual_size resident_size total_user total_system threads_user threads_system").split()
    ] + [(name, ctypes.c_int32) for name in (
        "policy faults pageins cow_faults messages_sent messages_received syscalls_mach "
        "syscalls_unix csw threadnum numrunning priority").split()]


_tb = _Timebase()
_libc.mach_timebase_info(ctypes.byref(_tb))


def cpu(pid):
    """(CPU seconds, context switches, syscalls) of a process so far."""
    info = _TaskInfo()
    size = _libproc.proc_pidinfo(pid, 4, 0, ctypes.byref(info), ctypes.sizeof(info))
    if size <= 0:
        raise RuntimeError(f"proc_pidinfo({pid}) failed")
    ticks = info.total_user + info.total_system
    return (
        ticks * _tb.numer / _tb.denom / 1e9,
        info.csw,
        info.syscalls_unix + info.syscalls_mach,
    )


def mixed_file(megabytes):
    """A seeded mix of plain text, SGR colour, cursor moves and wide characters."""
    path = os.path.join(WORK, f"mixed-{megabytes}M.bin")
    if os.path.exists(path) and os.path.getsize(path) == megabytes * 1024 * 1024:
        return path
    rng = random.Random(664)
    words = ["alpha", "build", "cargo", "daemon", "error", "frame", "ghost", "handle", "index",
             "json", "kernel", "layout", "mutex", "notify", "output", "pane", "queue", "render",
             "stream", "tokio", "unwrap", "vector", "wsxd", "xterm", "yield", "zero"]
    wide = ["日本語", "한글텍스트", "─┼─│┌┐└┘", "😀🚀", "é à ü"]
    lines = []
    for _ in range(40000):
        kind = rng.random()
        text = " ".join(rng.choice(words) for _ in range(rng.randint(4, 18)))
        if kind < 0.60:
            lines.append(text)
        elif kind < 0.82:
            parts = []
            for word in text.split():
                color = rng.choice([
                    f"\x1b[38;5;{rng.randint(0, 255)}m",
                    f"\x1b[38;2;{rng.randint(0, 255)};{rng.randint(0, 255)};{rng.randint(0, 255)}m",
                    "\x1b[1m", "\x1b[4m", "\x1b[7m", f"\x1b[4{rng.randint(0, 7)}m",
                ])
                parts.append(f"{color}{word}\x1b[0m")
            lines.append(" ".join(parts))
        elif kind < 0.92:
            lines.append(f"\x1b[{rng.randint(1, 20)};{rng.randint(1, 60)}H\x1b[2K{text}\x1b[K")
        else:
            lines.append(text + " " + rng.choice(wide))
    block = ("\n".join(lines) + "\n").encode()
    target = megabytes * 1024 * 1024
    with open(path, "wb") as out:
        written = 0
        while written < target:
            piece = block[: target - written]
            out.write(piece)
            written += len(piece)
    return path


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


class Instance:
    """One wsxd (and optionally `wsx web serve`) of one build, alone under .work/bench/<label>."""

    def __init__(self, label, bindir):
        self.bindir = bindir
        self.home = os.path.join(WORK, "home-" + label)
        shutil.rmtree(self.home, ignore_errors=True)
        project = os.path.join(self.home, "project")
        for sub in ("state", "cache", "project", "config/web"):
            os.makedirs(os.path.join(self.home, sub))
        os.chmod(self.home, 0o700)
        os.chmod(os.path.join(self.home, "state"), 0o700)
        os.chmod(os.path.join(self.home, "config/web"), 0o700)
        with open(os.path.join(self.home, "config", "config-v2.toml"), "w") as config:
            config.write(f'[[projects]]\nname = "scratch"\npath = "{project}"\n')
        git = ["git", "-C", project]
        subprocess.run(git + ["init", "-q", "-b", "main"], check=True)
        with open(os.path.join(project, "README.md"), "w") as readme:
            readme.write("# scratch\n")
        subprocess.run(git + ["add", "README.md"], check=True)
        subprocess.run(
            git + ["-c", "user.name=bench", "-c", "user.email=bench@localhost", "commit", "-q", "-m", "start"],
            check=True,
        )
        self.socket = os.path.join(self.home, "state", "wsx.sock")
        # ^ A task host's own WSX_* variables would make this wsx a task client.
        clean = {k: v for k, v in os.environ.items() if not k.lower().startswith("wsx_")}
        self.env = dict(
            clean,
            WSX_HOME=self.home,
            WSX_SOCKET=self.socket,
            WSX_DAEMON_BIN=os.path.join(bindir, "wsxd"),
        )
        self.web = None
        self.wsx("daemon", "recover")
        self.pid = self.find_pid()

    def wsx(self, *args):
        done = subprocess.run(
            [os.path.join(self.bindir, "wsx"), *args],
            env=self.env, capture_output=True, text=True, timeout=120,
        )
        if done.returncode != 0:
            raise RuntimeError(f"wsx {' '.join(args)}: {done.stderr or done.stdout}")
        return done.stdout

    def find_pid(self):
        for _ in range(100):
            out = subprocess.run(
                ["pgrep", "-f", os.path.join(self.bindir, "wsxd")], capture_output=True, text=True
            ).stdout.split()
            if out:
                return int(out[0])
            time.sleep(0.1)
        raise RuntimeError("wsxd did not start")

    def start_web(self):
        port = free_port()
        site = os.path.join(self.home, "config", "web", "bench.toml")
        with open(site, "w") as out:
            out.write(
                f'id = "bench"\nname = "bench"\nport = {port}\n'
                f'public_origin = "http://127.0.0.1:{port}"\npanels = ["chat", "files", "terminal"]\n'
                'theme = "default"\n\n[access]\nprojects = "all"\n'
                'capabilities = ["chat_send", "files_read", "terminal_view", "terminal_input", "task_view", "session_start"]\n'
                'agent_command = ["claude", "--permission-mode", "auto"]\n'
            )
        os.chmod(site, 0o600)
        self.web = subprocess.Popen(
            [os.path.join(self.bindir, "wsx"), "web", "serve", "bench"],
            env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        time.sleep(2)

    def session(self, name, command):
        out = self.wsx("session", "create", "--name", name, "--command", command, "-p", "scratch", "--json")
        data = json.loads(out)
        return find_pane_id(data)

    def stop(self):
        if self.web:
            self.web.terminate()
            self.web.wait()
        try:
            self.wsx("daemon", "stop", "--force")
        except Exception:
            pass


def find_pane_id(value):
    if isinstance(value, dict):
        for key in ("pane_id", "primary_pane_id"):
            if key in value:
                return value[key]
        for item in value.values():
            found = find_pane_id(item)
            if found is not None:
                return found
    elif isinstance(value, list):
        for item in value:
            found = find_pane_id(item)
            if found is not None:
                return found
    return None


class Client:
    """A stream client that reads and discards: the cost it puts on wsxd is the point."""

    def __init__(self, inst, kind, pane_id):
        self.bytes = 0
        self.lines = 0
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(inst.socket)
        self.sock.sendall(json.dumps({"method": "hello", "params": {"protocol": PROTOCOL}}).encode() + b"\n")
        self.reader = self.sock.makefile("rb")
        self.reader.readline()
        params = {"pane_id": pane_id, "client_id": random.getrandbits(53), "takeover": True,
                  "rows": 0 if kind == "raw" else 40, "cols": 0 if kind == "raw" else 120}
        if kind == "frame":
            params["heartbeat"] = True
        method = "terminal_raw_subscribe" if kind == "raw" else "terminal_subscribe"
        self.sock.sendall(json.dumps({"method": method, "params": params}).encode() + b"\n")
        self.stop = False
        self.thread = threading.Thread(target=self.drain, daemon=True)
        self.thread.start()

    def drain(self):
        self.sock.settimeout(1)
        while not self.stop:
            try:
                data = self.sock.recv(1 << 20)
            except socket.timeout:
                continue
            except OSError:
                return
            if not data:
                return
            self.bytes += len(data)
            self.lines += data.count(b"\n")

    def close(self):
        self.stop = True
        self.thread.join(timeout=3)
        self.sock.close()


def wait_files(paths, limit=900):
    start = time.monotonic()
    while not all(os.path.exists(path) for path in paths):
        if time.monotonic() - start > limit:
            raise RuntimeError("output did not finish")
        time.sleep(0.02)
    return time.monotonic() - start


def run_output(inst, variant, panes, megabytes, profile=None):
    data = mixed_file(megabytes)
    if variant == "web":
        inst.start_web()
    done = [os.path.join(inst.home, f"done-{index}") for index in range(panes)]
    # ^ Each shell waits for a `go` file, so a stream client attaches before any output and the
    # input lease stays free of the CLI's own writes.
    go = os.path.join(inst.home, "go")
    ids = [
        inst.session(
            f"b{index}",
            f"while [ ! -e '{go}' ]; do sleep 0.05; done; cat '{data}'; touch '{done[index]}'",
        )
        for index in range(panes)
    ]
    time.sleep(1)
    client = None
    if variant in ("raw", "frame"):
        client = Client(inst, variant, ids[0])
        time.sleep(0.5)
    base = cpu(inst.pid)
    web_base = cpu(inst.web.pid) if inst.web else None
    start = time.monotonic()
    open(go, "w").close()
    sampler = None
    if profile:
        sampler = subprocess.Popen(
            ["sample", str(inst.pid), str(profile[1]), "-file", profile[0]],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
    wait_files(done)
    wall = time.monotonic() - start
    after = cpu(inst.pid)
    web_after = cpu(inst.web.pid) if inst.web else None
    if sampler:
        sampler.wait()
    row = {
        "wsxd_cpu": after[0] - base[0],
        "wsxd_cpu_per_mb": (after[0] - base[0]) / (panes * megabytes),
        "wall": wall,
        "wsxd_csw_per_mb": (after[1] - base[1]) / (panes * megabytes),
    }
    if web_after:
        row["web_cpu"] = web_after[0] - web_base[0]
    if client:
        row["client_mb"] = client.bytes / 1e6
        row["client_msgs"] = client.lines
        client.close()
    return row


def run_idle(inst, variant, seconds):
    if variant == "web":
        inst.start_web()
    pane = inst.session("idle", "")
    time.sleep(1)
    client = Client(inst, variant, pane) if variant in ("raw", "frame") else None
    time.sleep(2)
    base = cpu(inst.pid)
    web_base = cpu(inst.web.pid) if inst.web else None
    time.sleep(seconds)
    after = cpu(inst.pid)
    row = {
        "wsxd_cpu_ms_per_s": (after[0] - base[0]) / seconds * 1000,
        "wsxd_wakeups_per_s": (after[1] - base[1]) / seconds,
    }
    if inst.web:
        web_after = cpu(inst.web.pid)
        row["web_cpu_ms_per_s"] = (web_after[0] - web_base[0]) / seconds * 1000
        row["web_wakeups_per_s"] = (web_after[1] - web_base[1]) / seconds
    if client:
        client.close()
    return row


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--build", action="append", required=True, metavar="LABEL=DIR",
                        help="a directory holding wsx and wsxd; repeat to compare builds")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--mb", type=int, default=200)
    parser.add_argument("--panes", type=int, default=8)
    parser.add_argument("--idle-secs", type=int, default=60)
    parser.add_argument("--cases", default="throughput,many,idle")
    parser.add_argument("--variants", default="none,raw,frame,web")
    parser.add_argument("--profile", help="folder for `sample` reports of the throughput case")
    args = parser.parse_args()
    os.makedirs(WORK, exist_ok=True)
    builds = [item.split("=", 1) for item in args.build]
    cases = args.cases.split(",")
    variants = args.variants.split(",")
    results = {}

    def cell(case, variant, runner):
        for run in range(args.runs):
            for label, bindir in builds:
                inst = Instance(f"{label}", bindir)
                try:
                    row = runner(inst)
                finally:
                    inst.stop()
                results.setdefault((case, variant, label), []).append(row)
                print(f"{case:10} {variant:6} {label:8} run {run + 1}: " + " ".join(
                    f"{key}={value:.4f}" for key, value in row.items()), flush=True)

    for case in cases:
        for variant in variants:
            if case == "throughput":
                def runner(inst, variant=variant):
                    profile = None
                    if args.profile:
                        os.makedirs(args.profile, exist_ok=True)
                        profile = (os.path.join(args.profile, f"throughput-{variant}.sample.txt"), 3)
                    return run_output(inst, variant, 1, args.mb, profile)
                cell(case, variant, runner)
            elif case == "many":
                def runner(inst, variant=variant):
                    profile = None
                    if args.profile:
                        os.makedirs(args.profile, exist_ok=True)
                        profile = (os.path.join(args.profile, f"many-{variant}.sample.txt"), 3)
                    return run_output(inst, variant, args.panes, max(args.mb // args.panes, 8), profile)
                cell(case, variant, runner)
            elif case == "idle":
                cell(case, variant, lambda inst, variant=variant: run_idle(inst, variant, args.idle_secs))

    print("\n| case | variant | build | " + " | ".join(sorted({key for rows in results.values() for row in rows for key in row})) + " |")
    columns = sorted({key for rows in results.values() for row in rows for key in row})
    print("|---|---|---|" + "---|" * len(columns))
    for (case, variant, label), rows in results.items():
        cells = []
        for column in columns:
            values = [row[column] for row in rows if column in row]
            if not values:
                cells.append("")
            else:
                cells.append(f"{statistics.median(values):.4g} ({min(values):.4g}–{max(values):.4g})")
        print(f"| {case} | {variant} | {label} | " + " | ".join(cells) + " |")
    with open(os.path.join(WORK, "last-results.json"), "w") as out:
        json.dump({"|".join(key): rows for key, rows in results.items()}, out, indent=1)


if __name__ == "__main__":
    sys.exit(main())
