#!/usr/bin/env python3
"""The two measurements of docs/design/task-threads.md, read-only over the wsx state.

    python3 -I docs/design/task-threads/measure.py --until <unix ms>
    ... --rows     today's server rows of the window by kind (to compare with wsx-core `chat_rows`)
    ... --items    the To check items of measurement (b) with their text, to label them

Prints counts, task numbers and item ids only (`--items` also prints item text; do not commit it).
"""
import argparse
import collections
import glob
import json
import os
import re
import statistics
import subprocess
import time

DAY = 86_400_000
HERE = os.path.dirname(os.path.abspath(__file__))
DECIDED = ("passed", "failed", "replied", "skipped")
HELD = ("stopped", "limit", "rotated")


def lines(path):
    try:
        with open(path, errors="replace") as file:
            for line in file:
                try:
                    yield json.loads(line)
                except ValueError:
                    pass
    except FileNotFoundError:
        return


def rolled(folder, stem):
    """`<stem>.<n>.jsonl` oldest first, then `<stem>.jsonl`."""
    older = sorted(glob.glob(os.path.join(folder, stem + ".*.jsonl")), key=lambda p: int(p.rsplit(".", 2)[1]))
    for path in [*older, os.path.join(folder, stem + ".jsonl")]:
        yield from lines(path)


# --- today's rows: a copy of wsx-core `task::chat::chat_rows` (what draws no row is left out) ---
# ^ A copy because no wsx command replays a past window. It leaves out approvals, open asks and
# the entry cap: compare with `chat_rows` again before trusting another window.

def says_nothing(text):
    return text.strip() in ("", "-")


def hold_rows(run):
    """The rows of a run of stops, limits and new conversations (`hold_rows`, `fold_segment`)."""
    out, segment, reason = [], [], None

    def flush():
        stops = sum(e["kind"] == "stopped" for e in segment)
        pauses = sum(e["kind"] == "limit" and bool(e.get("until")) for e in segment)
        if (stops if reason is not None else pauses) < 2:
            out.extend({"kind": "line" if e["kind"] == "limit" else "note"} for e in segment)
        else:
            out.append({"kind": "line" if reason is None else "note"})

    for entry in run:
        own = entry.get("reason") if entry["kind"] in ("stopped", "rotated") else None
        if (entry["kind"] == "rotated" and own is None) or (own is not None and segment and reason != own):
            if segment:
                flush()
            segment, reason = [], None
        reason = own if own is not None else reason
        segment.append(entry)
    if segment:
        flush()
    return out


def chat_rows(entries, said, moved_message=lambda e: False, moved_line=lambda s: False, moved_reply=lambda e: False):
    """The rows of `entries`; the three predicates take out what the thread form moves."""
    entries = [e for e in entries if e["kind"] not in ("delivered", "routed", "agent", "ping", "answered")]
    old = {e["id"] for e in entries if e["kind"] == "message" and e.get("from") == "events"
           and e.get("text", "").startswith("asked the owner: ")}
    entries = [e for e in entries if not (e["kind"] == "message" and e["id"] in old)
               and not (e["kind"] == "reply" and e.get("post") and e.get("to") and set(e["to"]) <= old)]
    posted = {i for e in entries if e["kind"] == "reply" and e.get("post") for i in e.get("to", [])}
    rows = []

    def talk(party):
        if rows and rows[-1]["kind"] == "talk" and rows[-1]["party"] == party:
            return
        rows.append({"kind": "talk", "party": party})

    for index, entry in enumerate(entries):
        kind = entry["kind"]
        if kind in HELD:
            if index == 0 or entries[index - 1]["kind"] not in HELD:
                run = []
                for other in entries[index:]:
                    if other["kind"] not in HELD:
                        break
                    run.append(other)
                rows.extend(hold_rows(run))
        elif kind == "message":
            sender = entry.get("from", "")
            if sender == "events":
                if entry["id"] in posted:
                    continue
                shorts = entry.get("short") or [{"text": t} for t in entry.get("text", "").splitlines() if t.strip()]
                for short in shorts:
                    if moved_line(short):
                        continue
                    task = short.get("task")
                    if task is None:
                        latest = rows[-1] if rows and rows[-1]["kind"] == "line" else None
                    else:
                        latest = None
                        for row in reversed(rows):
                            if row["kind"] == "message":
                                break
                            if row["kind"] == "line" and row.get("task") == task:
                                latest = row
                                break
                    if latest is None or latest.get("text") != short["text"]:
                        rows.append({"kind": "line", "task": task, "text": short["text"], "at": entry["unix_ms"]})
            elif moved_message(entry):
                continue
            elif sender == "owner":
                rows.append({"kind": "message", "at": entry["unix_ms"]})
            elif sender != "recap" and not says_nothing(entry.get("text", "")):
                talk(sender.replace("chat-reply:", "chat:"))
        elif kind == "reply":
            if moved_reply(entry):
                continue
            to = entry.get("to", [])
            to_peers = bool(to) and all(str(said.get(i, {}).get("from", "")).startswith("chat") for i in to)
            keeps = not entry.get("quiet") and bool(entry.get("post") or entry.get("level"))
            if says_nothing(entry.get("text", "")) and not keeps:
                continue
            quiet = not keeps and (entry.get("quiet") or to_peers)
            rows.append({"kind": "quiet" if quiet else "message", "at": entry["unix_ms"]})
        elif kind == "sent":
            if not says_nothing(entry.get("text", "")):
                talk(entry["to"])
        elif kind in ("forked", "forked_from", "fork_undone", "move_failed"):
            rows.append({"kind": "note", "at": entry["unix_ms"]})
    return rows


