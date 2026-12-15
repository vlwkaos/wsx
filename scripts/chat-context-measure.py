#!/usr/bin/env python3
"""What fills a chat lead's context, from this machine's real logs (no model call).

  python3 -B scripts/chat-context-measure.py [sources|turns|switch|rotation|start|tools|all] [--days 14]

sources   lead transcripts (~/.claude/projects/*/<session>.jsonl) split by source, in characters
turns     per reply and start cost, from each chat's log (usage of every reply)
switch    how often an owner message's place (main or thread key) differs from the last one's
rotation  after a rotation, how often the lead needs a row older than the handover's last 8
start     what a fresh conversation is given: cut notes, bare decisions, the owner's answers list
tools     how much of the context is old tool output, and how often a later turn reads it again

Read-only. Chats: ~/.local/state/wsx/tasks/chats/<name>/log*.jsonl. Design: docs/design/chat-context/README.md
"""
import collections
import glob
import json
import os
import re
import statistics
import sys
import time

HOME = os.path.expanduser("~")
CHATS = os.environ.get("WSX_CHATS", HOME + "/.local/state/wsx/tasks/chats")
PROJECTS = os.environ.get("WSX_CLAUDE_PROJECTS", HOME + "/.claude/projects")
HANDOVER_ROWS = 8  # chat_runner.rs HANDOVER_ENTRIES: the last 8 messages and replies kept
CHARS_PER_TOKEN = 3.6  # rough, for English with code; the real tokens are in `turns`

# A turn text's sections, by the line that opens them (instructions.rs, notes.rs, chat_runner.rs).
SECTIONS = [
    ("start: decisions", r"The owner's decisions \("),
    ("start: context notes", r"Your project context \("),
    ("start: handover", r"Handover \("),
    ("start: owner's answers", r"The owner's answers to your questions"),
    ("owner words", r"Owner \(message"),
    ("wsx: memory records", r"Memory records that match"),
    ("wsx: events", r"Events \("),
    ("wsx: last reply and ledger", r"(Your last reply|Ledger summary from wsx)"),
    ("wsx: other", r"Answer message"),
]


def lines_of(path):
    try:
        with open(path, errors="replace") as f:
            for line in f:
                try:
                    yield json.loads(line)
                except ValueError:
                    pass
    except OSError:
        return


def pct(v, total):
    return "%5.1f%%" % (100.0 * v / total) if total else "    -"


def med(xs):
    return statistics.median(xs) if xs else 0


def quant(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(q * len(xs)))] if xs else 0


def split_turn(text):
    """Characters of one turn text by section (first-match header per line)."""
    out = collections.Counter()
    cur = "wsx: other"
    for line in text.split("\n"):
        for name, rx in SECTIONS:
            if re.match(rx, line):
                cur = name
                break
        out[cur] += len(line) + 1
    return out


# ---- sources -------------------------------------------------------------------------------

def is_lead_session(path):
    for d in lines_of(path):
        if d.get("type") == "user" and isinstance(d["message"]["content"], str):
            # a turn text ends in the ledger summary; a session that opens on instructions is no lead
            return re.search(r"(?m)^Ledger summary from wsx \(", d["message"]["content"][-6000:]) is not None
    return False


def result_chars(x):
    """Characters of a tool result; an image counts as a flat 1.5k tokens, not its base64."""
    if isinstance(x, str):
        return len(x)
    return sum(len(b.get("text", "")) if b.get("type") == "text" else int(1500 * CHARS_PER_TOKEN) for b in x)


