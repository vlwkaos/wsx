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


# --- (a) the last days of the chat in both forms ---

def turn_commands(state):
    """reply id -> (the tasks its turn acted on, whether it opened a task)."""
    out, agent = {}, []
    for entry in state.log:
        if entry["kind"] == "agent":
            agent.append(entry.get("text", ""))
        elif entry["kind"] == "reply" and not entry.get("post"):
            text = "\n".join(agent)
            acted = {int(n) for n in re.findall(r"wsx task (?:add|land|hold|stop) (\d+)", text)}
            out[entry["id"]] = (acted, bool(re.search(r"wsx task new\b", text)))
            agent = []
    return out


def bind(state, loose):
    """Owner message id -> the one task whose thread it would be written in, or none.
    By record (strict): a reply to a To check item, a leading `#n`, a quote of such a message.
    Loose: also a message whose turn only acted on one task (add, land, hold, stop)."""
    bound = {}
    commands = turn_commands(state)
    answered = collections.defaultdict(list)
    for entry in state.log:
        if entry["kind"] == "reply":
            for i in entry.get("to", []):
                answered[i].append(entry["id"])
    for entry in state.log:
        if entry["kind"] != "message" or entry.get("from") != "owner":
            continue
        text = entry.get("text", "")
        body = "\n".join(t for t in text.splitlines() if not t.startswith(">")).strip()
        item = entry.get("check") or next(iter(re.findall(r"^To check (c\d+) (?:replied|failed): ", body)), None)
        lead = re.match(r"#(\d+)\b", body)
        if item in state.items:
            bound[entry["id"]] = state.items[item]["task"]
        elif lead:
            bound[entry["id"]] = int(lead.group(1))
        elif entry.get("quote") in bound:
            bound[entry["id"]] = bound[entry["quote"]]
        elif loose:
            acted, opened = set(), False
            for reply in answered[entry["id"]]:
                tasks, new = commands.get(reply, (set(), False))
                acted |= tasks
                opened |= new
            if len(acted) == 1 and not opened:
                bound[entry["id"]] = acted.pop()
    return bound


def task_event(message):
    shorts = message.get("short") or []
    return message.get("from") == "events" and bool(shorts) and all(s.get("task") for s in shorts)


def forms(state, loose):
    bound = bind(state, loose)

    def moved(i):
        return i in bound

    def to_only_threads(entry, events_too):
        to = [state.said.get(i) for i in entry.get("to", [])]
        if not to or any(m is None or not (moved(m["id"]) or task_event(m)) for m in to):
            return False
        return events_too or any(moved(m["id"]) for m in to)

    def moved_reply(entry):
        # ^ A remark on task events moves with them; a report (a bubble) only in the loose form.
        if to_only_threads(entry, False):
            return True
        return to_only_threads(entry, True) and (bool(entry.get("quiet")) or loose)

    return bound, moved, moved_reply, to_only_threads


def tokens(entry):
    usage = entry.get("usage") or {}
    return sum(usage.get(k, 0) for k in ("input_tokens", "output_tokens", "cache_read_tokens", "cache_creation_tokens"))


def cost(entry):
    return (entry.get("usage") or {}).get("cost_micro_usd", 0) / 1e6


def day(ms):
    return time.strftime("%m-%d", time.localtime(ms / 1000))