def drawn(rows):
    """Rows as the web draws them: three or more event lines and quiet replies in a row fold into
    one row, and the run's last event line and the replies after it stay (bubbles.js `folded`)."""
    out, start = 0, 0
    while start < len(rows):
        end = start
        while end < len(rows) and rows[end]["kind"] in ("line", "quiet"):
            end += 1
        if end == start:
            out, start = out + 1, start + 1
            continue
        run = rows[start:end]
        start = end
        last = max((i for i, row in enumerate(run) if row["kind"] == "line"), default=-1)
        tail = len(run) - 1 if last < 0 else last
        out += len(run) if len(run) < 3 or tail < 2 else 1 + len(run) - tail
    return out


# --- the inputs ---

class State:
    def __init__(self, args):
        self.root = args.state
        self.project = args.project
        self.chat = args.chat
        self.until = args.until
        self.since = args.until - args.days * DAY
        self.log = [e for e in rolled(os.path.join(self.root, "chats", self.chat), "log") if e["unix_ms"] <= self.until]
        self.window = [e for e in self.log if e["unix_ms"] > self.since]
        self.said = {e["id"]: e for e in self.log if e["kind"] == "message"}
        self.items = {}
        self.decided = {}
        for row in lines(os.path.join(self.root, self.project, "checks.jsonl")):
            if row["unix_ms"] > self.until:
                continue
            # ^ As wsx-core `checks::fold`: an item was added at its first row's time.
            known = self.items.get(row["id"])
            row["added_unix_ms"] = known["added_unix_ms"] if known else row["unix_ms"]
            self.items[row["id"]] = row
            if row["state"] in DECIDED:
                self.decided.setdefault(row["id"], row["unix_ms"])
        self.records = {}
        for path in glob.glob(os.path.join(self.root, "*", "[0-9]*", "task.json")):
            try:
                record = json.load(open(path))
            except (OSError, ValueError):
                continue
            self.records[(path.split(os.sep)[-3], record["id"])] = (os.path.dirname(path), record)

    def owned(self):
        """The tasks of any project that this chat owns: (folder, record)."""
        return [(folder, record) for folder, record in self.records.values()
                if (record.get("moved_to") or str(record.get("created_by", "")).removeprefix("chat:")) == self.chat]


# --- (a) the last days of the chat, replayed under each rule of what opens a thread ---
# ^ A thread is a view: each rule places a row by links the log already stores (`quote`, a
# reply's `to`, `check`, an event's task), never by a stored thread id.

