"""Web, CLI, wsxd and TUI half of scripts/bench-reads.sh: the median wall time of each read path, runs
interleaved, on the startup bench's state with its chats padded to the real logs' sizes and 30 shell
sessions in wsxd. A bench, never a test (AGENTS.md "Test placement"). Python 3.9 compatible.
  python3 scripts/bench-reads.py <bench dir> <wsx> <site port> <public port> <pairing code> [runs]
"""
import glob
import http.client
import re
import threading
import json
import os
import random
import statistics
import subprocess
import sys
import time

B, WSX, SITE, PUBLIC, CODE = sys.argv[1:6]
RUNS = int(sys.argv[6]) if len(sys.argv) > 6 else 15
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
NOW = int(time.time() * 1000)


def tasks_root():
    hits = glob.glob(B + "/state/**/tasks/chats", recursive=True) + glob.glob(B + "/**/tasks/chats", recursive=True)
    return os.path.dirname(sorted(hits)[0])


def real_sizes():
    sizes = sorted(
        os.path.getsize(p) for p in glob.glob(os.path.expanduser("~/.local/state/wsx/tasks/chats/*/log.jsonl"))
    )
    return sizes or [200_000]


def line(kind, at, **rest):
    return json.dumps({"unix_ms": at, "kind": kind, **rest}) + "\n"