def run_sources(days, min_turns=3):
    cutoff = time.time() - days * 86400
    paths = [p for p in glob.glob(PROJECTS + "/*/*.jsonl") if os.path.getmtime(p) >= cutoff and is_lead_session(p)]
    chars, tools = collections.Counter(), collections.Counter()
    firsts, growth, wsx_turn, kept, short = [], [], [], 0, 0
    reads = writes = turn_n = 0
    for p in paths:
        ids, seen, ctx, turns = {}, set(), [], 0
        c, t, wsx_this = collections.Counter(), collections.Counter(), 0
        rd = wr = 0
        for d in lines_of(p):
            if d.get("isSidechain"):
                continue
            m = d.get("message")
            if d.get("type") not in ("user", "assistant") or not m:
                continue
            role, body = d["type"], m["content"]
            if role == "assistant" and m.get("usage") and m.get("id") not in seen:
                seen.add(m.get("id"))
                u = m["usage"]
                ctx.append(u.get("input_tokens", 0) + u.get("cache_creation_input_tokens", 0) + u.get("cache_read_input_tokens", 0))
                rd += u.get("cache_read_input_tokens", 0)
                wr += u.get("cache_creation_input_tokens", 0)
            if isinstance(body, str):
                turns += 1
                for name, n in split_turn(body).items():
                    c[name] += n
                    if not name.startswith("start") and name != "owner words":
                        wsx_this += n
                continue
            for b in body:
                kind = b.get("type")
                if kind == "text":
                    c["lead text" if role == "assistant" else "user text (other)"] += len(b["text"])
                elif kind == "thinking":
                    c["lead thinking"] += len(b.get("thinking", ""))
                elif kind == "tool_use":
                    ids[b["id"]] = b["name"]
                    c["lead tool calls"] += len(json.dumps(b["input"]))
                elif kind == "tool_result":
                    n = result_chars(b["content"])
                    c["tool results"] += n
                    t[ids.get(b["tool_use_id"], "?")] += n
        if turns < min_turns:
            short += 1
            continue
        kept += 1
        chars.update(c)
        tools.update(t)
        reads += rd
        writes += wr
        turn_n += turns
        firsts.append(ctx[0] if ctx else 0)
        growth.append((ctx[-1] - ctx[0]) / (turns - 1) if ctx else 0)
        wsx_turn.append(wsx_this / max(1, turns - 1))  # the first turn's wsx text is the start's
    total = sum(chars.values())
    print("## sources: %d lead conversations of %d+ turns, last %d days, %d turn texts (%d one- or two-turn sessions left out)"
          % (kept, min_turns, days, turn_n, short))
    print("| source | chars | share | ~tokens |\n|---|---:|---:|---:|")
    for k, v in chars.most_common():
        print("| %s | %d | %s | %dk |" % (k, v, pct(v, total), v / CHARS_PER_TOKEN / 1000))
    tr = chars["tool results"]
    print("\ntool results by tool: " + ", ".join("%s %s" % (k, pct(v, tr).strip()) for k, v in tools.most_common(6)))
    print("first model call of a conversation: median %dk tokens, p90 %dk" % (med(firsts) / 1000, quant(firsts, 0.9) / 1000))
    print("context growth per turn within a conversation: median %dk, p90 %dk tokens" % (med(growth) / 1000, quant(growth, 0.9) / 1000))
    print("wsx text added per later turn (events, memory records, ledger): median %d chars" % med(wsx_turn))
    print("cache over these conversations: %.1fM read, %.1fM written" % (reads / 1e6, writes / 1e6))
    after_start = sum(v for k, v in chars.items() if not k.startswith("start"))
    start = sum(v for k, v in chars.items() if k.startswith("start"))
    return {"tool_share": chars["tool results"] / after_start if after_start else 0, "start_share": start / total if total else 0}


# ---- logs ----------------------------------------------------------------------------------

def read_chats(days):
    """{chat: [entry]} oldest first, every roll, entries newer than the cutoff kept for the
    window but rows before it kept too (a rotation's handover may reach back)."""
    out = {}
    for d in sorted(glob.glob(CHATS + "/*/")):
        rolls = glob.glob(d + "log.*.jsonl")
        rolls.sort(key=lambda p: int(re.search(r"log\.(\d+)\.jsonl", p).group(1)), reverse=True)
        entries = []
        for p in rolls + [d + "log.jsonl"]:
            entries.extend(lines_of(p))
        if entries:
            out[os.path.basename(d.rstrip("/"))] = entries
    return out


def window(entries, days):
    cutoff = (time.time() - days * 86400) * 1000
    return [e for e in entries if e.get("unix_ms", 0) >= cutoff]


