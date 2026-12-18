#!/usr/bin/env python3
"""Product lines by kind, per area or per group of files. ref: docs/design/lean-structure.md

    python3 -B docs/design/lean-structure/kinds.py [groups file]

Counts the same lines as `loc-cut/lines.py` (its files, its areas, its test ranges) and says what
each product line is: a statement, a comment, blank, brackets only (a line rustfmt gives to `}` or
`);`), an attribute or an import. With a groups file (`name = regex of paths`, one a line, as
`features.txt`) it prints one row per group in place of the areas: what a feature costs.
Python 3.9, standard library only. Read only.
"""
import collections
import pathlib
import re
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / "loc-cut"))
import common  # noqa: E402

KINDS = ("statement", "comment", "blank", "brackets", "attribute", "import")
BRACKETS = re.compile(r"[\]\[(){};, ]+")


def kind(line):
    line = line.strip()
    if not line:
        return "blank"
    if line.startswith(("//", "/*", "*")):
        return "comment"
    if line.startswith(("#[", "#![")):
        return "attribute"
    if line.startswith(("use ", "pub use ", "import ")):
        return "import"
    return "brackets" if BRACKETS.fullmatch(line) else "statement"


groups = None
if len(sys.argv) > 1:
    rows = (row.split("=", 1) for row in common.read(sys.argv[1]).splitlines() if "=" in row)
    groups = [(name.strip(), re.compile(pattern.strip())) for name, pattern in rows]
counts = collections.defaultdict(collections.Counter)
for path in common.files((".rs", ".js", ".mjs", ".css", ".html")):
    names = [common.area(path)] if groups is None else [n for n, p in groups if p.search(path)]
    if not names:
        continue
    text = common.read(path)
    ranges = common.test_ranges(path, text, common.tokens(text) if path.endswith(".rs") else ())
    for number, line in enumerate(text.split("\n")[: text.count("\n")], 1):
        what = "test" if common.in_test(ranges, number) else kind(line)
        for name in names:
            counts[name][what] += 1
total = collections.Counter()
for row in counts.values():
    total.update(row)
order = sorted(counts, key=lambda name: -sum(counts[name].values()))
if groups is not None:
    order = [name for name, _ in groups if name in counts]
print("| | Product | Test | " + " | ".join(KINDS) + " |\n|---|---:|---:|" + "---:|" * len(KINDS))
for name, row in [(name, counts[name]) for name in order] + [("**all**", total)] * (groups is None):
    product = sum(row[k] for k in KINDS)
    print(f"| {name} | {product} | {row['test']} | " + " | ".join(str(row[k]) for k in KINDS) + " |")
