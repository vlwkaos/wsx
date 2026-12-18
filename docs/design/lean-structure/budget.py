#!/usr/bin/env python3
"""The lines ceiling of each area: the check that keeps wsx from growing back.
ref: docs/design/lean-structure.md "Keeping it from growing back"

    python3 -B docs/design/lean-structure/budget.py [--set]

`budget.json` holds, for each area of `loc-cut/lines.py`, its product and its test lines rounded up
to the next STEP. The check passes when the file says what the tree says, so a change that takes
an area over its ceiling fails until it cuts or raises the number (`--set`), and the raised number
is a line of the change's diff. A cut that frees a whole STEP fails too until `--set` lowers the
ceiling, so the room a cut makes is not filled again unseen.
Python 3.9, standard library only. `--set` writes `budget.json`; nothing else is written.
"""
import json
import pathlib
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
FILE = HERE / "budget.json"
STEP = 250
# ^ Room for a fix or a test without touching the file: two tasks that both change one number
# conflict on its line, and with no room every task would change one.

lines = json.loads(
    subprocess.check_output(
        [sys.executable, "-B", str(HERE.parent / "loc-cut" / "lines.py"), "--json"],
        cwd=HERE.parents[2],
        text=True,
    )
)["areas"]
now = {name: [-(-count // STEP) * STEP for count in pair] for name, pair in sorted(lines.items())}
if "--set" in sys.argv:
    old = json.loads(FILE.read_text()) if FILE.exists() else {}
    rows = [f"  {json.dumps(name)}: {json.dumps(pair)}" for name, pair in now.items()]
    FILE.write_text("{\n" + ",\n".join(rows) + "\n}\n")
    for name, pair in now.items():
        if old.get(name) != pair:
            print(f"{name}: {old.get(name)} -> {pair}")
    sys.exit(0)
kept = json.loads(FILE.read_text())
wrong = []
for name in sorted(set(now) | set(kept)):
    for which, count, ceiling, was in zip(
        ("product", "test"), lines.get(name, (0, 0)), now.get(name, (0, 0)), kept.get(name, (0, 0))
    ):
        if ceiling > was:
            wrong.append(f"over: {name} has {count} {which} lines, its ceiling is {was}")
        elif ceiling < was:
            wrong.append(f"under: {name} has {count} {which} lines, its ceiling is still {was}")
if wrong:
    print("\n".join(wrong))
    print(
        "An area over its ceiling: cut what the change made unneeded, or raise the ceiling and say\n"
        "in the result why the area grows. An area under it: lower the ceiling, so the cut is kept.\n"
        "Both: python3 -B docs/design/lean-structure/budget.py --set (then commit budget.json)."
    )
    sys.exit(1)
print(f"every area is within {STEP} lines under its ceiling")