def rotation_cause(e):
    reason = e.get("reason")
    if reason is None:
        return "size (past rotateTokens, no reason written)"
    if "instructions changed" in reason:
        return "instructions changed (a deploy)"
    if reason.startswith("idle"):
        return "idle over 60 min"
    return "adapter or sign-in change"


def solve_prices(rows):
    """Least squares of cost_micro_usd on (cache read, cache write, input+output) tokens: the
    price per million tokens the log implies, solved by Gauss on the normal equations."""
    if len(rows) < 30:
        return None
    a = [[sum(r[i] * r[j] for r in rows) for j in range(3)] + [sum(r[i] * r[3] for r in rows)] for i in range(3)]
    for i in range(3):
        piv = max(range(i, 3), key=lambda k: abs(a[k][i]))
        a[i], a[piv] = a[piv], a[i]
        if a[i][i] == 0:
            return None
        for k in range(3):
            if k != i:
                f = a[k][i] / a[i][i]
                a[k] = [x - f * y for x, y in zip(a[k], a[i])]
    return [a[i][3] / a[i][i] for i in range(3)]  # micro-usd per token = $ per million tokens


def run_turns(days):
    chats = read_chats(days)
    ordinary, starts, tot_cost, start_cost = [], [], 0, 0
    fit = []  # (cache read, cache write, input+output tokens, cost) of every reply
    ctxs, calls, per_conv = [], [], []
    rot, sizes, conv_max, cur_max = collections.Counter(), [], [], 0
    for name, entries in chats.items():
        prev, n_conv = None, 0
        for e in window(entries, days):
            if e.get("kind") == "rotated":
                rot[rotation_cause(e)] += 1
                if e.get("reason") is None:
                    sizes.append(e.get("tokens", 0))
            u = e.get("usage") if e.get("kind") == "reply" else None
            if not u:
                continue
            c, cost = u.get("context_tokens", 0), u.get("cost_micro_usd", 0)
            fit.append((u.get("cache_read_tokens", 0), u.get("cache_creation_tokens", 0),
                        u.get("input_tokens", 0) + u.get("output_tokens", 0), cost))
            row = (cost / 1e6, (u.get("cache_creation_tokens", 0)), u.get("cache_read_tokens", 0), c)
            if prev is not None and c < 0.6 * prev:  # a new conversation
                starts.append(row)
                start_cost += cost
                per_conv.append(n_conv)
                conv_max.append(cur_max)
                n_conv, cur_max = 0, 0
            else:
                ordinary.append(row)
            n_conv += 1
            cur_max = max(cur_max, c)
            tot_cost += cost
            ctxs.append(c)
            calls.append(u.get("calls", 1))
            prev = c
    n = len(ordinary) + len(starts)
    print("## turns: %d lead replies with usage in %d chats, last %d days" % (n, len(chats), days))
    print("| | n | median cost | median cache write | median cache read | median context |\n|---|---:|---:|---:|---:|---:|")
    for label, rows in (("ordinary turn", ordinary), ("first turn of a conversation", starts)):
        print("| %s | %d | $%.2f | %dk | %dk | %dk |" % (
            label, len(rows), med([r[0] for r in rows]), med([r[1] for r in rows]) / 1000,
            med([r[2] for r in rows]) / 1000, med([r[3] for r in rows]) / 1000))
    print("\ntotal $%.0f; first turns are %s of it; context p90 %dk; model calls per turn median %d, p90 %d"
          % (tot_cost / 1e6, pct(start_cost, tot_cost).strip(), quant(ctxs, 0.9) / 1000, med(calls), quant(calls, 0.9)))
    print("replies per conversation before a new one starts: median %d, p90 %d (%d conversations ended)"
          % (med(per_conv), quant(per_conv, 0.9), len(per_conv)))
    price = solve_prices(fit)
    if price:
        read = sum(r[0] for r in fit) * price[0]
        tot_cost = sum(r[3] for r in fit)
        print("implied price from the replies' own cost (least squares, $ per million tokens): cache read %.2f, "
              "cache write %.2f, input+output %.2f; cache reads are %s of the cost, cache writes %s"
              % (price[0], price[1], price[2], pct(read, tot_cost).strip(),
                 pct(sum(r[1] for r in fit) * price[1], tot_cost).strip()))
    print("conversations that ended: %d; past 150k: %d; past 300k: %d; past 400k: %d; largest %dk"
          % (len(conv_max), sum(m > 150000 for m in conv_max), sum(m > 300000 for m in conv_max),
             sum(m > 400000 for m in conv_max), max(conv_max or [0]) / 1000))
    print("rotated entries by cause: " + (", ".join("%s x%d" % kv for kv in rot.most_common()) or "none"))
    if sizes:
        print("context at a size rotation: " + ", ".join("%dk" % (t / 1000) for t in sorted(sizes)))
    share = sum(r[0] * price[0] + r[1] * price[1] for r in fit) / tot_cost if price and tot_cost else 0
    read_share = sum(r[0] * price[0] for r in fit) / tot_cost if price and tot_cost else 0
    return {"price": price, "cache_share": share, "read_share": read_share, "cost": tot_cost / 1e6, "conversations": len(per_conv), "ctx_med": med(ctxs), "rotations": sum(rot.values()), "turns": n, "calls": med(calls),
            "start_extra": med([r[0] for r in starts]) - med([r[0] for r in ordinary]),
            "start_write": med([r[1] for r in starts]), "over150": sum(m > 150000 for m in conv_max),
            "per_conv": med(per_conv)}