def chat_measure(state, only_rows):
    checks = [i for i in state.items.values() if i["state"] != "withdrawn"
              and state.since < i.get("added_unix_ms", 0) <= state.until
              and (state.project, i["task"]) in state.records
              and state.records[(state.project, i["task"])] in state.owned()]
    opened = [r for _, r in state.owned() if state.since < r.get("created_unix_ms", 0) <= state.until]
    today = chat_rows(state.window, state.said)
    if only_rows:
        print(json.dumps(dict(sorted(collections.Counter(r["kind"] for r in today).items()))))
        return

    def with_extra(rows, extra):
        # ^ To check bubbles and task rows are rows of their own, placed by time: they end folds.
        at = 0
        merged = []
        for row in rows:
            row.setdefault("at", at)
            at = row["at"]
            merged.append(row)
        merged += [{"kind": "message", "at": t} for t in extra]
        return sorted(merged, key=lambda r: r["at"])

    results = {"today": with_extra(today, [i["added_unix_ms"] for i in checks])}
    detail = {}
    for name, loose in (("strict", False), ("loose", True)):
        bound, moved, moved_reply, only_threads = forms(state, loose)
        rows = chat_rows(state.window, state.said,
                         moved_message=lambda e: moved(e["id"]),
                         moved_line=lambda s: bool(s.get("task")),
                         moved_reply=moved_reply)
        results[name] = with_extra(rows, [r["created_unix_ms"] for r in opened])
        detail[name] = (bound, moved, only_threads)

    owner = [e for e in state.window if e["kind"] == "message" and e.get("from") == "owner"]
    print(f"Window: {day(state.since)} to {day(state.until)} ({(state.until - state.since) // DAY} days), "
          f"chat `{state.chat}`, until={state.until}")
    print(f"Tasks opened: {len(opened)}. To check bubbles today: {len(checks)}. Owner messages: {len(owner)}, "
          f"moved to a thread: {sum(detail['strict'][1](e['id']) for e in owner)} strict, "
          f"{sum(detail['loose'][1](e['id']) for e in owner)} loose.\n")

    print("| Lines in the lead chat | Today | Threads, strict | Threads, loose |")
    print("|---|---|---|---|")
    for label, kinds in (("Bubbles", ("message",)), ("Muted lines and replies", ("line", "quiet")),
                         ("Talk and notes", ("talk", "note"))):
        cells = [sum(r["kind"] in kinds for r in results[n]) for n in ("today", "strict", "loose")]
        if label == "Bubbles":
            cells = [cells[0] - len(checks), cells[1] - len(opened), cells[2] - len(opened)]
        print(f"| {label} | {' | '.join(map(str, cells))} |")
    print(f"| To check bubbles | {len(checks)} | 0 | 0 |")
    print(f"| Task rows | 0 | {len(opened)} | {len(opened)} |")
    print("| **All rows** | " + " | ".join(str(len(results[n])) for n in ("today", "strict", "loose")) + " |")
    print("| **Drawn (web folds applied)** | " + " | ".join(str(drawn(results[n])) for n in ("today", "strict", "loose")) + " |")

    turns = [e for e in state.window if e["kind"] in ("reply", "ping") and e.get("usage")]
    strict_only = detail["strict"][2]
    loose_only = detail["loose"][2]
    cases = {
        "Today": lambda e: False,
        "Threads, strict": lambda e: e["kind"] == "reply" and strict_only(e, False),
        "Threads, loose": lambda e: e["kind"] == "reply" and loose_only(e, False),
        "Loose, and the lead takes no turn on a task event": lambda e: e["kind"] == "reply" and loose_only(e, True),
    }
    days = (state.until - state.since) / DAY
    print("\n| Lead usage | Turns | Tokens, M/day | Cost, $/day | Tokens vs today |")
    print("|---|---|---|---|---|")
    base = sum(map(tokens, turns))
    for name, gone in cases.items():
        kept = [e for e in turns if not gone(e)]
        total = sum(map(tokens, kept))
        print(f"| {name} | {len(kept)} | {total / 1e6 / days:.1f} | {sum(map(cost, kept)) / days:.2f} "
              f"| {100 * (total - base) / base:+.1f}% |")

    print("\n| Day | Lines today | Lines strict | Lines loose | Lead M tokens today | strict | loose |")
    print("|---|---|---|---|---|---|---|")
    for d in sorted({day(e["unix_ms"]) for e in state.window}):
        count = [drawn([r for r in results[n] if day(r["at"]) == d]) for n in ("today", "strict", "loose")]
        spent = [sum(tokens(e) for e in turns if day(e["unix_ms"]) == d and not cases[n](e)) / 1e6
                 for n in ("Today", "Threads, strict", "Threads, loose")]
        print(f"| {d} | {count[0]} | {count[1]} | {count[2]} | " + " | ".join(f"{s:.1f}" for s in spent) + " |")

    worker = []
    for folder, _ in state.owned():
        worker += [e for e in rolled(folder, "log") if e.get("usage") and state.since < e["unix_ms"] <= state.until]
    acted = turn_commands(state)
    bound, moved, _ = detail["strict"]
    unrelayed = [e for e in owner if moved(e["id"]) and not any(
        bound[e["id"]] in acted.get(r["id"], (set(), False))[0]
        for r in state.window if r["kind"] == "reply" and e["id"] in r.get("to", []))]
    median = statistics.median([cost(e) for e in worker if e["kind"] == "result"])
    print(f"\nWorkers of this chat's tasks: {sum(map(tokens, worker)) / 1e6 / days:.1f} M tokens/day, "
          f"${sum(map(cost, worker)) / days:.2f}/day. Strict-bound messages the lead did not pass to the task "
          f"(a thread adds a worker turn for each): {len(unrelayed)}, at a median ${median:.2f} a turn.")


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
    args = parser.parse_args()
    if not args.project:
        found = glob.glob(os.path.join(args.state, "wsx-????????"))
        if len(found) != 1:
            parser.error("name the project with --project")
        args.project = os.path.basename(found[0])
    state = State(args)
    if not args.items:
        chat_measure(state, args.rows)
    if not args.rows:
        check_measure(state, args.repo, args.tasks, args.items)


if __name__ == "__main__":
    main()
