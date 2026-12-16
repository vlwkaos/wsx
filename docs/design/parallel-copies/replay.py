#!/usr/bin/env python3
"""Replay the landed tasks of the last days three ways. ref: docs/design/parallel-copies.md

    replay.py <task-store>/<project-id> <main-checkout> <work-dir> [--days 14] [--jj <jj binary>]

Reads each task's `task.json` and `log.jsonl` (read only) and the commits its revisions keep
(`refs/wsx/task/<n>/r<k>`). All git writes go to `<work-dir>/replay.git`, a `--shared` bare
clone, and the jj store to `<work-dir>/replay-jj`: the main checkout's git folder is not written.

- today: what the logs say happened (waits `after --because files`, "rebase now" notices,
  `conflict` events at land).
- git: no file waits. Each task's landed change is put back on the commit the task was created
  on (`git merge-tree`, in memory): a conflict means the change meets what landed while the task
  was open, so without the wait one side would have had to resolve it at its rebase.
- jj: the same move by `jj duplicate --onto`, which records a conflict in the commit.

Prints a summary and writes `<work-dir>/replay.json` (per task) for the report.
"""
import json
import os
import statistics
import subprocess
import sys
import time

HOUR = 3_600_000


def run(args, cwd=None, env=None):
    done = subprocess.run(args, cwd=cwd, env=env, capture_output=True, text=True)
    return done.returncode, done.stdout.strip(), done.stderr.strip()


def load(store, days):
    """The landed tasks created in the last `days`, oldest first."""
    since = time.time() * 1000 - days * 24 * HOUR
    tasks = []
    for name in os.listdir(store):
        record, log = os.path.join(store, name, "task.json"), os.path.join(store, name, "log.jsonl")
        if not (os.path.exists(record) and os.path.exists(log)):
            continue
        try:
            task = json.load(open(record))
        except ValueError:
            continue
        if task.get("created_unix_ms", 0) < since:
            continue
        events = []
        for line in open(log, errors="replace"):
            try:
                events.append(json.loads(line))
            except ValueError:
                pass
        of = lambda kind: [event for event in events if event.get("kind") == kind]
        waits, open_waits = [], {}
        for event in events:
            if event.get("kind") == "after":
                open_waits[event.get("task")] = event
            elif event.get("kind") == "after_ended" and event.get("task") in open_waits:
                start = open_waits.pop(event["task"])
                waits.append({"on": event["task"], "because": start.get("because"),
                              "ms": event["unix_ms"] - start["unix_ms"]})
        conflict_costs = []
        for index, event in enumerate(events):
            if event.get("kind") == "conflict":
                later = [e for e in events[index:] if e.get("kind") == "revision"]
                if later:
                    conflict_costs.append(later[0]["unix_ms"] - event["unix_ms"])
        tasks.append({
            "id": task["id"], "created": task["created_unix_ms"], "state": task.get("state"),
            "base": of("created")[0]["base"] if of("created") else task.get("base"),
            "revisions": of("revision"), "landed": of("landed"), "waits": waits,
            "still_waiting": len(open_waits), "conflicts": len(of("conflict")),
            "conflict_costs": conflict_costs, "paths": set(task.get("paths") or []),
            "notices": sum("changing files this task shares" in event.get("text", "")
                           for event in of("message")),
        })
    return sorted(tasks, key=lambda task: task["id"])