def place(e):
    return e.get("thread")  # none = the main chat; else a key as task-677, reply-8034


def run_switch(days):
    chats = read_chats(days)
    same = diff = total = in_thread = 0
    reply_diff = reply_n = 0
    kinds = collections.Counter()
    for name, entries in chats.items():
        prev = prev_r = "start"
        for e in window(entries, days):
            if e.get("kind") == "message" and e.get("from") == "owner":
                p = place(e)
                total += 1
                in_thread += p is not None
                kinds[(p or "main").split("-")[0]] += 1
                if prev != "start":
                    same += p == prev
                    diff += p != prev
                prev = p
            if e.get("kind") == "reply" and e.get("usage"):
                p = place(e)
                if prev_r != "start":
                    reply_n += 1
                    reply_diff += p != prev_r
                prev_r = p
    print("## switch: %d owner messages in %d chats, last %d days" % (total, len(chats), days))
    print("in a thread: %s (%s)" % (pct(in_thread, total).strip(), ", ".join("%s %d" % kv for kv in kinds.most_common())))
    print("message's place differs from the previous owner message's: %d of %d (%s)" % (diff, same + diff, pct(diff, same + diff).strip()))
    print("lead turn's place differs from the previous turn's: %d of %d (%s)" % (reply_diff, reply_n, pct(reply_diff, reply_n).strip()))
    return {"thread_messages": in_thread}