MAIN = "main"
RULES = {
    "flat": "today, one stream",
    "a": "a reply (quote) opens a thread on the quoted row",
    "b": "a task is a thread (#580)",
    "c": "an item that asks the owner is a thread",
    "a+b": "both",
    "b+c": "both",
    "a+c": "both",
    "a+b+c": "all three",
    "a+c+t": "a + c, and a task's event lines are one row (its talk stays where a or c puts it)",
}


def bind(state):
    """Owner message id -> the task whose thread it is written in (#580's strict reading):
    a reply to a To check item, a leading `#n`, a quote of such a message."""
    bound = {}
    for entry in state.log:
        if entry["kind"] != "message" or entry.get("from") != "owner":
            continue
        body = "\n".join(t for t in entry.get("text", "").splitlines() if not t.startswith(">")).strip()
        item = entry.get("check") or next(iter(re.findall(r"^To check (c\d+) (?:replied|failed): ", body)), None)
        lead = re.match(r"#(\d+)\b", body)
        if item in state.items:
            bound[entry["id"]] = state.items[item]["task"]
        elif lead:
            bound[entry["id"]] = int(lead.group(1))
        elif entry.get("quote") in bound:
            bound[entry["id"]] = bound[entry["quote"]]
    return bound


def units(state, items):
    """The window as rows in time order: owner, lead, event (one per task line), talk, item."""
    posted = {i for e in state.window if e["kind"] == "reply" and e.get("post") for i in e.get("to", [])}
    out = []
    for e in state.window:
        if e["kind"] == "message":
            sender = e.get("from", "")
            if sender == "owner":
                out.append({"kind": "owner", "id": e["id"], "at": e["unix_ms"], "quote": e.get("quote"),
                            "check": e.get("check"), "entry": e})
            elif sender == "events":
                if e["id"] in posted:
                    continue
                for short in e.get("short") or [{"text": t} for t in e.get("text", "").splitlines() if t.strip()]:
                    out.append({"kind": "event", "id": e["id"], "at": e["unix_ms"], "task": short.get("task"), "short": short})
            elif sender != "recap" and not says_nothing(e.get("text", "")):
                out.append({"kind": "talk", "id": e["id"], "at": e["unix_ms"], "entry": e})
        elif e["kind"] == "reply":
            keeps = not e.get("quiet") and bool(e.get("post") or e.get("level"))
            if says_nothing(e.get("text", "")) and not keeps:
                continue
            lead = re.match(r"(?:wsx )?#(\d+)\b", e.get("text", "").strip())
            out.append({"kind": "lead", "id": e["id"], "at": e["unix_ms"], "to": e.get("to", []), "quote": e.get("quote"),
                        "asks": bool(e.get("asks") or e.get("post")), "task": int(lead.group(1)) if lead and e.get("post") else None,
                        "entry": e})
    out += [{"kind": "item", "id": i["id"], "at": i["added_unix_ms"], "task": i["task"]} for i in items]
    return sorted(out, key=lambda u: u["at"])


def pairs(rows):
    """(question, answer) row indexes, linked by record or, for an ask, by order:
    an owner message and the first lead reply to it; an ask (a lead reply that asks or is pushed)
    and the next owner message, unless that one quotes another row; a To check item and its reply;
    a quoted row and the owner message that quotes it."""
    at = {(u["kind"] != "event", u["id"]): n for n, u in enumerate(rows)}
    found, ask = {}, None
    for n, u in enumerate(rows):
        if u["kind"] == "lead":
            for i in u["to"]:
                q = at.get((True, i))
                if q is not None and rows[q]["kind"] == "owner":
                    found.setdefault((q, n), "owner, then the lead's answer")
            ask = n if u["asks"] else ask
        elif u["kind"] == "owner":
            target = at.get((True, u["check"])) if u["check"] else at.get((True, u["quote"]))
            if target is not None:
                found.setdefault((target, n), "To check item, then the reply" if u["check"] else "a quoted row, then the owner's reply")
            elif ask is not None:
                found.setdefault((ask, n), "the lead asks, then the owner's next message")
            ask = None
    return sorted(found.items())


