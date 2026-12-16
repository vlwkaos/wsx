#!/usr/bin/env python3
"""Measure what a copy-on-write clone of a checkout costs. ref: docs/design/parallel-copies.md

    measure-apfs.py <work-dir> clone <main-checkout> <name> [--no-target] [--keep-incremental] [--preserve]
    measure-apfs.py <work-dir> run <name> <label> -- <command...>
    measure-apfs.py <work-dir> remove <name>

`clone` makes `<work-dir>/<name>` the way `copy::fill` does (crates/wsx-core/src/task/copy.rs):
`cp -c -R` of every top-level entry but `.git` and `.work`, `target/<profile>/incremental` left
out, then `git reset`. Its git folder is its own `git clone --shared`, so the main checkout's
is not written. `run` times a command in it. Every step appends one JSON line to
`<work-dir>/results.jsonl`.

Disk is read two ways, because other builds on the machine move `df` meanwhile:
- `df_mb`: free space before minus after, the whole volume's truth, noisy.
- `new_mb`: bytes of files the step wrote (a new inode, so no block is shared), exact.
"""
import json
import os
import resource
import subprocess
import sys
import time


def free_kb(path):
    stat = os.statvfs(path)
    return stat.f_bavail * stat.f_frsize // 1024


def written_since(folder, since):
    """Bytes and count of the files under `folder` changed after `since`, each inode once."""
    seen, total = set(), 0
    for root, _, files in os.walk(folder):
        for name in files:
            try:
                stat = os.lstat(os.path.join(root, name))
            except OSError:
                continue
            if stat.st_mtime >= since and stat.st_ino not in seen:
                seen.add(stat.st_ino)
                total += stat.st_blocks * 512
    return total, len(seen)


def timed(command, cwd, env=None, log=None):
    """Run `command`: wall seconds, CPU seconds of it and its children, exit code."""
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.time()
    out = open(log, "wb") if log else subprocess.DEVNULL
    code = subprocess.call(command, cwd=cwd, env=env, stdout=out, stderr=subprocess.STDOUT)
    wall = time.time() - start
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = (after.ru_utime - before.ru_utime) + (after.ru_stime - before.ru_stime)
    return round(wall, 1), round(cpu, 1), code


def record(work, row):
    row["at"] = time.strftime("%Y-%m-%d %H:%M:%S")
    with open(os.path.join(work, "results.jsonl"), "a") as out:
        out.write(json.dumps(row) + "\n")
    print(json.dumps(row))


def entries(folder, skip):
    return sorted(os.path.join(folder, name) for name in os.listdir(folder) if name not in skip)


def cp_clone(sources, destination, preserve):
    """`cp -c -R` as wsx does; with `--preserve` also `-p`, which keeps each folder's mtime."""
    os.makedirs(destination, exist_ok=True)
    if sources:
        flags = ["-c", "-R", "-p"] if preserve else ["-c", "-R"]
        subprocess.check_call(["cp", *flags, *sources, destination])


def clone(work, main, name, flags):
    preserve = "--preserve" in flags
    copy = os.path.join(work, name)
    before, start = free_kb(work), time.time()
    subprocess.check_call(["git", "clone", "--shared", "--no-checkout", "--quiet", main, copy])
    head = subprocess.check_output(["git", "-C", main, "rev-parse", "HEAD"], text=True).strip()
    target = os.path.join(main, "target")
    cp_clone(entries(main, {".git", ".work", "target"}), copy, preserve)
    if "--no-target" not in flags and os.path.isdir(target):
        plain = []
        for entry in entries(target, set()):
            incremental = os.path.isdir(os.path.join(entry, "incremental"))
            if incremental and "--keep-incremental" not in flags:
                inside = entries(entry, {"incremental"})
                cp_clone(inside, os.path.join(copy, "target", os.path.basename(entry)), preserve)
            else:
                plain.append(entry)
        cp_clone(plain, os.path.join(copy, "target"), preserve)
    for args in (["reset", "--quiet", head], ["reset", "--hard", "--quiet", head], ["clean", "-fdq"]):
        subprocess.check_call(["git", "-C", copy, *args])
    seconds = round(time.time() - start, 1)
    files = sum(len(names) for _, _, names in os.walk(copy))
    record(work, {"step": "clone", "name": name, "flags": flags, "seconds": seconds,
                  "files": files, "df_mb": round((before - free_kb(work)) / 1024)})


def run(work, name, label, command):
    copy = os.path.join(work, name)
    log = os.path.join(work, f"{name}.{label}.log")
    before, start = free_kb(work), time.time()
    wall, cpu, code = timed(command, copy, log=log)
    df_mb = round((before - free_kb(work)) / 1024)
    new_bytes, new_files = written_since(copy, start - 1)
    text = open(log, errors="replace").read()
    record(work, {"step": "run", "name": name, "label": label, "command": " ".join(command),
                  "exit": code, "wall_s": wall, "cpu_s": cpu, "df_mb": df_mb,
                  "new_mb": round(new_bytes / 1048576), "new_files": new_files,
                  "compiled": text.count("Compiling "), "log": log})


def remove(work, name):
    copy = os.path.join(work, name)
    before = free_kb(work)
    subprocess.call(["rm", "-rf", copy])
    record(work, {"step": "remove", "name": name, "freed_df_mb": round((free_kb(work) - before) / 1024)})


def main():
    work, step = os.path.abspath(sys.argv[1]), sys.argv[2]
    os.makedirs(work, exist_ok=True)
    if step == "clone":
        clone(work, os.path.abspath(sys.argv[3]), sys.argv[4], sys.argv[5:])
    elif step == "run":
        run(work, sys.argv[3], sys.argv[4], sys.argv[sys.argv.index("--") + 1:])
    elif step == "remove":
        remove(work, sys.argv[3])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
