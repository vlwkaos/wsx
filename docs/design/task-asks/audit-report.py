"""What a landed task's stored result says, over the tasks that landed in the last 14 days.
Run: python3 -I docs/design/task-asks/audit-report.py  (reads ~/.local/state/wsx/tasks/<project>/<n>/{log.jsonl,result.json})
A proxy, not hand-read: a summary "reports a step" when its first line opens with I/We or "Assuming", or
names, in its first 70 characters, a review, a rebase, a check run, a pass or a commit; "last step" counts a task with 3+ results (plan, build, review...)."""
import json, os, re, sys, time

root = os.path.expanduser("~/.local/state/wsx/tasks/wsx-8cbe3f08")
since = (time.time() - 14 * 86400) * 1000
STEP = re.compile(r"^(I |We |I'|Assuming)|review|rebase|check-run|checks? \d|passed|committed|ready to land", re.I)
rows = []
for name in sorted(os.listdir(root)):
    log = os.path.join(root, name, "log.jsonl")
    if not name.isdigit() or not os.path.exists(log):
        continue
    entries = [json.loads(line) for line in open(log) if line.strip()]
    landed = [e for e in entries if e.get("kind") == "landed"]
    if not landed or landed[-1]["unix_ms"] < since:
        continue
    results = [e for e in entries if e.get("kind") == "result"]
    last = results[-1] if results else None
    first = (last["summary"].strip().splitlines() or [""])[0] if last else ""
    rows.append((int(name), len(results), bool(STEP.search(first[:70])), first[:90]))

n = len(rows)
print(f"landed in 14 days: {n}")
print(f"landing result came after 2+ earlier results (the shown summary is the last step's): {sum(1 for r in rows if r[1] >= 3)} of {n}")
print(f"first line of the shown summary reports a step, not what the task changed: {sum(1 for r in rows if r[2])} of {n}")
if "-v" in sys.argv:
    for r in rows:
        print(r)
