#!/usr/bin/env python3
"""The audit of docs/design/task-asks/README.md, read-only over the wsx state.

    python3 -I docs/design/task-asks/audit.py [--days 14] [--until <unix ms>]

Prints counts and task numbers only. A "need" is a stop that asks the owner: an event line whose
full text says the task waits on the owner / asks / plan, or says "Question for the owner".
"""
import argparse, collections, glob, json, os, re

MIN = 60_000


def lines(path):
    try:
        with open(path, errors="replace") as f:
            for l in f:
                try:
                    yield json.loads(l)
                except ValueError:
                    pass
    except FileNotFoundError:
        return


def main():
    ap = argparse.ArgumentParser()
    home = os.environ.get("XDG_STATE_HOME") or os.path.expanduser("~/.local/state")
    ap.add_argument("--state", default=os.path.join(home, "wsx", "tasks"))
    ap.add_argument("--chat", default="wsx")
    ap.add_argument("--days", type=int, default=14)
    ap.add_argument("--until", type=int)
    ap.add_argument("--gap", type=int, default=60, help="minutes within which a reply retells a need")
    a = ap.parse_args()
    log = list(lines(os.path.join(a.state, "chats", a.chat, "log.jsonl")))
    until = a.until or max(e["unix_ms"] for e in log)
    since = until - a.days * 86_400_000
    win = [e for e in log if since < e["unix_ms"] <= until]
    proj = glob.glob(os.path.join(a.state, "wsx-????????"))[0]

    ev = [e for e in win if e["kind"] == "message" and e.get("from") == "events"]
    shorts = [(e, s) for e in ev for s in e.get("short") or [] if s.get("task")]
    needs_re = re.compile(r"waits on (owner|asks|plan|you)\b|Question for the owner|waits on you")
    need_ev = [(e, s) for e, s in shorts if needs_re.search(e["text"])]
    print(f"Window {a.days} days ending {until}: event messages {len(ev)}, task status lines {len(shorts)} "
          f"over {len({s['task'] for _, s in shorts})} tasks.")
    print("Lines by state:", dict(collections.Counter(s.get("state") for _, s in shorts)))
    quiet = len(shorts) - len(need_ev)
    print(f"Lines that ask the owner: {len(need_ev)} (tasks {sorted({s['task'] for _, s in need_ev})}); "
          f"lines that need nothing from the owner: {quiet}.")

    # one stop = a task's run of need lines with the same text prefix; count distinct (task, hour)
    stops = {(s["task"], e["unix_ms"] // (60 * MIN)) for e, s in need_ev}
    print(f"Distinct owner stops (task, hour): {len(stops)}.")

    replies = [e for e in win if e["kind"] == "reply"]
    img = re.compile(r"!\[[^\]]*\]\(task/(\d+)/")
    named = lambda r, n: re.search(rf"#{n}\b|task/{n}/", r.get("text", ""))

    # path 1+2: a need line and a lead reply that names the task within the gap
    dup_reply = set()
    for e, s in need_ev:
        for r in replies:
            if 0 <= r["unix_ms"] - e["unix_ms"] <= a.gap * MIN and named(r, s["task"]) and not r.get("post"):
                dup_reply.add((s["task"], e["id"]))
                break
    print(f"Need lines retold by a lead reply within {a.gap} min: {len(dup_reply)} of {len(need_ev)}.")
    print(f"Lead replies: {len(replies)}; asking (asks) {sum(1 for r in replies if r.get('asks'))}; "
          f"pushed need (post) {sum(1 for r in replies if r.get('post'))}; "
          f"with a task picture {sum(1 for r in replies if img.search(r.get('text', '')))}; "
          f"with a table {sum(1 for r in replies if re.search(r'^\|.*\|\s*$', r.get('text', ''), re.M))}.")

    reminders = [r for r in replies if r.get("post") and re.search(r"#\d+ waits on you", r.get("text", ""))]
    print(f"Pushed reminders in the chat (`post`, \"#N waits on you for ...\"): {len(reminders)} of {sum(1 for r in replies if r.get('post'))} posts.")

    # path 3: To check items
    items = {}
    for r in lines(os.path.join(proj, "checks.jsonl")):
        if "id" in r:
            items[r["id"]] = r
    added = [i for i in items.values() if since < i.get("added_unix_ms", 0) <= until and i["state"] != "withdrawn"]
    tasks_checked = sorted({i["task"] for i in added})
    both = [t for t in tasks_checked
            if any(named(r, t) and since < r["unix_ms"] <= until and (r.get("asks") or r.get("post") or img.search(r.get("text", "")))
                   for r in replies)]
    print(f"To check items added: {len(added)} over {len(tasks_checked)} tasks; "
          f"states {dict(collections.Counter(i['state'] for i in added))}; "
          f"with captures {sum(1 for i in added if i.get('captures'))}.")
    print(f"Tasks with both a To check item and a lead reply that asks, posts or shows a picture for the same task: {len(both)} of {len(tasks_checked)}.")

    # path 4: approvals
    req = [r for r in lines(os.path.join(proj, "approvals.jsonl")) if r["kind"] == "request" and since < r["unix_ms"] <= until]
    print(f"Approval requests: {len(req)} {dict(collections.Counter(r['action'] for r in req))}.")

    # same ask in two or more places: a need line + (reply | To check item | approval) for the task
    where = collections.defaultdict(set)
    for e, s in need_ev:
        where[s["task"]].add("line")
    for t, _ in dup_reply:
        where[t].add("reply")
    for i in added:
        where[i["task"]].add("check")
    two = {t: w for t, w in where.items() if len(w) >= 2}
    print(f"Tasks that reached the owner in two or more places: {len(two)} of {len(where)} "
          f"({dict(collections.Counter('+'.join(sorted(w)) for w in two.values()))}).")

    # threads (task 589): task rows after folding
    print(f"Task rows after #589 folds each task to its newest line: {len({s['task'] for _, s in shorts})} (from {len(shorts)} lines).")


main()
