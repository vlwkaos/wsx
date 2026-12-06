"""Writes the chat log the captures of the built threads read (capture-built.mjs): a reply that
opens a thread, an ask the owner answers with no quote, a second ask in that thread (open, so the
main chat shows it last) and task lines that fold into their task row.
    python3 -I docs/design/task-threads/stage-built.py <chat folder>"""
import json
import os
import sys
import time

now = int(time.time() * 1000)
EVENTS = {"from": "events"}
OWNER = {"from": "owner"}
ENTRIES = [
    dict(kind="message", id=1, **OWNER, text="What runs now?"),
    dict(kind="reply", id=2, to=[1], text="Two tasks run: #3 fixes the login redirect and #4 writes the fees CSV."),
    dict(kind="message", id=3, **EVENTS, text="#3 started", short=[{"task": 3, "text": "#3 started", "state": "working"}]),
    dict(kind="message", id=4, **OWNER, quote=2,
         text="> Two tasks run: #3 fixes the login redirect and #4 writes the fees CSV.\n\nDoes #4 add the totals row?"),
    dict(kind="reply", id=5, to=[4], text="Yes: one totals row per currency, under the fee lines."),
    dict(kind="message", id=6, **EVENTS, text="#4 ready", short=[{"task": 4, "text": "#4 ready", "state": "ready"}]),
    dict(kind="reply", id=7, to=[6], asks=True, text="#4 is ready with its checks green. Land it now, or wait for the review?"),
    dict(kind="message", id=8, **OWNER, text="Wait for the review."),
    dict(kind="reply", id=9, to=[8], text="Waiting: the review runs now."),
    dict(kind="message", id=10, **OWNER, text="What did the morning digest say about disk?"),
    dict(kind="reply", id=11, to=[10], text="Disk is at 61 %; nothing to clean yet."),
    dict(kind="message", id=12, **EVENTS, text="#3 landed", short=[{"task": 3, "text": "#3 landed", "state": "landed"}]),
    dict(kind="reply", id=13, to=[12], quiet=True, text="Noted: #3 landed and is live."),
    dict(kind="reply", id=14, to=[8], asks=True,
         text="The review found one thing: the totals row rounds each line first. Fix it in #4 before the land?"),
]

with open(os.path.join(sys.argv[1], "log.jsonl"), "w") as file:
    for n, entry in enumerate(ENTRIES):
        file.write(json.dumps({"unix_ms": now - (40 - 3 * n) * 60_000, **entry}) + "\n")