def run_rotation(days):
    chats = read_chats(days)
    rots = need_msgs = bound = msgs = thread_reads = old_reads = answers_old = 0
    for name, entries in chats.items():
        idx = [i for i, e in enumerate(entries) if e.get("kind") == "rotated" and e.get("unix_ms", 0) >= (time.time() - days * 86400) * 1000]
        for k, i in enumerate(idx):
            rots += 1
            before = entries[:i]
            rows = [e for e in before if e.get("kind") in ("message", "reply") and e.get("id") is not None]
            kept = set(e["id"] for e in rows[-HANDOVER_ROWS:])
            old = set(e["id"] for e in rows) - kept
            by_thread = collections.defaultdict(set)
            for e in rows:
                if place(e):
                    by_thread[place(e)].add(e["id"])
                    m = re.match(r"reply-(\d+)$", place(e))
                    if m:
                        by_thread[place(e)].add(int(m.group(1)))
            end = idx[k + 1] if k + 1 < len(idx) else len(entries)
            for e in entries[i + 1:end]:
                kd = e.get("kind")
                if kd == "message" and e.get("from") == "owner":
                    msgs += 1
                    need = set()
                    if isinstance(e.get("quote"), int):
                        need.add(e["quote"])
                    if place(e):
                        need |= by_thread.get(place(e), set())
                    if need:
                        bound += 1
                        if need & old:
                            need_msgs += 1
                elif kd == "thread_read":
                    thread_reads += 1
                    old_reads += bool(by_thread.get(e.get("key")))
                elif kd == "reply":
                    answers_old += bool(set(e.get("answers", [])) & old)
    print("## rotation: %d rotations in %d chats, last %d days (handover keeps the last %d rows)" % (rots, len(chats), days, HANDOVER_ROWS))
    print("owner messages after a rotation, before the next: %d; with a quote or a thread: %d" % (msgs, bound))
    print("of those, needing a row older than the handover's %d (read by key): %d (%s of the bound)" % (HANDOVER_ROWS, need_msgs, pct(need_msgs, bound).strip()))
    print("lead's own thread_read entries after a rotation: %d, on a thread with rows before the rotation: %d" % (thread_reads, old_reads))
    print("replies after a rotation answering a message older than the handover: %d" % answers_old)



# ---- the start block and old tool output -----------------------------------------------------

def first_turn(path):
    for d in lines_of(path):
        if d.get("type") == "user" and isinstance(d["message"]["content"], str):
            return d["message"]["content"], d.get("timestamp", "")
    return "", ""


def section_lines(text, header_rx):
    """The lines of one section of a turn text, from its header to the next section's header."""
    out, on = [], False
    for line in text.split("\n"):
        hit = next((n for n, rx in SECTIONS if re.match(rx, line)), None)
        if re.match(header_rx, line):
            on = True
        elif hit and on:
            break
        if on:
            out.append(line)
    return out


def place_index(chats):
    """{chat: {id: (kind, place, unix_ms, quote, text)}} of every message and reply."""
    out = {}
    for name, entries in chats.items():
        out[name] = {e["id"]: (e["kind"], place(e), e.get("unix_ms", 0), e.get("quote"), e.get("text", ""))
                     for e in entries if e.get("kind") in ("message", "reply") and e.get("id") is not None}
    return out


