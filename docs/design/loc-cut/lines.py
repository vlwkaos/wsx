#!/usr/bin/env python3
"""Lines of wsx's own code per area, product and test apart. ref: docs/design/loc-cut.md

    python3 -B docs/design/loc-cut/lines.py [--json]

Counts `wc -l` lines of the tracked Rust and JS under crates/ and tools/, without vendored and
generated files (common.SKIP), and of the web client's CSS and HTML, which the other scripts do not
read. Test lines are a test file, or a file's `#[cfg(test)] mod` blocks. Run it before and after a cut: the difference is the cut.
"""
import collections
import json
import sys

import common

rows = collections.defaultdict(lambda: [0, 0])
for path in common.files((".rs", ".js", ".mjs", ".css", ".html")):
    text = common.read(path)
    total = text.count("\n")
    ranges = common.test_ranges(path, text, common.tokens(text) if path.endswith(".rs") else ())
    test = sum(min(last, total) - first + 1 for first, last in ranges)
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
