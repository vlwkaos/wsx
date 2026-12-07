#!/usr/bin/env python3
"""The replay of docs/design/task-asks/README.md "How it is checked": the rows `chat_rows` draws for the last
14 days of the `wsx` chat (crates/wsx-core/examples/chat_threads.rs), counted by what the owner sees in the main chat.

    cargo run -q -p wsx-core --example chat_threads -- ~/.local/state/wsx/tasks/chats/wsx <since> <until> > rows.json
    python3 -I docs/design/task-asks/replay.py rows.json [rows-before.json]
Counts only; no text is printed.
"""
import collections
import json
import os
import sys


def main_rows(rows):
    """The main chat: a row in no thread, or whose root is not drawn (wsx-core `thread::in_main`)."""
    keys = {row["key"] for row in rows}
    return [row for row in rows if not row.get("thread") or row["thread"] not in keys]


def raw_log(folder):
    """The window's raw entries by id: a reply's `to` and `asks`."""
    import glob, os
    paths = sorted(glob.glob(os.path.join(folder, "log.*.jsonl")), key=lambda p: int(p.split(".")[-2])) + [os.path.join(folder, "log.jsonl")]
    by = {}
    for path in paths:
        for line in open(path, errors="replace"):
            try:
                entry = json.loads(line)
            except ValueError:
                continue
            if entry.get("id") is not None:
                by[entry["id"]] = entry
    return by


def count(path, raw):
    rows = json.load(open(path))
    # A To check item is drawn by the client as a root of its own, so its thread is shown, not main.
    keys = {row["key"] for row in rows} | {row["thread"] for row in rows if (row.get("thread") or "").startswith("check-")}
    main = [row for row in rows if not row.get("thread") or row["thread"] not in keys]
    kinds = collections.Counter(("post" if row.get("post") else row["kind"]) for row in main)
    thread_of = {row["id"]: row.get("thread") for row in rows if row.get("author") == "owner" and row.get("id") is not None}
    # A lead reply of the main chat that answers an owner message sitting in a thread. A split reply (one id,
    # several rows) answers, in each row, the message that row quotes.
    parts = collections.Counter(row["id"] for row in rows if row.get("author") == "manager" and row.get("id") is not None)
    def answers(row):
        return [row["quoted_id"]] if parts[row["id"]] > 1 else raw[row["id"]].get("to", [])
    stray = [row for row in main if row.get("author") == "manager" and row.get("id") in raw and raw[row["id"]].get("kind") == "reply"
             and any(thread_of.get(to) for to in answers(row))]
    # An owner answer to an ask while the asking thread's root was more than 15 main rows above the end.
    index = {row["key"]: i for i, row in enumerate(main)}
    far = 0
    for row in rows:
        root = row.get("thread")
        if row.get("author") != "owner" or root not in index:
            continue
        thread = [r for r in rows if r.get("thread") == root]
        before = [r for r in thread if r["unix_ms"] < row["unix_ms"]]
        if before and raw.get(before[-1].get("id"), {}).get("asks") and len(main) - index[root] > 15:
            far += 1
    return {"rows": len(rows), "main rows": len(main), "by kind in main": dict(kinds), "threads": len({r["thread"] for r in rows if r.get("thread")}),
            "lead replies in main that answer a thread message": len(stray), "answers to an ask whose root is over 15 rows up": far,
            "thread roots with a state": dict(collections.Counter(r["thread_state"] for r in rows if r.get("thread_state")))}


if __name__ == "__main__":
    raw = raw_log(os.path.expanduser("~/.local/state/wsx/tasks/chats/wsx"))
    for path in sys.argv[1:]:
        print(path, json.dumps(count(path, raw)))