def place(rule, rows, bound):
    """Each row's place (MAIN or a thread key), the rows that root a thread while staying in MAIN,
    and the lead replies whose answers span places (one of them is the wrong place)."""
    places, roots, wrong = [MAIN] * len(rows), {}, 0
    at = {(u["kind"] != "event", u["id"]): n for n, u in enumerate(rows)}
    parts = rule.split("+")
    tasks, replies, asks, lines = "b" in parts, "a" in parts, "c" in parts, "b" in parts or "t" in parts
    ask = None

    def thread_of(n):
        return places[n] if places[n] != MAIN else roots.get(n)

    for n, u in enumerate(rows):
        kind, here = u["kind"], MAIN
        if kind == "event" and lines and u["task"]:
            here = ("task", u["task"])
        elif kind == "item":
            if tasks:
                here = ("task", u["task"])
            elif asks:
                roots[n] = ("ask", u["id"])
        elif kind == "owner":
            target = at.get((True, u["check"])) if u["check"] else at.get((True, u["quote"]))
            if tasks and u["id"] in bound:
                here = ("task", bound[u["id"]])
            if here == MAIN and target is not None and thread_of(target):
                here = thread_of(target)
            if here == MAIN and target is not None and replies:
                here = roots[target] = ("reply", rows[target]["id"])
            if here == MAIN and target is None and asks and ask is not None:
                here = thread_of(ask)
            ask = None
        elif kind == "lead":
            # ^ A reply sits with the owner messages it answers; with none, with the rows it remarks on.
            answered = [at.get((True, i)) for i in u["to"]]
            owners = {places[m] for m in answered if m is not None and rows[m]["kind"] == "owner"}
            linked = owners or {places[m] for m in answered if m is not None}
            linked = linked or {places[m] for m, r in enumerate(rows[:n]) if r["kind"] == "event" and r["id"] in u["to"]}
            if tasks and u["task"]:
                linked = {("task", u["task"])}
            if len(linked) == 1:
                here = next(iter(linked))
            wrong += len(owners) > 1
            if u["asks"]:
                ask = n
                if here == MAIN and asks:
                    roots[n] = ("ask", u["id"])
        places[n] = here
    return places, roots, wrong


def built(state, rows):
    """`place` as wsx-core builds it: the rows the example `chat_threads` prints for the window
    (`chat_rows` with `thread::place`), mapped onto `rows`. A task's event lines are its task row."""
    root = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
    out = subprocess.run(["cargo", "run", "-q", "-p", "wsx-core", "--example", "chat_threads", "--",
                          os.path.join(state.root, "chats", state.chat), str(state.since), str(state.until)],
                         cwd=root, check=True, capture_output=True, text=True).stdout
    dumped = json.loads(out)
    by_id = {(r.get("author") == "owner", r["id"]): r for r in dumped if "id" in r and r["kind"] in ("message", "quiet")}
    rooted = {r["thread"] for r in dumped if r.get("thread")}
    places, roots = [MAIN] * len(rows), {}
    for n, u in enumerate(rows):
        if u["kind"] == "event" and u["task"]:
            places[n] = ("task", u["task"])
        elif u["kind"] in ("owner", "lead"):
            r = by_id.get((u["kind"] == "owner", u["id"]))
            places[n] = r.get("thread") or MAIN if r else MAIN
            if r and r["key"] in rooted:
                roots[n] = r["key"]
        elif u["kind"] == "item" and f"check-{u['id']}" in rooted:
            roots[n] = f"check-{u['id']}"
    at = {(u["kind"] != "event", u["id"]): n for n, u in enumerate(rows)}
    wrong = sum(len({places[at[(True, i)]] for i in u["to"] if (True, i) in at and rows[at[(True, i)]]["kind"] == "owner"}) > 1
                for u in rows if u["kind"] == "lead")
    return places, roots, wrong


