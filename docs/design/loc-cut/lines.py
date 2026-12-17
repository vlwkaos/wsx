#!/usr/bin/env python3
"""Lines of wsx's own code per area, product and test apart. ref: docs/design/loc-cut.md

    python3 -B docs/design/loc-cut/lines.py [--json]

Counts `wc -l` lines of the tracked Rust and JS under crates/ and tools/, without vendored and
generated files (common.SKIP). Test lines are a test file, or a file's lines from its
`#[cfg(test)] mod` on. Run it before and after a cut: the difference is the cut.
"""
import collections
import json
import sys

import common

rows = collections.defaultdict(lambda: [0, 0])
for path in common.files((".rs", ".js", ".mjs", ".css", ".html")):
    text = common.read(path)
    total = text.count("\n")
    test = max(0, total - common.test_from(path, text) + 1)
    row = rows[common.area(path)]
    row[0] += total - test
    row[1] += test
product = sum(r[0] for r in rows.values())
tests = sum(r[1] for r in rows.values())
if "--json" in sys.argv:
    print(json.dumps({"product": product, "test": tests, "areas": rows}))
else:
    print("| Area | Product | Test |\n|---|---:|---:|")
    for name, (own, test) in sorted(rows.items(), key=lambda r: -sum(r[1])):
        print(f"| {name} | {own} | {test} |")
    print(f"| **total** | **{product}** | **{tests}** |")
