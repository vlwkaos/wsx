#!/usr/bin/env python3
"""Replay the landed tasks of a window as if none had waited on another task's files.

Step 0 of docs/design/optimistic-landing.md. Each task's change is its first ready
revision, merged two ways:

  as written       onto a tip carried through the real land order, on the revision's base
  started at once  moved back to the commit the task was created on, then merged onto the
                   real main just before it landed. A task that waited was built on top of
                   what it waited for, so only this one can show their conflict.

Reads the task logs and this repository. Works in a shared clone under .work/replay/,
removed with its cargo target when it ends; the report stays in .work/replay/result.md.

    python3 -I scripts/replay-landing.py [--until 2026-12-08T21:00:00+09:00]
"""
import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORK = ROOT / ".work" / "replay"
REPO = WORK / "repo"
TARGET = WORK / "target"
GATE = 0.8
IDENTITY = {
    f"GIT_{who}_{key}": value
    for who in ("AUTHOR", "COMMITTER")
    for key, value in (("NAME", "replay"), ("EMAIL", "replay@localhost"))
}


def git(*args, ok=(0,), cwd=REPO):
    done = subprocess.run(
        ["git", "-C", str(cwd), *args],
        capture_output=True,
        text=True,
        env={**os.environ, **IDENTITY},
    )
    if done.returncode not in ok:
        sys.exit(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout.strip()


def merge(base, ours, theirs):
    """The merged tree and the conflicted paths, none when the merge is clean."""
    lines = git(
        "merge-tree", "--write-tree", "--name-only", "--no-messages",
        "--merge-base", base, ours, theirs, ok=(0, 1),
    ).split("\n")
    return lines[0], sorted(set(filter(None, lines[1:])))


def commit(tree, parent):
    return git("commit-tree", tree, "-p", parent, "-m", "replay")


def changed(base, tip):
    return set(git("diff", "--name-only", "--no-renames", base, tip).splitlines())


def parks(events, landed_ms):
    """Hours parked for files, and the tasks waited on. Any later `after` ends a park."""
    since, total, blockers = None, 0, []
    for event in events + [{"kind": "after_ended", "unix_ms": landed_ms}]:
        if event["kind"] not in ("after", "after_ended"):
            continue
        if since is not None:
            total += event["unix_ms"] - since
            since = None
        if event["kind"] == "after" and event.get("because") == "files":
            since = event["unix_ms"]
            if event["task"] not in blockers:
                blockers.append(event["task"])
    return total / 3_600_000, blockers


def load(logs, since_ms, until_ms):
    """The window's landed tasks, its rebase notices, and parked tasks not landed."""
    tasks, notices, unlanded = {}, [], []
    for log in logs.glob("*/log.jsonl"):
        number, events = int(log.parent.name), []
        with log.open(errors="replace") as lines:
            for line in lines:
                try:
                    event = json.loads(line)
                except ValueError:
                    continue  # a line still being written
                if event["kind"] != "agent" and event["unix_ms"] <= until_ms:
                    events.append(event)
        notices += [
            number
            for e in events
            if e["kind"] == "message" and e["unix_ms"] >= since_ms
            and "landed on main at" in e["text"] and "git rebase" in e["text"]
        ]
        of = {kind: [e for e in events if e["kind"] == kind]
              for kind in ("created", "revision", "landed", "closed")}
        if not of["landed"]:
            waited = any(e["kind"] == "after" and e.get("because") == "files"
                         and e["unix_ms"] >= since_ms for e in events)
            if waited and not of["closed"]:
                unlanded.append(number)
            continue
        landed = of["landed"][-1]
        if landed["unix_ms"] < since_ms or not of["revision"] or not of["created"]:
            continue
        hours, blockers = parks(events, landed["unix_ms"])
        tasks[number] = {
            "created_ms": of["created"][0]["unix_ms"],
            "created": of["created"][0]["base"],
            "base": of["revision"][0]["base"],
            "first": of["revision"][0]["commit"],
            "before": of["revision"][-1]["base"],
            "landed": landed["commit"],
            "landed_ms": landed["unix_ms"],
            "hours": hours,
            "blockers": blockers,
            "tree": None,
            "build": "not built",
        }
    return tasks, notices, sorted(unlanded)


def replay(tasks, order):
    """Both replays; returns the direct commits on main the carried tip could not take."""
    tip = previous = tasks[order[0]]["before"]
    refused = []
    for number in order:
        task = tasks[number]
        # ^ Commits made on main by hand happened too: they go on the tip in their place.
        for direct in git("rev-list", "--reverse", f"{previous}..{task['before']}").split():
            tree, conflicts = merge(f"{direct}^", tip, direct)
            if conflicts:
                refused.append(direct[:12])
            tip = direct if conflicts else commit(tree, tip)
        tree, task["written"] = merge(task["base"], tip, task["first"])
        tip = task["landed"] if task["written"] else commit(tree, tip)
        previous = task["landed"]

        tree, task["once"] = merge(task["base"], task["created"], task["first"])
        if not task["once"]:
            moved = commit(tree, task["created"])
            tree, task["once"] = merge(task["created"], task["before"], moved)
            if not task["once"]:
                task["tree"] = commit(tree, task["before"])
    return refused


def cargo_build(revision, log):
    git("checkout", "--quiet", "--force", "--detach", revision)
    with log.open("w") as out:
        return subprocess.run(
            ["cargo", "build", "-p", "wsx", "-p", "wsx-daemon"],
            cwd=REPO,
            env={**os.environ, "CARGO_TARGET_DIR": str(TARGET)},
            stdout=out,
            stderr=subprocess.STDOUT,
        ).returncode == 0


def build(tasks, order, overlapping, cap):
    """Compile the clean trees, the ones where two overlapping tasks met first."""
    queue = [n for n in order if tasks[n]["tree"] and (n in overlapping or tasks[n]["blockers"])]
    queue.sort(key=lambda n: (n not in overlapping, not tasks[n]["blockers"]))
    for index, number in enumerate(queue[:cap], 1):
        task, log, started = tasks[number], WORK / f"build-{number}.log", time.time()
        if cargo_build(task["tree"], log):
            task["build"] = "passes"
            log.unlink()
        # ^ A break counts only when the commit that really landed compiles here.
        elif cargo_build(task["landed"], WORK / f"build-{number}-control.log"):
            task["build"] = "BREAKS"
        else:
            task["build"] = "control fails too"
        print(f"build {index}/{min(cap, len(queue))} #{number}: {task['build']} "
              f"({time.time() - started:.0f} s)", file=sys.stderr, flush=True)


def files(paths):
    shown = ", ".join(paths[:3])
    return f"{shown}, +{len(paths) - 3}" if len(paths) > 3 else shown


def verdict(conflicts):
    return f"conflict: {files(conflicts)}" if conflicts else "clean"


def report(window, tasks, order, pairs, notices, unlanded, refused):
    parked = [n for n in order if tasks[n]["blockers"]]
    hours = [tasks[n]["hours"] for n in parked]
    written = [n for n in order if tasks[n]["written"]]
    once = [n for n in order if tasks[n]["once"]]
    good = [n for n in parked if tasks[n]["build"] == "passes"]
    built = [n for n in order if tasks[n]["build"] != "not built"]
    breaks = [n for n in order if tasks[n]["build"] == "BREAKS"]
    unproved = [n for n in parked
                if not tasks[n]["once"] and tasks[n]["build"] not in ("passes", "BREAKS")]

    def share(count):
        return f"{count} of {len(parked)} ({count / len(parked):.0%})" if parked else "none parked"

    lines = [
        f"Window: {window}",
        "",
        "| | |",
        "|---|---|",
        f"| Tasks landed | {len(order)} |",
        f"| Of them parked for files | {len(parked)} |",
        f"| Parked hours | {sum(hours):.0f} (median {statistics.median(hours or [0]):.1f}, "
        f"max {max(hours or [0]):.1f}) |",
        f"| Rebase notices | {len(notices)}, in {len(set(notices))} tasks |",
        f"| Overlapping pairs (open at once, same files) | {len(pairs)} |",
        "",
        "| Under the replay | As written | Started at once |",
        "|---|---|---|",
        f"| Tasks that conflict (one worker turn each) | {len(written)} | {len(once)} |",
        f"| Parked tasks that conflict | {sum(n in written for n in parked)} | "
        f"{sum(n in once for n in parked)} |",
        f"| Overlapping pairs that conflict | "
        f"{sum(bool(set(tasks[b]['written']) & s) for _, b, s in pairs)} | "
        f"{sum(bool(set(tasks[b]['once']) & s) for _, b, s in pairs)} |",
        f"| Build breaks | not built | {len(breaks)} of {len(built)} built |",
        f"| Parked tasks clean (and building) | {share(sum(n not in written for n in parked))}, "
        f"not built | {share(len(good))} |",
        f"| Parked hours not waited (those tasks) | - | "
        f"{sum(tasks[n]['hours'] for n in good):.0f} of {sum(hours):.0f} |",
        "",
        f"Rule: {GATE:.0%} or more of the parked tasks clean and building goes to step 1. "
        + ("**Go.**" if parked and len(good) / len(parked) >= GATE else "**No go.**"),
    ]
    if unproved:
        lines.append(f"Clean but not proved by a build: {', '.join(f'#{n}' for n in unproved)}.")
    if unlanded:
        lines.append(f"Parked and still open, not replayed: {', '.join(f'#{n}' for n in unlanded)}.")
    if refused:
        lines.append(f"Direct commits the carried tip could not take: {', '.join(refused)}.")
    lines += [
        "",
        "| Task (parked or conflicting) | Waited on | Hours | As written | Started at once | Build |",
        "|---|---|---|---|---|---|",
    ]
    for n in [n for n in order if n in parked or n in written or n in once]:
        t = tasks[n]
        waited = ", ".join(f"#{b}" for b in t["blockers"]) or "-"
        lines.append(f"| #{n} | {waited} | {t['hours']:.1f} | {verdict(t['written'])} | "
                     f"{verdict(t['once'])} | {t['build']} |")
    lines += ["", "| Pair (landed first, then) | Shared files | Started at once |", "|---|---|---|"]
    for a, b, shared in pairs:
        lines.append(f"| #{a}, #{b} | {len(shared)} | "
                     f"{verdict(sorted(set(tasks[b]['once']) & shared))} |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--until", help="end of the window, ISO 8601 (default: now)")
    parser.add_argument("--days", type=int, default=14)
    parser.add_argument("--builds", type=int, default=15, help="most trees to compile")
    parser.add_argument("--logs", type=Path,
                        default=Path.home() / ".local/state/wsx/tasks/wsx-8cbe3f08")
    args = parser.parse_args()

    end = datetime.fromisoformat(args.until) if args.until else datetime.now()
    end = end.astimezone().replace(microsecond=0)
    until_ms = int(end.timestamp() * 1000)
    tasks, notices, unlanded = load(args.logs, until_ms - args.days * 86_400_000, until_ms)

    shutil.rmtree(WORK, ignore_errors=True)  # what a stopped run left
    WORK.mkdir(parents=True)
    try:
        source = git("rev-parse", "--path-format=absolute", "--git-common-dir", cwd=ROOT)
        git("clone", "--quiet", "--shared", "--no-checkout", source, str(REPO), cwd=ROOT)
        # ^ A clone with no checkout reads no .gitattributes, and CHANGELOG.md merges as
        # union: without this the replay conflicts where a real rebase does not.
        (REPO / ".git/info").mkdir(exist_ok=True)
        (REPO / ".git/info/attributes").write_text(git("show", "origin/main:.gitattributes") + "\n")
        # ^ A task that landed on a parent task's branch never landed on main by itself.
        main_commits = set(git("rev-list", "origin/main").split())
        order = sorted((n for n in tasks if tasks[n]["landed"] in main_commits),
                       key=lambda n: tasks[n]["landed_ms"])
        if not order:
            sys.exit("no task landed on main in the window")
        refused = replay(tasks, order)

        paths = {n: (changed(tasks[n]["before"], tasks[n]["landed"]),
                     changed(tasks[n]["base"], tasks[n]["first"])) for n in order}
        pairs = [
            (a, b, shared)
            for i, a in enumerate(order)
            for b in order[i + 1:]
            if tasks[b]["created_ms"] < tasks[a]["landed_ms"]
            and (shared := paths[a][0] & paths[b][1])
        ]
        build(tasks, order, {b for _, b, _ in pairs}, args.builds)
        text = report(f"{args.days} days to {end.isoformat()}", tasks, order, pairs,
                      notices, unlanded, refused)
        (WORK / "result.md").write_text(text)
        print(text, end="")
    finally:
        shutil.rmtree(REPO, ignore_errors=True)
        shutil.rmtree(TARGET, ignore_errors=True)


if __name__ == "__main__":
    main()
