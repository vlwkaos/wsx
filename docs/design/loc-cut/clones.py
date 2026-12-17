#!/usr/bin/env python3
"""Copies in wsx's code: a token-window hash over Rust and JS. ref: docs/design/loc-cut.md

    python3 -B docs/design/loc-cut/clones.py [--fold] [--window N] [--top N] [--product]

Every run of `--window` tokens (default 60; comments dropped) is hashed; a hash seen at two places
is a copy; a place that overlaps the same hash's earlier place in its file is not. `--fold` first turns every name, string and number into one mark, so copies with other
names are found too (default window then 100, since short folded runs are noise).
`--product` leaves test code out.

Prints, as markdown:
- per area, `dup` (lines inside any copy) and `extra` (lines of every copy after the first: what
  one shared owner would remove at most);
- the largest pairs, `lines  a:from-to  b:from-to`, merged along the diagonal, so one copied
  function is one row. A run of windows seen at more than 8 places is boilerplate and is counted
  in `dup`/`extra` but not paired.
- with `--files N`, the N files with the most `extra` lines, each with its `extra` line ranges
  of 5 lines or more (where to read).
"""
import collections
import sys

import common

MOD = (1 << 61) - 1
BASE = 1_000_003
MANY = 8


def arg(name, default):
    return int(sys.argv[sys.argv.index(name) + 1]) if name in sys.argv else default


FOLD = "--fold" in sys.argv
WINDOW = arg("--window", 100 if FOLD else 60)
TOP = arg("--top", 40)
PRODUCT = "--product" in sys.argv

ids, per, test_lines = {}, {}, {}
for path in common.files():
    text = common.read(path)
    toks = common.tokens(text, FOLD)
    test_lines[path] = common.test_ranges(path, text, toks)
    if PRODUCT:
        toks = [t for t in toks if not common.in_test(test_lines[path], t[1])]
    per[path] = ([ids.setdefault(word, len(ids) + 1) for word, _ in toks], [line for _, line in toks])

seen = collections.defaultdict(list)
top = pow(BASE, WINDOW - 1, MOD)
for path, (words, _) in per.items():
    value = 0
    for at, word in enumerate(words):
        if at >= WINDOW:
            value = (value - words[at - WINDOW] * top) % MOD
        value = (value * BASE + word) % MOD
        if at >= WINDOW - 1:
            seen[value].append((path, at - WINDOW + 1))

dup, extra = collections.defaultdict(set), collections.defaultdict(set)
diagonals = collections.defaultdict(list)
for found in seen.values():
    places, last = [], {}
    for path, at in found:
        # A list of rows of one shape equals itself one row on: that overlap is not a copy.
        if at - last.get(path, -WINDOW) >= WINDOW:
            last[path] = at
            places.append((path, at))
    if len(places) < 2:
        continue
    for nth, (path, at) in enumerate(places):
        lines = per[path][1]
        span = range(lines[at], lines[at + WINDOW - 1] + 1)
        dup[path].update(span)
        if nth:
            extra[path].update(span)
    if len(places) <= MANY:
        for i, (a, at_a) in enumerate(places):
            for b, at_b in places[i + 1:]:
                diagonals[(a, b, at_b - at_a)].append(at_a)

pairs = []
for (a, b, shift), starts in diagonals.items():
    starts.sort()
    first = last = starts[0]
    for at in starts[1:] + [None]:
        if at is not None and at - last <= WINDOW:
            last = at
            continue
        la, lb = per[a][1], per[b][1]
        end = last + WINDOW - 1
        size = min(la[end] - la[first], lb[end + shift] - lb[first + shift]) + 1
        pairs.append((size, f"{a}:{la[first]}-{la[end]}", f"{b}:{lb[first + shift]}-{lb[end + shift]}"))
        first = last = at
pairs.sort(reverse=True)


table = collections.defaultdict(lambda: [0, 0, 0, 0])
for kind, found in ((0, dup), (1, extra)):
    for path, lines in found.items():
        tests = sum(1 for line in lines if common.in_test(test_lines[path], line))
        row = table[common.area(path)]
        row[kind] += len(lines) - tests
        row[kind + 2] += tests
print(f"window {WINDOW} tokens, fold {FOLD}, files {len(per)}, tokens {sum(len(w) for w, _ in per.values())}\n")
print("| Area | dup product | extra product | dup test | extra test |\n|---|---:|---:|---:|---:|")
for name, row in sorted(table.items(), key=lambda r: -r[1][1] - r[1][3]):
    print(f"| {name} | {row[0]} | {row[1]} | {row[2]} | {row[3]} |")
total = [sum(r[i] for r in table.values()) for i in range(4)]
print(f"| **total** | **{total[0]}** | **{total[1]}** | **{total[2]}** | **{total[3]}** |\n")
if "--files" in sys.argv:
    print("| extra | dup | of | File |\n|---:|---:|---:|---|")
    for path in sorted(extra, key=lambda p: -len(extra[p]))[:arg("--files", 20)]:
        runs, lines = [], sorted(extra[path])
        for line in lines:
            if runs and line - runs[-1][1] <= 1:
                runs[-1][1] = line
            else:
                runs.append([line, line])
        where = " ".join(f"{a}-{b}" for a, b in runs if b - a >= 4)
        print(f"| {len(extra[path])} | {len(dup[path])} | {per[path][1][-1]} | `{path}` {where} |")
    print()
print("| Lines | A | B |\n|---:|---|---|")
for size, a, b in pairs[:TOP]:
    print(f"| {size} | `{a}` | `{b}` |")
