#!/usr/bin/env python3
"""What workers ran, per task: read only. Task logs (`~/.local/state/wsx/tasks/*/<n>/log.jsonl`)
give the host's check runs (`check_run`, `checks`: `ms`, `queued_ms`); the worker's Claude
transcript (`~/.claude/projects/<copy path>/*.jsonl`) gives its Bash commands. Rows are tasks
that started before or after a cut (default: #713 landed, 2026-12-17 12:25:55 KST).

    python3 -I docs/design/check-first/loop.py [--cut UNIX_MS] [--project NAME] [--json]
"""
import argparse, glob, json, os, re, sys

CUT = 1797477955281  # #713 landed
KINDS = [
    ("quick", re.compile(r"\bcargo check\b")),
    ("scoped", re.compile(r"\bwsx task scoped\b")),
    ("nextest_ws", re.compile(r"\bcargo (nextest run|test)\b.*--workspace")),
    ("nextest", re.compile(r"\bcargo (nextest run|test)\b")),
    ("build", re.compile(r"\bcargo build\b")),
    ("check_run", re.compile(r"\bwsx task check-run\b")),
]


def lines(path):
    try:
        with open(path) as f:
            for line in f:
                try:
                    yield json.loads(line)
                except ValueError:
                    pass
    except OSError:
        return


def slug(path):
    return re.sub(r"[^A-Za-z0-9]", "-", path)


def commands(copy):
    """The Bash commands of the worker's Claude sessions in `copy`."""
    found = []
    root = os.path.expanduser("~/.claude/projects/" + slug(copy))
    for path in glob.glob(root + "/*.jsonl"):
        for entry in lines(path):
            message = entry.get("message") or {}
            content = message.get("content")
            if isinstance(content, str):
                continue
            for part in content or []:
                if part.get("type") == "tool_use" and part.get("name") == "Bash":
                    found.append((part.get("input") or {}).get("command") or "")
    return found


def task_row(project_dir, number):
    base = os.path.join(project_dir, str(number))
    try:
        record = json.load(open(os.path.join(base, "task.json")))
    except (OSError, ValueError):
        return None
    row = {"project": os.path.basename(project_dir).rsplit("-", 1)[0], "id": number,
           "adapter": record.get("adapter"), "created": record.get("created_unix_ms", 0),
           "quick": 0, "scoped": 0, "nextest_ws": 0, "nextest": 0, "build": 0, "check_run": 0,
           "runs": 0, "run_s": 0.0, "wait_s": 0.0, "final_s": 0.0, "final_wait_s": 0.0,
           "transcript": False}
    for entry in lines(os.path.join(base, "log.jsonl")):
        kind = entry.get("kind")
        if kind in ("check_run", "checks"):
            # ^ A `ci:` result is an end-to-end scenario of the time before they were removed.
            results = [r for r in entry.get("results", []) if not r.get("command", "").startswith("ci:")]
            ran = sum(r.get("ms", 0) for r in results) / 1000
            waited = sum(r.get("queued_ms", 0) for r in results) / 1000
            if kind == "check_run":
                row["runs"] += 1
                row["run_s"] += ran
                row["wait_s"] += waited
            else:
                row["final_s"] += ran
                row["final_wait_s"] += waited
    if record.get("adapter") == "claude":
        cmds = commands(record.get("working_copy", ""))
        row["transcript"] = bool(cmds)
        for cmd in cmds:
            for name, pattern in KINDS:
                if pattern.search(cmd):
                    row[name] += 1
                    if name == "nextest_ws":
                        row["nextest"] += 1  # a workspace run is an own run too
                    break
    return row


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cut", type=int, default=CUT)
    parser.add_argument("--project")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()
    tasks = os.path.expanduser("~/.local/state/wsx/tasks")
    rows = []
    for project in sorted(glob.glob(tasks + "/*-????????")):
        if args.project and not os.path.basename(project).startswith(args.project + "-"):
            continue
        for name in os.listdir(project):
            if name.isdigit():
                row = task_row(project, int(name))
                if row and row["transcript"]:
                    rows.append(row)
    if args.json:
        json.dump(rows, sys.stdout)
        return
    keys = ["quick", "scoped", "nextest", "nextest_ws", "build", "check_run", "runs"]
    head = "| " + " | ".join(keys) + " | run s | wait s | final s |"
    cols = "|" + "---:|" * (len(keys) + 3)
    before = [r for r in rows if r["created"] < args.cut and r["project"] == "wsx"]
    after = [r for r in rows if r["created"] >= args.cut]
    mean = lambda group, k: sum(r[k] for r in group) / max(len(group), 1)
    print("| tasks | " + head[2:])
    print("|---|" + cols[1:])
    for label, group in (("wsx before", before), ("after", after)):
        print(f"| {label} ({len(group)}) | " + " | ".join(f"{mean(group, k):.1f}" for k in keys)
              + f" | {mean(group, 'run_s'):.0f} | {mean(group, 'wait_s'):.0f} | {mean(group, 'final_s'):.0f} |")
    print()
    print("| task | " + head[2:])
    print("|---|" + cols[1:])
    for r in sorted(after, key=lambda r: r["created"]):
        print(f"| {r['project']}#{r['id']} | " + " | ".join(str(r[k]) for k in keys)
              + f" | {r['run_s']:.0f} | {r['wait_s']:.0f} | {r['final_s']:.0f} |")

main()