def notices(tasks, end):
    """Pairs (open task, land that shares a path with it): each is one "rebase now" notice."""
    count = 0
    for task in tasks:
        for other in tasks:
            landed = end(other)
            if other is not task and task["created"] < landed < end(task) and task["paths"] & other["paths"]:
                count += 1
    return count


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    store, main_checkout, work = sys.argv[1], os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3])
    option = lambda name, default: sys.argv[sys.argv.index(name) + 1] if name in sys.argv else default
    days, jj = int(option("--days", "14")), option("--jj", None)
    os.makedirs(work, exist_ok=True)
    tasks = load(store, days)
    landed = [task for task in tasks if task["landed"] and task["revisions"]]

    # today
    waits = sorted(wait["ms"] / HOUR for task in tasks for wait in task["waits"])
    file_waits = [wait["ms"] / HOUR for task in tasks for wait in task["waits"] if wait["because"] == "files"]
    costs = sorted(cost / HOUR for task in tasks for cost in task["conflict_costs"])
    today = {
        "tasks": len(tasks), "landed": len(landed),
        "tasks_that_waited": sum(bool(task["waits"]) for task in tasks),
        "waits": len(waits), "file_waits": len(file_waits),
        "wait_hours": round(sum(waits), 1), "file_wait_hours": round(sum(file_waits), 1),
        "wait_median_h": round(statistics.median(waits), 2) if waits else 0,
        "wait_max_h": round(max(waits), 1) if waits else 0,
        "still_waiting": sum(task["still_waiting"] for task in tasks),
        "notices": sum(task["notices"] for task in tasks),
        "tasks_noticed": sum(bool(task["notices"]) for task in tasks),
        "conflicts": sum(task["conflicts"] for task in tasks),
        "tasks_with_conflict": sum(bool(task["conflicts"]) for task in tasks),
        "conflict_to_checked_median_h": round(statistics.median(costs), 2) if costs else None,
    }

    # git: the landed change back on the commit the task was created on
    repo = os.path.join(work, "replay.git")
    if not os.path.isdir(repo):
        subprocess.check_call(["git", "clone", "--shared", "--bare", "--quiet", main_checkout, repo])
    rows = []
    for task in landed:
        last = task["revisions"][-1]
        row = {"id": task["id"], "base": task["base"], "onto": last["base"], "commit": last["commit"],
               "waited_files_h": round(sum(w["ms"] for w in task["waits"] if w["because"] == "files") / HOUR, 2),
               "real_conflicts": task["conflicts"], "real_notices": task["notices"]}
        if any(run(["git", "cat-file", "-e", f"{rev}^{{commit}}"], repo)[0] for rev in (row["base"], row["onto"], row["commit"])):
            row["git"] = "missing"
        elif row["base"] == row["onto"]:
            row["git"] = "same_base"
        else:
            # ^ `.gitattributes` of the tree the task landed on: `CHANGELOG.md merge=union`.
            code, out, _ = run(["git", f"--attr-source={row['onto']}", "merge-tree", "--write-tree",
                                "--name-only", f"--merge-base={row['onto']}", row["base"], row["commit"]], repo)
            row["git"] = "clean" if code == 0 else "conflict"
            row["tree"] = out.splitlines()[0] if out else None
            if code:
                row["git_paths"] = [line for line in out.splitlines()[1:] if line and " " not in line][:20]
        rows.append(row)

    # jj: the same move, recorded
    if jj:
        env = dict(os.environ, JJ_CONFIG=os.path.join(work, "jj-config.toml"))
        with open(env["JJ_CONFIG"], "w") as config:
            config.write('[user]\nname = "replay"\nemail = "replay@localhost"\n')
        for row in rows:
            if row["git"] in ("clean", "conflict"):
                for prefix, rev in (("b", row["base"]), ("o", row["onto"]), ("t", row["commit"])):
                    run(["git", "update-ref", f"refs/heads/replay/{prefix}{row['id']}", rev], repo)
        store_jj = os.path.join(work, "replay-jj")
        if not os.path.isdir(store_jj):
            start = time.time()
            code, _, err = run([jj, "git", "init", "--git-repo", repo, store_jj], env=env)
            if code:
                sys.exit(f"jj git init: {err}")
            today["jj_init_s"] = round(time.time() - start, 1)
        else:
            run([jj, "git", "import"], store_jj, env)
        times = []
        for row in rows:
            if row["git"] not in ("clean", "conflict"):
                continue
            start = time.time()
            code, _, err = run([jj, "duplicate", f"{row['onto']}..{row['commit']}", "--onto", row["base"],
                                "--ignore-working-copy"], store_jj, env)
            times.append(time.time() - start)
            copies = [line.split()[4] for line in err.splitlines() if line.startswith("Duplicated ")]
            if code or not copies:
                row["jj"] = "error: " + err[:200]
                continue
            # ^ The last copy is the tip: a conflict an earlier commit has and a later one ends is no conflict.
            _, out, _ = run([jj, "log", "--no-graph", "--ignore-working-copy", "-r",
                             f"heads({'|'.join(copies)})", "-T", 'if(conflict, "conflict", "clean")'],
                            store_jj, env)
            row["jj"] = out or "error: no answer"
            run([jj, "abandon", "--ignore-working-copy", *copies], store_jj, env)
        today["jj_duplicate_median_s"] = round(statistics.median(times), 2) if times else None

    def count(rows, key):
        tally = {}
        for row in rows:
            tally[row.get(key, "-")] = tally.get(row.get(key, "-"), 0) + 1
        return tally

    waited = [row for row in rows if row["waited_files_h"] > 0]
    free = [row for row in rows if row["waited_files_h"] == 0]
    by_id = {task["id"]: task for task in landed}
    real_end = lambda task: task["landed"][-1]["unix_ms"]
    no_wait_end = lambda task: real_end(task) - sum(w["ms"] for w in task["waits"] if w["because"] == "files")
    summary = {
        "today": today,
        "git_waited_on_files": count(waited, "git"), "git_did_not_wait": count(free, "git"),
        "jj_waited_on_files": count(waited, "jj"), "jj_did_not_wait": count(free, "jj"),
        "git_jj_differ": [row["id"] for row in rows if "jj" in row and row["jj"] != row["git"]],
        "did_not_wait_conflict_but_none_logged": [row["id"] for row in free if row["git"] == "conflict" and not row["real_conflicts"]],
        "notice_pairs_model_today": notices(list(by_id.values()), real_end),
        "notice_pairs_model_no_file_waits": notices(list(by_id.values()), no_wait_end),
    }
    with open(os.path.join(work, "replay.json"), "w") as out:
        json.dump({"summary": summary, "tasks": rows}, out, indent=1)
    print(json.dumps(summary, indent=1))


if __name__ == "__main__":
    main()