def replay(state, rule, rows, bound, links, placed=None):
    places, roots, wrong = placed or place(rule, rows, bound)

    def where(n):
        return {places[n]} | ({roots[n]} if n in roots else set())

    jumbled = collections.Counter()
    for (q, a), kind in links:
        side = "lead" if rows[a]["kind"] == "lead" else "owner"
        shared = where(q) & where(a)
        if not shared:
            jumbled[side, "split"] += 1
            continue
        jumbled[side, "between"] += min(sum(1 for m in range(q + 1, a) if places[m] == p or roots.get(m) == p) for p in shared) > 0
    owner = [places[n] for n, u in enumerate(rows) if u["kind"] == "owner"]
    switches = sum(1 for x, y in zip(owner, owner[1:]) if x != y)
    threads = {p for p in places if p != MAIN} | set(roots.values())
    # ^ Main draws each task thread as one row, and each thread with rows after its start as one
    # line at its newest owner-facing row; a rooted thread's root stays where it was.
    heads = []
    for key in threads:
        inside = [n for n in range(len(rows)) if places[n] == key]
        facing = [n for n in inside if rows[n]["kind"] in ("lead", "item")] or inside
        if key[0] == "task" or inside:
            heads.append(rows[max(facing)]["at"] if facing else rows[min(inside)]["at"])
    off = {n for n in range(len(rows)) if places[n] != MAIN}
    moved_ids = {(rows[n]["kind"], rows[n]["id"]) for n in off if rows[n]["kind"] != "event"}
    moved_shorts = {id(rows[n]["short"]) for n in off if rows[n]["kind"] == "event"}
    main = chat_rows(state.window, state.said,
                     moved_message=lambda e: ("owner", e["id"]) in moved_ids or ("talk", e["id"]) in moved_ids,
                     moved_line=lambda s: id(s) in moved_shorts,
                     moved_reply=lambda e: ("lead", e["id"]) in moved_ids)
    extra = [u["at"] for n, u in enumerate(rows) if u["kind"] == "item" and places[n] == MAIN] + heads
    return {
        "Rows drawn in the main chat": drawn(with_extra(main, extra)),
        "Threads and task rows": len(threads),
        "Threads with a row after their start": sum(1 for key in threads if key[0] != "task" and key in places),
        "**The owner answers: question and answer in two views**": jumbled["owner", "split"],
        "**The owner answers: other rows between them**": jumbled["owner", "between"],
        "**The owner answers: jumbled**": jumbled["owner", "split"] + jumbled["owner", "between"],
        "The lead answers: in two views": jumbled["lead", "split"],
        "The lead answers: other rows between": jumbled["lead", "between"],
        "Owner moves to another view between two messages": switches,
        "Lead replies answering owner messages in two places (wrong place)": wrong,
        "Owner messages written in the main chat": owner.count(MAIN),
    }


def with_extra(rows, extra):
    """`rows` with one more row at each time in `extra` (a To check bubble, a thread's row):
    a row of its own ends a fold."""
    at, merged = 0, []
    for row in rows:
        row.setdefault("at", at)
        at = row["at"]
        merged.append(row)
    merged += [{"kind": "message", "at": t} for t in extra]
    return sorted(merged, key=lambda r: r["at"])


def day(ms):
    return time.strftime("%m-%d", time.localtime(ms / 1000))


