"""Writes the chat log the captures of the built chat read (capture-built.mjs): a reply that opens a
thread, one lead reply that answers a message in the chat and one in that thread (split into two rows),
an ask the owner answers with no quote and the lead's new ask in that thread (it moves no row), an owner
message the lead has not answered, a reminder that updates its task's row and housekeeping lines that
fold into one.
    python3 -I docs/design/task-asks/stage-built.py <chat folder>"""
import json
import os
import sys
import time

now = int(time.time() * 1000)
EVENTS = {"from": "events"}
OWNER = {"from": "owner"}
ENTRIES = [
    dict(kind="message", id=1, **OWNER, text="What is left on the settings work?"),
    dict(kind="reply", id=2, to=[1], text="Two tasks run: #3 builds the settings page and #4 writes the export."),
    dict(kind="message", id=3, **OWNER, quote=2,
         text="> Two tasks run: #3 builds the settings page and #4 writes the export.\n\nWhere does the export save?"),
    dict(kind="message", id=4, **EVENTS, text="#4 started", short=[{"task": 4, "text": "#4 started", "state": "working"}]),
    dict(kind="message", id=5, **OWNER, text="Did the settings build pass?"),
    # ^ One turn answers 3 (in the thread) and 5 (in the chat): each part lands where its message is.
    dict(kind="reply", id=6, to=[3, 5], quote=3,
         text="> Where does the export save?\n\nIn the project's exports folder, one file per run.\n\n"
              "> Did the settings build pass?\n\nYes: all 4 checks passed on #3."),
    dict(kind="message", id=7, **OWNER, text="What did the morning digest say about disk?"),
    dict(kind="reply", id=8, to=[7], text="Disk is at 61 %; nothing to clean yet."),
    dict(kind="message", id=9, **OWNER, quote=8, text="> Disk is at 61 %; nothing to clean yet.\n\nAnd the build folders?"),
    dict(kind="message", id=10, **EVENTS, text="#3 ready", short=[{"task": 3, "text": "#3 ready", "state": "ready"}]),
    dict(kind="reply", id=11, to=[10], asks=True, text="#3 is ready with its checks green. Land it now, or wait for the review?"),
    dict(kind="message", id=12, **OWNER, text="Wait for the review."),
    dict(kind="reply", id=13, to=[12], asks=True,
         text="The review found one thing: the export rounds each line first. Fix it in #4 before the land?"),
    dict(kind="message", id=14, **EVENTS, text="#4 waiting", short=[{"task": 4, "text": "#4 waiting", "state": "waiting"}]),
    dict(kind="reply", id=15, to=[14], post=True, text="wsx #4 waits on you for 4 h 0 min: the export format"),
    dict(kind="message", id=16, **EVENTS, text="#4 waiting", short=[{"task": 4, "text": "#4 waiting", "state": "waiting"}]),
    dict(kind="reply", id=17, to=[16], post=True, text="wsx #4 waits on you for 8 h 0 min: the export format"),
    dict(kind="message", id=18, **EVENTS, text="pruned: removed .work/a.log in /tmp/t3"),
    dict(kind="message", id=19, **EVENTS, text="pruned: removed .work/b.log in /tmp/t3"),
    dict(kind="message", id=20, **EVENTS, text="pruned: removed .work/c.log in /tmp/t4"),
]

with open(os.path.join(sys.argv[1], "log.jsonl"), "w") as file:
    for n, entry in enumerate(ENTRIES):
        file.write(json.dumps({"unix_ms": now - (50 - 2 * n) * 60_000, **entry}) + "\n")
