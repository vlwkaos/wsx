#!/usr/bin/env python3
"""Model-free stand-in for `opencode run --format json`, used by the adapter tests.

Answers `opencode --standalone auth export opencode` with a test token and records each run's
arguments, environment and prompt to `$TMPDIR/fake-opencode.trace`. A lead prompt gets a JSON
lead plan; any other prompt gets a fenced `wsx-result` worker result.
"""
import json
import os
import sys

ARGS = sys.argv[1:]
TRACE = os.path.join(os.environ.get("TMPDIR", "/tmp"), "fake-opencode.trace")


def log(row):
    with open(TRACE, "a", encoding="utf-8") as out:
        out.write(json.dumps(row) + "\n")


if ARGS == ["--standalone", "auth", "export", "opencode"]:
    print(json.dumps([{
        "integrationID": "opencode",
        "active": True,
        "value": {"type": "oauth", "access": "wsx-test-opencode-token", "refresh": "r"},
    }]))
    sys.exit(0)

prompt = sys.stdin.read()
log({
    "args": ARGS,
    "cwd": os.getcwd(),
    "message": prompt,
    "env": {
        name: os.environ.get(name)
        for name in [
            "OPENCODE_API_KEY",
            "OPENCODE_DB",
            "OPENCODE_CONFIG_CONTENT",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "XDG_CACHE_HOME",
        ]
    },
})
session = ARGS[ARGS.index("--session") + 1] if "--session" in ARGS else "ses_fake000000000000000000001"
if "project Lead" in os.environ.get("OPENCODE_CONFIG_CONTENT", ""):
    answer = json.dumps({"answer": "Lead reply from opencode.", "actions": []})
else:
    answer = "```wsx-result\n" + json.dumps({
        "title": "Fake opencode change",
        "summary": "did: fake opencode worker",
        "checks": [],
        "evidence": [],
        "knowledge": [],
        "handoff": {"goal": "done"},
    }) + "\n```"


def emit(kind, part):
    print(json.dumps({"type": kind, "timestamp": 1793794200000, "sessionID": session, "part": part}))


emit("step_start", {"id": "prt_1", "sessionID": session, "messageID": "msg_1", "type": "step-start"})
emit("text", {"id": "prt_2", "sessionID": session, "messageID": "msg_1", "type": "text", "text": answer})
emit("step_finish", {
    "id": "prt_3", "sessionID": session, "messageID": "msg_1", "type": "step-finish",
    "reason": "stop", "cost": 0,
    "tokens": {"input": 100, "output": 10, "reasoning": 0, "cache": {"read": 20, "write": 0}},
})