def chat_measure(state, only_rows, with_built=False):
    items = [i for i in state.items.values() if i["state"] != "withdrawn"
             and state.since < i.get("added_unix_ms", 0) <= state.until
             and state.records.get((state.project, i["task"])) in state.owned()]
    if only_rows:
        print(json.dumps(dict(sorted(collections.Counter(r["kind"] for r in chat_rows(state.window, state.said)).items()))))
        return
    rows = units(state, items)
    links = pairs(rows)
    bound = bind(state)
    owner = sum(u["kind"] == "owner" for u in rows)
    print(f"Window: {day(state.since)} to {day(state.until)} ({(state.until - state.since) // DAY} days), "
          f"chat `{state.chat}`, until={state.until}")
    print(f"Owner messages {owner}, lead replies {sum(u['kind'] == 'lead' for u in rows)}, "
          f"task event lines {sum(u['kind'] == 'event' and bool(u['task']) for u in rows)}, To check items {len(items)}.\n")

    print("| Question, then answer (flat log) | Pairs | With other rows between | Median rows between | Task event lines between, all |")
    print("|---|---|---|---|---|")
    by = collections.defaultdict(list)
    for (q, a), kind in links:
        between = rows[q + 1:a]
        by[kind].append((len(between), sum(u["kind"] == "event" and bool(u["task"]) for u in between)))
    for kind, got in sorted(by.items(), key=lambda kv: -len(kv[1])):
        print(f"| {kind} | {len(got)} | {sum(g > 0 for g, _ in got)} | {statistics.median(g for g, _ in got):.0f} | {sum(t for _, t in got)} |")
    quoted = sum(1 for u in rows if u["kind"] == "owner" and u["quote"])
    print(f"\nOwner messages that quote a row: {quoted}; that answer a To check item: "
          f"{sum(1 for u in rows if u['kind'] == 'owner' and u['check'])}; lead replies that ask: "
          f"{sum(1 for u in rows if u['kind'] == 'lead' and u['entry'].get('asks'))}, pushed: "
          f"{sum(1 for u in rows if u['kind'] == 'lead' and u['entry'].get('post'))}.\n")

    results = {rule: replay(state, rule, rows, bound, links) for rule in RULES}
    columns = list(RULES)
    if with_built:
        results["built"] = replay(state, "built", rows, bound, links, built(state, rows))
        columns.append("built")
    print("| " + " | ".join(["Rule"] + columns) + " |")
    print("|---" * (len(columns) + 1) + "|")
    for label in results["flat"]:
        print(f"| {label} | " + " | ".join(str(results[r][label]) for r in columns) + " |")
    print(f"\n(today's `chat_rows` drawn: {drawn(with_extra(chat_rows(state.window, state.said), [i['added_unix_ms'] for i in items]))})")
    key = "**The owner answers: jumbled**"
    best = min((r for r in RULES if r != "flat"), key=lambda r: (results[r][key], results[r]["Rows drawn in the main chat"]))
    print(f"Decides: fewest jumbled pairs where the owner answers (owner 6419: \"ping pong ... to answer\"); "
          f"ties by fewer main rows. Chosen: {best} ({RULES[best]}).")


# --- (b) when the To check items of the last landed tasks were answered ---

def landed_tasks(state, count):
    landed = []
    for (project, number), (folder, _) in state.records.items():
        if project != state.project:
            continue
        at = [e["unix_ms"] for e in rolled(folder, "log") if e["kind"] == "landed" and e["unix_ms"] <= state.until]
        if at:
            landed.append((at[-1], number))
    return dict((number, at) for at, number in sorted(landed)[-count:])


