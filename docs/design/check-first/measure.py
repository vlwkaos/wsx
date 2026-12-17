#!/usr/bin/env python3
"""What one edit costs a task copy in each check. ref: docs/design/check-first.md

    measure.py [--only quick|scoped|full] [--edit wsx-core|wsx] [--setting A|B]

Run in a task copy. Per cell it runs the command once on the unedited tree (warm), edits one
function, runs it again (measured), and reverts the edit with git. Appends one JSON line per
cell to `.work/check-first/results.jsonl`: `cpu_s` (user+sys of every process the command ran),
`wall_s`, `written_mb` (blocks of the files under `target/` written since the run began) and
`private_mb` (the copy's `target/` by `private-size.py`, after). Stops when `df` shows under
20 GB free. Setting A is today's tasks.env (`CARGO_INCREMENTAL=0`), B leaves incremental on.
"""
import argparse
import json
import os
import resource
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = ".work/check-first/results.jsonl"
MIN_FREE_GB = 20
# ^ One function of each crate: a line is added at the top of its body, then taken back.
EDITS = {
    "wsx-core": ("crates/wsx-core/src/task/profile.rs", "pub fn builtin() -> BTreeMap<String, Profile> {", "wsx-core"),
    "wsx": ("crates/wsx/src/task/claude.rs", "fn steps_note(record: &TaskRecord) -> String {", "wsx"),
}
COMMANDS = {
    "quick": "cargo check --workspace --all-targets --locked",
    # ^ Builds the touched package's tests; a run of them costs the same with either setting.
    "scoped": "cargo nextest run --locked -p {pkg} --no-run",
    "full": "cargo build -p wsx -p wsx-daemon && cargo nextest run --workspace --locked --no-run",
}
SETTINGS = {"A": {"CARGO_INCREMENTAL": "0"}, "B": {}}


def free_gb():
    return int(subprocess.check_output(["df", "-g", "/"], text=True).splitlines()[1].split()[3])


def written_mb(since):
    seen, total = set(), 0
    for root, _, names in os.walk("target"):
        for name in names:
            try:
                stat = os.lstat(os.path.join(root, name))
            except OSError:
                continue
            if stat.st_mtime >= since and stat.st_ino not in seen:
                seen.add(stat.st_ino)
                total += stat.st_blocks * 512
    return round(total / 1048576)


def private_mb():
    out = subprocess.check_output([sys.executable, "-I", os.path.join(HERE, "..", "parallel-copies", "private-size.py"), "target"], text=True)
    return json.loads(out)["private_mb"]


def run(command, setting):
    if free_gb() < MIN_FREE_GB:
        sys.exit("under %d GB free: stopped" % MIN_FREE_GB)
    env = {k: v for k, v in os.environ.items() if k != "CARGO_INCREMENTAL"}
    env.update(SETTINGS[setting])
    before, start = resource.getrusage(resource.RUSAGE_CHILDREN), time.time()
    done = subprocess.run(command, shell=True, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
    return done.returncode, cpu, time.time() - start, start, done.stderr[-300:]


def cell(name, edit, setting):
    path, anchor, pkg = EDITS[edit]
    command = COMMANDS[name].format(pkg=pkg)
    run(command, setting)
    text = open(path).read()
    assert anchor in text, anchor
    open(path, "w").write(text.replace(anchor, anchor + "\n    std::hint::black_box(0);", 1))
    try:
        code, cpu, wall, start, tail = run(command, setting)
    finally:
        subprocess.run(["git", "checkout", "--", path], check=True)
    row = {"setting": setting, "command": name, "edit": edit, "ok": code == 0, "cpu_s": round(cpu, 1),
           "wall_s": round(wall, 1), "written_mb": written_mb(start), "private_mb": private_mb()}
    if code:
        row["stderr"] = tail
    with open(OUT, "a") as out:
        out.write(json.dumps(row) + "\n")
    print(json.dumps(row), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--only", choices=COMMANDS)
    parser.add_argument("--edit", choices=EDITS)
    parser.add_argument("--setting", choices=SETTINGS)
    args = parser.parse_args()
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    for setting in [args.setting] if args.setting else ["A", "B"]:
        for name in [args.only] if args.only else COMMANDS:
            if setting == "B" and name != "quick" and not args.only:
                continue
            for edit in [args.edit] if args.edit else EDITS:
                cell(name, edit, setting)