def run_start(days):
    import datetime
    cutoff = time.time() - days * 86400
    starts = []
    for p in glob.glob(PROJECTS + "/*/*.jsonl"):
        if os.path.getmtime(p) < cutoff or not is_lead_session(p):
            continue
        text, ts = first_turn(p)
        if text.startswith("The owner's decisions") or text.startswith("Handover ("):
            starts.append((text, ts))
    index = place_index(read_chats(days))
    n_notshown = n_ctx_cut = 0
    dec_lines = dec_bare = dec_bare_short = dec_chars = dec_bare_chars = 0
    ans_pairs = ans_chars = ans_short = ans_old = ans_matched = ans_direct = ans_other_place = 0
    start_chars, answer_sections = [], []
    for text, ts in starts:
        start_chars.append(sum(v for k, v in split_turn(text).items() if k.startswith("start")))
        n_notshown += bool(re.search(r"NOT SHOWN: decisions\.md", text))
        n_ctx_cut += bool(re.search(r"NOT SHOWN: context\.md", text))
        for line in section_lines(text, r"The owner's decisions"):
            if re.match(r"- 20\d\d-", line):
                dec_lines += 1
                dec_chars += len(line)
                if "owner (" not in line:
                    dec_bare += 1
                    dec_bare_chars += len(line)
                    dec_bare_short += len(line) <= 40
        block = "\n".join(section_lines(text, r"The owner's answers to your questions"))
        answer_sections.append(len(block))
        try:
            now = datetime.datetime.strptime(ts[:19], "%Y-%m-%dT%H:%M:%S").replace(tzinfo=datetime.timezone.utc).timestamp() * 1000
        except ValueError:
            now = 0
        for m in re.finditer(r"- You asked \(reply (\d+)\): (.*)\n  Owner \(message (\d+)[^)]*\): (.*)", block):
            ask, question, ans, answer = int(m.group(1)), m.group(2), int(m.group(3)), m.group(4)
            ans_pairs += 1
            ans_chars += len(m.group(0))
            ans_short += len(answer) <= 25
            hits = [c for c, rows in index.items() if ask in rows and ans in rows and rows[ask][0] == "reply" and rows[ans][0] == "message"]
            hit = hits[0] if len(hits) == 1 else None  # an id is per chat: two chats with both is no match
            if hit:
                ans_matched += 1
                a, b = index[hit][ask], index[hit][ans]
                ans_old += bool(now) and now - a[2] > 3 * 86400 * 1000
                ans_direct += b[3] == ask
                ans_other_place += b[1] != a[1] and b[3] != ask
    n = len(starts)
    print("## start: %d fresh conversations (first turn opens on the notes or a handover), last %d days" % (n, days))
    if not n:
        return
    print("start block: median %dk chars; the answers list: median %dk chars" % (med(start_chars) / 1000, med(answer_sections) / 1000))
    print("decisions.md cut at the start budget: %d of %d starts; context.md cut: %d of %d" % (n_notshown, n, n_ctx_cut, n))
    print("decisions lines shown: %d; written with their subject (`owner (wsx ...)`): %d; bare owner words: %d (%s of the lines' chars), of which 40 chars or less: %d"
          % (dec_lines, dec_lines - dec_bare, dec_bare, pct(dec_bare_chars, dec_chars).strip(), dec_bare_short))
    print("answers pairs shown: %d (%dk chars); the answer is 25 chars or less: %s" % (ans_pairs, ans_chars / 1000, pct(ans_short, ans_pairs).strip()))
    print("of the %d pairs found in the logs: the ask was over 3 days old at the start: %s; the owner's message quotes the ask: %s; "
          "it neither quotes it nor is in its place (the next unrelated message): %s"
          % (ans_matched, pct(ans_old, ans_matched).strip(), pct(ans_direct, ans_matched).strip(), pct(ans_other_place, ans_matched).strip()))


def run_tools(days, old_turns=3, keep_results=5):
    cutoff = time.time() - days * 86400
    conv = old_tot = old_all = beyond_n = beyond_all = 0
    reread_chars = keyed_chars = result_chars_all = calls = rereads = 0
    for p in glob.glob(PROJECTS + "/*/*.jsonl"):
        if os.path.getmtime(p) < cutoff or not is_lead_session(p):
            continue
        turn, calls_by_id, results, seen_calls = 0, {}, [], []  # results: (turn, chars, key)
        per_turn = collections.defaultdict(list)
        for d in lines_of(p):
            m = d.get("message")
            if d.get("isSidechain") or d.get("type") not in ("user", "assistant") or not m:
                continue
            body = m["content"]
            if isinstance(body, str):
                turn += 1
                continue
            for b in body:
                if b.get("type") == "tool_use":
                    inp = b["input"]
                    key = (b["name"], inp.get("file_path") or inp.get("command")) if b["name"] in ("Read", "Bash") else None
                    calls_by_id[b["id"]] = key
                    seen_calls.append((turn, key))
                elif b.get("type") == "tool_result":
                    n = result_chars(b["content"])
                    results.append((turn, n, calls_by_id.get(b["tool_use_id"])))
        if turn < 3:
            continue
        conv += 1
        for t in range(1, turn + 1):
            here = [r for r in results if r[0] <= t]
            tot = sum(r[1] for r in here)
            old_tot += sum(r[1] for r in here if r[0] <= t - old_turns)
            old_all += tot
            beyond = here[:-keep_results] if len(here) > keep_results else []
            beyond_n += sum(r[1] for r in beyond)
            beyond_all += tot
        for (t, n, key) in results:
            result_chars_all += n
            if key and key[1]:
                keyed_chars += n
                reread_chars += n * any(k == key and u >= t + old_turns for (u, k) in seen_calls)
        keyed = [(t, k) for (t, k) in seen_calls if k and k[1]]
        calls += len(seen_calls)
        rereads += sum(1 for i, (t, k) in enumerate(keyed) if any(k == k2 and t2 < t for (t2, k2) in keyed[:i]))
    print("## tools: %d lead conversations of 3+ turns, last %d days" % (conv, days))
    print("tool-result chars in the context older than %d owner turns: %s (weighted over every turn); beyond the newest %d results: %s"
          % (old_turns, pct(old_tot, old_all).strip(), keep_results, pct(beyond_n, beyond_all).strip()))
    print("results of a Read or Bash (%s of all result chars) whose identical call comes again %d or more turns later: %s of those chars"
          % (pct(keyed_chars, result_chars_all).strip(), old_turns, pct(reread_chars, keyed_chars).strip()))
    print("tool calls that repeat an earlier Read or Bash of the conversation exactly: %s of all calls" % pct(rereads, calls).strip())
    print("(a later turn that used an old result from memory without calling again is not visible in a log: the replay measures it)")
    return {"old_share": old_tot / old_all if old_all else 0}