def check_measure(state, repo, count, show):
    tasks = landed_tasks(state, count)
    deploys = [d for d in rolled(os.path.join(state.root, state.project), "deploys")
               if d["kind"] == "deploy" and d.get("exit") == 0 and d["unix_ms"] <= state.until]

    agreed = [0, 0]

    def holds(deploy, item):
        # ^ A deploy runs the default tip, so one that started after the land holds it. Commits
        # from before a history rewrite are gone; where git has both, the two rules are compared.
        late = deploy["commit"] == item["commit"] or deploy["unix_ms"] - deploy["duration_ms"] >= tasks[item["task"]]
        git = subprocess.run(["git", "-C", repo, "merge-base", "--is-ancestor", item["commit"], deploy["commit"]],
                             capture_output=True).returncode
        if git in (0, 1):
            agreed[late != (git == 0)] += 1
            return git == 0
        return late

    items = sorted((i for i in state.items.values() if i["task"] in tasks and i["state"] != "withdrawn"),
                   key=lambda i: int(i["id"][1:]))
    live = {}
    for item in items:
        live[item["id"]] = next((d["unix_ms"] for d in deploys
                                 if d["unix_ms"] >= tasks[item["task"]] and holds(d, item)), None)
    if show:
        for item in items:
            print(json.dumps({k: item.get(k) for k in ("id", "task", "check", "where", "pass_if", "captures", "state", "note")},
                             ensure_ascii=False))
        return
    labels = {}
    try:
        for line in open(os.path.join(HERE, "labels.tsv")):
            if line.strip() and not line.startswith("#"):
                item, label, why = line.rstrip("\n").split("\t")
                labels[item] = (label, why)
    except FileNotFoundError:
        pass

    def when(item):
        at, shipped = state.decided.get(item["id"]), live[item["id"]]
        if at is None:
            return "still open"
        if at < tasks[item["task"]]:
            return "before the land"
        return "after the land, before live" if shipped is None or at < shipped else "after live"

    whens = ("before the land", "after the land, before live", "after live", "still open")
    classes = ("short", "enough", "unlabelled")
    table = collections.Counter((labels.get(i["id"], ("unlabelled",))[0], when(i)) for i in items)
    numbers = sorted(tasks)
    print(f"\nLast {len(tasks)} landed tasks of {state.project.rsplit('-', 1)[0]}: #{numbers[0]} to #{numbers[-1]}; "
          f"{len({i['task'] for i in items})} of them had To check items, {len(items)} items; "
          f"{sum(live[i['id']] is None for i in items)} not live yet.\n")
    print("| To check items | " + " | ".join(w.capitalize() for w in whens) + " | All |")
    print("|---|" + "---|" * (len(whens) + 1))
    names = {"short": "Captures were not enough", "enough": "Captures were enough", "unlabelled": "Unlabelled"}
    for label in classes:
        row = [table[(label, w)] for w in whens]
        if sum(row):
            print(f"| {names[label]} | " + " | ".join(map(str, row)) + f" | {sum(row)} |")
    row = [sum(table[(c, w)] for c in classes) for w in whens]
    print("| **All** | " + " | ".join(map(str, row)) + f" | {sum(row)} |")
    reasons = collections.Counter(why for label, why in (labels.get(i["id"], ("", "")) for i in items) if label == "short")
    print("\nWhy not enough: " + ", ".join(f"{why} {n}" for why, n in reasons.most_common()) + ".")
    # ^ Before #574 a land added its items in the moment before it logged `landed`.
    ready = [i for i in items if i.get("added_unix_ms", 0) < tasks[i["task"]] - 60_000]
    waits = [(live[i["id"]] - tasks[i["task"]]) / 60000 for i in items if live[i["id"]]]
    bare = sum(not i.get("captures") for i in items)
    print(f"Items asked more than a minute before their land: {len(ready)}. Without a capture: {bare}. "
          f"Land to live: median {statistics.median(waits):.0f} min. "
          f"Deploy start time and git ancestry agreed on {agreed[0]} of {sum(agreed)} comparisons.")
    decided = collections.Counter((labels.get(i["id"], ("unlabelled",))[0], i["state"]) for i in items)
    for label in classes[:2]:
        states = ", ".join(f"{s} {decided[(label, s)]}" for s in (*DECIDED, "open") if decided[(label, s)])
        print(f"{names[label]}: {states}.")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    state_home = os.environ.get("XDG_STATE_HOME") or os.path.expanduser("~/.local/state")
    parser.add_argument("--state", default=os.path.join(state_home, "wsx", "tasks"))
    parser.add_argument("--project", help="project id; default: the one wsx-* folder")
    parser.add_argument("--chat", default="wsx")
    parser.add_argument("--until", type=int, default=int(time.time() * 1000))
    parser.add_argument("--days", type=int, default=7)
    parser.add_argument("--tasks", type=int, default=30)
    parser.add_argument("--repo", default=HERE, help="a git folder that holds the landed and deployed commits")
    parser.add_argument("--rows", action="store_true")
    parser.add_argument("--items", action="store_true")
    parser.add_argument("--built", action="store_true", help="add the rule wsx-core builds (cargo example chat_threads)")
    args = parser.parse_args()
    if not args.project:
        found = glob.glob(os.path.join(args.state, "wsx-????????"))
        if len(found) != 1:
            parser.error("name the project with --project")
        args.project = os.path.basename(found[0])
    state = State(args)
    if not args.items:
        chat_measure(state, args.rows, args.built)
    if not args.rows:
        check_measure(state, args.repo, args.tasks, args.items)


if __name__ == "__main__":
    main()