def pad(path, size, rng, first_id):
    """Append turns (an owner message, progress lines, a reply) until the log is `size` bytes."""
    have = os.path.getsize(path) if os.path.exists(path) else 0
    words = "the chat host reads its log and the lead answers with a plan then a list of changes".split()
    sentence = lambda n: " ".join(rng.choice(words) for _ in range(n))
    out, total, ident = [], have, first_id
    # ^ The newest entry is `now`; older ones go back a minute per turn.
    turns = max(1, (size - have) // 2500)
    at = NOW - turns * 60_000
    while total < size:
        at += 60_000
        entries = [line("message", at, id=ident, text=sentence(rng.randint(15, 70)), **{"from": "owner"})]
        for _ in range(rng.randint(2, 6)):
            entries.append(line("agent", at + 1, text=sentence(rng.randint(8, 24))))
        entries.append(line("delivered", at + 2, ids=[ident]))
        entries.append(line("reply", at + 3, id=ident + 1, answers=[ident], text=sentence(rng.randint(80, 330))))
        ident += 2
        chunk = "".join(entries)
        out.append(chunk)
        total += len(chunk)
    with open(path, "a") as log:
        log.write("".join(out))


def setup():
    marker = B + "/chat-reads-padded"
    if os.path.exists(marker):
        return json.load(open(marker))
    root = tasks_root()
    rng = random.Random(7)
    sizes, made = real_sizes(), {}
    for at, folder in enumerate(sorted(glob.glob(root + "/chats/*/"))):
        name = os.path.basename(folder.rstrip("/"))
        if not os.path.exists(folder + "chat.json"):
            continue
        size = sizes[at % len(sizes)]
        pad(folder + "log.jsonl", size, rng, 1000)
        made[name] = size
    # ^ Three tasks in bench-05, `ready`, working in the project's own repo (one commit): a floor for the git a sheet runs.
    project = glob.glob(root + "/bench-05-*")[0]
    pid = os.path.basename(project)
    path = B + "/projects/bench-05"
    for n in (1, 2, 3):
        os.makedirs(f"{project}/{n}", exist_ok=True)
        record = {
            "id": n, "project": "bench-05", "project_id": pid, "project_path": path, "default_branch": "main",
            "base": "main", "branch": f"task-{n}", "working_copy": path, "pane_id": None, "adapter": "claude",
            "model": "sonnet", "checks": [], "agent_session": None, "state": "ready", "revision": 1,
            "created_unix_ms": NOW - 3_600_000, "updated_unix_ms": NOW - 60_000, "state_unix_ms": NOW - 60_000,
            "title": f"bench task {n}",
        }
        json.dump(record, open(f"{project}/{n}/task.json", "w"))
        with open(f"{project}/{n}/log.jsonl", "w") as log:
            log.write(json.dumps({"unix_ms": NOW - 3_000_000, "kind": "created"}) + "\n")
    info = {"padded": made, "root": root}
    json.dump(info, open(marker, "w"))
    return info


def sessions(info):
    """30 shell sessions (bench-NN, two or more each), the first time: a mutation's latency is the time of
    `session create`, which answers after wsxd wrote its state (docs/daemon-state-store.md)."""
    marker = B + "/bench-sessions"
    if os.path.exists(marker):
        return json.load(open(marker))
    times = []
    for at in range(30):
        code, ms, _ = run_cli(["session", "create", "-p", f"bench-{at % 19 + 1:02d}", "--name", f"s{at}", "--json"])
        times.append(round(ms, 1))
    made = {"create_ms": times, "median_create_ms": round(statistics.median(times), 1)}
    json.dump(made, open(marker, "w"))
    return made


def first_session():
    done = subprocess.run([WSX, "session", "list", "--json"], capture_output=True, text=True, env=cli_env())
    found = re.search(r'"(?:session_id|id)":\s*(\d+)', done.stdout)
    return found.group(1) if found else None


def cpu_seconds(pid):
    """User + system CPU seconds of a process, from libproc (`ps` is refused inside the boundary)."""
    import ctypes

    class TaskInfo(ctypes.Structure):
        _fields_ = [("virtual_size", ctypes.c_uint64), ("resident_size", ctypes.c_uint64),
                    ("total_user", ctypes.c_uint64), ("total_system", ctypes.c_uint64),
                    ("threads_user", ctypes.c_uint64), ("threads_system", ctypes.c_uint64)] + [
                    (f"f{n}", ctypes.c_int32) for n in range(12)]

    class Timebase(ctypes.Structure):
        _fields_ = [("numer", ctypes.c_uint32), ("denom", ctypes.c_uint32)]

    try:
        libc = ctypes.CDLL("/usr/lib/libproc.dylib")
        info, base = TaskInfo(), Timebase()
        ctypes.CDLL("/usr/lib/libSystem.B.dylib").mach_timebase_info(ctypes.byref(base))
        got = libc.proc_pidinfo(pid, 4, 0, ctypes.byref(info), ctypes.sizeof(info))  # PROC_PIDTASKINFO
        if got <= 0:
            return None
        return (info.total_user + info.total_system) * base.numer / base.denom / 1e9
    except OSError:
        return None


def events_probe(site, info):
    """The web's event stream (`/api/events`, `events.rs`): the CPU of the site process idle, then while 20
    files of the task store change, and the time from a change to the stream's next chunk."""
    pid = int(open(B + "/web.pid").read())
    got, stop = [], threading.Event()

    def reader():
        conn = http.client.HTTPConnection("127.0.0.1", int(SITE), timeout=30)
        conn.request("GET", "/api/events?page=benchpage01", headers={
            "Host": f"127.0.0.1:{PUBLIC}", "Cookie": site.cookie})
        reply = conn.getresponse()
        while not stop.is_set():
            chunk = reply.fp.readline()
            if not chunk:
                return
            got.append((time.perf_counter(), chunk))

    threading.Thread(target=reader, daemon=True).start()
    time.sleep(2)
    start = cpu_seconds(pid)
    time.sleep(10)
    idle = cpu_seconds(pid)
    files = sorted(glob.glob(info["root"] + "/chats/*/chat.json"))
    delays, before, began = [], cpu_seconds(pid), time.perf_counter()
    for at in range(20):
        mark, seen = time.perf_counter(), len(got)
        os.utime(files[at % len(files)], None)
        while len(got) == seen and time.perf_counter() - mark < 3:
            time.sleep(0.005)
        if len(got) > seen:
            delays.append((got[seen][0] - mark) * 1000)
        time.sleep(0.3)
    after, took = cpu_seconds(pid), time.perf_counter() - began
    stop.set()
    cpu = lambda a, b: None if a is None or b is None else round(b - a, 3)
    rate = cpu(start, idle) / 10 if cpu(start, idle) is not None else 0
    net = None if cpu(before, after) is None else round((cpu(before, after) - rate * took) / 20 * 1000, 1)
    return {
        "idle_cpu_s_per_10s": cpu(start, idle), "burst_seconds": round(took, 1), "burst_cpu_s": cpu(before, after),
        "cpu_ms_per_change_above_idle": net,
        "change_to_event_median_ms": round(statistics.median(delays), 1) if delays else None,
        "change_to_event_max_ms": round(max(delays), 1) if delays else None, "events_seen": len(delays),
    }


class Site:
    def __init__(self):
        self.cookie = ""
        status, body, head, _, _ = self.get("/api/pair", {"code": CODE, "name": "bench"}, post=True)
        assert status == 200, f"pairing refused: {status} {body[:200]}"
        self.cookie = head.split(";")[0]

    def get(self, path, body=None, post=False):
        conn = http.client.HTTPConnection("127.0.0.1", int(SITE))
        headers = {"Host": f"127.0.0.1:{PUBLIC}", "Origin": f"https://127.0.0.1:{PUBLIC}", "Cookie": self.cookie}
        data = None
        if post:
            data, headers["Content-Type"] = json.dumps(body), "application/json"
        start = time.perf_counter()
        conn.request("POST" if post else "GET", path, data, headers)
        reply = conn.getresponse()
        text = reply.read()
        ms = (time.perf_counter() - start) * 1000
        conn.close()
        return reply.status, text, reply.getheader("Set-Cookie") or "", ms, len(text)


def timed(site, path):
    status, text, _, ms, size = site.get(path)
    return status, ms, size


def invalidate(info):
    """A project's stamp moves: touch each project's `chat.json` files, so the overviews are built again."""
    for path in glob.glob(info["root"] + "/chats/*/chat.json"):
        os.utime(path, None)


def cli_env():
    return {k: v for k, v in os.environ.items() if k not in ("WSX_PANE_ID", "WSX_TASK_BROKER", "WSX_TASK_ACTOR")}


def run_cli(args):
    env = cli_env()
    start = time.perf_counter()
    done = subprocess.run([WSX] + args, env=env, capture_output=True, text=True)
    return done.returncode, (time.perf_counter() - start) * 1000, len(done.stdout)


def main():
    info = setup()
    made = sessions(info)
    session = first_session()
    site = Site()
    # ^ Pairing is rate limited: `get` is used for it as a POST above; the reads below are GETs.
    status, text, _, _, _ = site.get("/api/tasks")
    homes = json.loads(text)
    project = next(h for h in homes if any(c.get("name") == "side-05" for c in (h.get("chats") or [])))["project"]
    rows = next(h for h in homes if h["project"] == project)["chats"]
    base = f"/api/tasks/{project}"
    # ^ A message a fifth into the main chat's log: older than the tail the page opens at.
    main_log = glob.glob(info["root"] + "/chats/lead-05/log.jsonl")[0]
    ids = [json.loads(l)["id"] for l in open(main_log) if '"kind": "message"' in l]
    around = ids[len(ids) // 5]
    cases = [
        ("web Home, warm (overviews kept)", lambda: timed(site, "/api/tasks"), False),
        ("web Home, cold (stamps moved)", lambda: timed(site, "/api/tasks"), True),
        ("web project overview, cold", lambda: timed(site, base), True),
        ("web chat page, main chat", lambda: timed(site, base + "/chat"), False),
        ("web chat page, named chat", lambda: timed(site, base + "/chat?chat=side-05"), False),
        ("web chat thread/around a message", lambda: timed(site, base + f"/chat?around={around}"), False),
        ("web task sheet (detail)", lambda: timed(site, base + "/t/1"), False),
        ("web mentions (the @ list)", lambda: timed(site, base + "/mentions"), False),
        ("web skills (the / list)", lambda: timed(site, base + "/skills"), False),
        ("cli wsx chat ledger", lambda: run_cli(["chat", "ledger", "-p", "bench-05", "--json"]), False),
        ("cli wsx chat list", lambda: run_cli(["chat", "list", "-p", "bench-05", "--json"]), False),
        ("cli wsx chat read (main chat)", lambda: run_cli(["chat", "read", "-p", "bench-05", "--json"]), False),
        ("web api/session", lambda: timed(site, "/api/session"), False),
        ("web api/machine", lambda: timed(site, "/api/machine"), False),
        ("web projects/suggest", lambda: timed(site, "/api/projects/suggest?q=bench"), False),
        ("web project panels", lambda: timed(site, f"/api/projects/{project}/panels"), False),
        ("web tasks/usage (all projects)", lambda: timed(site, "/api/tasks/usage"), False),
        ("web tasks/agents", lambda: timed(site, "/api/tasks/agents"), False),
        ("web chat/host", lambda: timed(site, base + "/chat/host"), False),
        ("web chat/changes (private copy)", lambda: timed(site, base + "/chat/changes"), False),
        ("web routines", lambda: timed(site, base + "/routines"), False),
        ("web media", lambda: timed(site, base + "/media"), False),
        ("web deploy", lambda: timed(site, base + "/deploy"), False),
        ("web session timeline", lambda: timed(site, f"/api/chat/{session}/timeline"), False),
        ("web session commands", lambda: timed(site, f"/api/chat/{session}/commands"), False),
        ("cli wsx status", lambda: run_cli(["status"]), False),
        ("cli wsx worktree list", lambda: run_cli(["worktree", "list", "--json"]), False),
        ("cli wsx session list", lambda: run_cli(["session", "list", "--json"]), False),
        ("cli wsx daemon status", lambda: run_cli(["daemon", "status"]), False),
        ("cli wsx task list", lambda: run_cli(["task", "list", "-p", "bench-05", "--json"]), False),
        ("cli wsx task show 1", lambda: run_cli(["task", "show", "1", "-p", "bench-05", "--json"]), False),
        ("cli wsx task why 1", lambda: run_cli(["task", "why", "1", "-p", "bench-05"]), False),
        ("cli wsx task review 1", lambda: run_cli(["task", "review", "1", "-p", "bench-05"]), False),
        ("cli wsx memory status", lambda: run_cli(["memory", "status", "--scope", "default"]), False),
        ("cli wsx memory search", lambda: run_cli(["memory", "search", "chat", "--scope", "default"]), False),
        ("cli wsx routine list", lambda: run_cli(["routine", "list", "-p", "bench-05"]), False),
        ("cli wsx project deployed", lambda: run_cli(["project", "deployed", "-p", "bench-05"]), False),
    ]
    times = {name: [] for name, _, _ in cases}
    sizes, codes = {}, {}
    for _ in range(RUNS):
        for name, call, cold in cases:
            if cold:
                invalidate(info)
            result = call()
            codes[name], ms = result[0], result[1]
            sizes[name] = result[2] if len(result) > 2 else 0
            times[name].append(ms)
    gits = {}
    for name, call, cold in cases:
        # ^ One more call per path with the shim's log emptied: the git commands it started (wsxd's own are in it too).
        open(os.environ["WSX_BENCH_GIT_LOG"], "w").close()
        if cold:
            invalidate(info)
        call()
        gits[name] = len(open(os.environ["WSX_BENCH_GIT_LOG"]).read().splitlines())
    table = [
        {
            "path": name,
            "median_ms": round(statistics.median(times[name]), 1),
            "min_ms": round(min(times[name]), 1),
            "max_ms": round(max(times[name]), 1),
            "status": codes[name],
            "reply_bytes": sizes[name],
            "git_calls": gits[name],
        }
        for name, _, _ in cases
    ]
    def tui(args):
        env = {k: v for k, v in os.environ.items() if k != "WSX_PANE_ID"}
        env["BENCH_TUI_ARGS"] = args
        done = subprocess.run(
            [sys.executable, "-B", ROOT + "/scripts/bench-startup.py", WSX, B + "/projects/bench-01", "bench-19", "5"],
            capture_output=True, text=True, env=env)
        return (done.stdout.strip() or done.stderr.strip())[-300:]

    events = events_probe(site, info)
    print(json.dumps({
        "runs": RUNS, "project": project, "home_rows_of_project": len(rows or []),
        "padded_chats": len(info["padded"]), "padded_bytes": sum(info["padded"].values()),
        "paths": table, "sessions": made, "events": events,
        "tui_startup_chat_mode": tui("chat"), "tui_startup_session_mode": tui(""),
    }))


main()