def run_model(src, trn, sw, tls, days):
    """What each option would change, from the printed prices: arithmetic over measured numbers,
    not a measurement. A token costs its cache write once and a cache read on each later call."""
    if not (src and trn and sw and tls and trn["price"]):
        return
    read, write = trn["price"][0] / 1e6, trn["price"][1] / 1e6  # $ per token
    calls = max(1, trn["calls"])
    block = 1000 * (write + read * calls)
    print("## model of the options (arithmetic over the numbers above; $ over %d days, total $%.0f)" % (days, trn["cost"]))
    print("(a) a 1k-token thread block on each of the %d owner messages in a thread: $%.1f" % (sw["thread_messages"], sw["thread_messages"] * block))
    old_ctx = tls["old_share"] * src["tool_share"]
    print("(b1) results older than 3 owner turns cleared after the fact (%.0f%% of the context after the start): saves only the later cache reads, up to $%.0f; "
          "each clear rewrites the prefix from that point (a cache write), so clear when the cache is cold anyway"
          % (100 * old_ctx, old_ctx * trn["read_share"] * trn["cost"]))
    print("(b2) half of the tool-result tokens never entering (pruned at the tool or read by a subagent): saves their write and reads, up to $%.0f, before the pruner's own cost"
          % (0.5 * src["tool_share"] * trn["cost"] * trn["cache_share"]))
    print("(c) rotateTokens at 150k: %d conversations passed it, each ends once more and starts again (+$%.2f a start): +$%.1f, and a handover for each"
          % (trn["over150"], trn["start_extra"], trn["over150"] * trn["start_extra"]))
    io = trn["price"][2] / 1e6
    warm, cold = trn["ctx_med"] * read + 3000 * io, trn["ctx_med"] * write + 3000 * io
    print("handover written by the lead in a hidden turn (a 3k-token reply on the median %dk context): $%.2f on a warm cache, $%.2f on a cold one; "
          "%d rotations in %d days: $%.0f warm, $%.0f cold" % (trn["ctx_med"] / 1000, warm, cold, trn["rotations"], days, trn["rotations"] * warm, trn["rotations"] * cold))
    half = trn["start_write"] / 2
    print("(d) a start half as large (-%dk tokens): $%.1f saved on the %d starts' writes, $%.1f on the later reads"
          % (half / 1000, half * write * trn["conversations"], trn["conversations"], half * read * calls * trn["per_conv"] * trn["conversations"]))


def main(argv):
    days = 14
    if "--days" in argv:
        days = int(argv[argv.index("--days") + 1])
    cmd = next((a for a in argv[1:] if a in ("sources", "turns", "switch", "rotation", "start", "tools", "all")), "all")
    got = {}
    for name, fn in (("sources", run_sources), ("turns", run_turns), ("switch", run_switch), ("rotation", run_rotation), ("start", run_start), ("tools", run_tools)):
        if cmd in (name, "all"):
            got[name] = fn(days)
            print()
    if cmd == "all":
        run_model(got["sources"], got["turns"], got["switch"], got["tools"], days)


if __name__ == "__main__":
    main(sys.argv)
