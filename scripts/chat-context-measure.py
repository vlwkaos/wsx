#!/usr/bin/env python3
"""What fills a chat lead's context, from this machine's real logs (no model call).

  python3 -B scripts/chat-context-measure.py [sources|turns|switch|rotation|start|tools|all] [--days 14]

sources   lead transcripts (~/.claude/projects/*/<session>.jsonl) split by source, in characters
turns     per reply and start cost, from each chat's log (usage of every reply)
switch    how often an owner message's place (main or thread key) differs from the last one's
rotation  after a rotation, how often the lead needs a row older than the handover's last 8
replay    PAID: `replay --estimate` lists the cases and the cost; `replay --run --cap 30 --out FILE` runs them
start     what a fresh conversation is given: cut notes, bare decisions, the owner's answers list
tools     how much of the context is old tool output, and how often a later turn reads it again

Read-only. Chats: ~/.local/state/wsx/tasks/chats/<name>/log*.jsonl. Design: docs/design/chat-context/README.md
"""
import collections
import datetime
import random
import shutil
import subprocess
import tempfile
import uuid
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


# ---- the replay (paid) ---------------------------------------------------------------------
# Each case is a real rotation of a chat's log. The fresh conversation gets the real first turn text
# (arm H0, today's handover) or the same text with the start rebuilt from the log (arm H1: no bare
# decisions, only the answers of the last 3 days or that quote their ask, per-thread blocks instead
# of the last 8 rows), then the owner's next messages as they were logged. The lead has Read, Glob
# and Grep in an empty folder, so a need to read shows only as a reply that says so. #456 measured
# the lead's written notes on 7 idle returns (docs/tasks.md history, scripts/bench-manager.py
# `--cases idle`, deleted in fd326a5b) and found no gain; this one differs by the log's places
# (#630), a mechanical frame per thread, 12 cases from several chats and 3 owner messages each.

REPLAY_FOLLOWUPS = 2
REPLAY_MODEL = "opus"
JUDGE_MODEL = "sonnet"
EST_ARM = 0.39 + 0.16 * REPLAY_FOLLOWUPS  # $ for one arm of one case: first turn and follow-ups, measured medians
EST_JUDGE = 0.25
THREAD_DAYS = 3
THREAD_ROWS = 4


def ts_ms(stamp):
    try:
        return int(datetime.datetime.strptime(stamp[:19], "%Y-%m-%dT%H:%M:%S").replace(tzinfo=datetime.timezone.utc).timestamp() * 1000)
    except ValueError:
        return 0


def instruction_text(path):
    """The chat's instructions, as the real conversation was started with them (its attachment)."""
    for d in lines_of(path):
        if d.get("type") == "attachment":
            raw = json.dumps(d)
            if "You run a chat of the wsx project" in raw:
                stack = [d["attachment"]]
                while stack:
                    v = stack.pop()
                    if isinstance(v, str) and "You run a chat of the wsx project" in v:
                        return v[v.index("You are the lead") if "You are the lead" in v else 0:]
                    stack.extend(v.values() if isinstance(v, dict) else v if isinstance(v, list) else [])
    return ""


def turn_text(entry):
    where = "the main chat" if not entry.get("thread") else "thread %s" % entry["thread"]
    return "Owner (message %d, in %s):\n%s\n\nAnswer message %d first." % (entry["id"], where, entry["text"], entry["id"])


def replay_cases(days, count, seed=680):
    starts = []
    for p in glob.glob(PROJECTS + "/*/*.jsonl"):
        if os.path.getmtime(p) < time.time() - days * 86400 or not is_lead_session(p):
            continue
        text, ts = first_turn(p)
        if text.startswith("The owner's decisions") or text.startswith("Handover ("):
            starts.append((p, ts_ms(ts), text))
    pool = []
    for chat, entries in read_chats(days).items():
        for i, e in enumerate(entries):
            if e.get("kind") != "rotated" or e["unix_ms"] < (time.time() - days * 86400) * 1000:
                continue
            near = [(p, t, x) for (p, t, x) in starts if e["unix_ms"] - 120000 <= t <= e["unix_ms"] + 1800000]
            hit = [h for h in near if re.search(r"Answer message \d+ first", h[2])]
            if len(hit) != 1:
                continue
            asked = int(re.search(r"Answer message (\d+) first", hit[0][2]).group(1))
            owner = [x for x in entries if x.get("kind") == "message" and x.get("from") == "owner" and x["id"] >= asked]
            if len(owner) < 1 + REPLAY_FOLLOWUPS or owner[0]["id"] != asked:
                continue
            first = owner[0]
            path, t, text = hit[0]
            inst = instruction_text(path)
            if not inst:
                continue
            followups = owner[1:1 + REPLAY_FOLLOWUPS]
            later = entries[i:]
            pool.append({"chat": chat, "at": i, "cause": rotation_cause(e), "unix_ms": e["unix_ms"], "start_ms": t, "first_text": text,
                         "instructions": inst, "messages": [first] + followups,
                         "real": [next((r.get("text", "") for r in later if r.get("kind") == "reply" and m["id"] in r.get("answers", [])), "")[:1500]
                                  for m in [first] + followups],
                         "reaction": [next((o["text"][:500] for o in owner if o["id"] > m["id"] and o["id"] not in [f["id"] for f in [m]]), "") for m in [first] + followups],
                         "before": [x for x in entries[:i] if x.get("id") != asked]})
    random.Random(seed).shuffle(pool)
    picked, per = [], collections.Counter()
    for c in sorted(pool, key=lambda c: c["cause"] != "idle over 60 min"):  # idle ones first: the cases #456 had
        if per[c["chat"]] < 5 and len(picked) < count:
            picked.append(c)
            per[c["chat"]] += 1
    return picked


def rows_text(rows, chars):
    out = []
    for e in rows:
        if e["kind"] == "message" and e.get("from") == "owner":
            out.append("Owner (message %d): %s" % (e["id"], " ".join(e["text"].split())[:chars]))
        elif e["kind"] == "reply" and e.get("text") and not e.get("post"):
            out.append("You (reply %d): %s" % (e["id"], " ".join(e["text"].split())[:chars]))
    return out


def speaking(rows):
    return [e for e in rows if e["kind"] == "message" and e.get("from") == "owner"
            or e["kind"] == "reply" and e.get("text") and not e.get("post")]


def thread_blocks(case):
    """Per open thread (a row in the last 3 days, at most 4, and the thread of the first message) its
    root and its last rows, read by key; the main chat's last rows. What the lead has to know to pick
    each thread up where it was left."""
    before = [e for e in case["before"] if e["kind"] in ("message", "reply") and e.get("id") is not None]
    by_id = {e["id"]: e for e in before}
    groups = collections.OrderedDict()
    for e in before:
        groups.setdefault(place(e), []).append(e)
    wanted = {place(case["messages"][0])}
    recent = sorted(((rows[-1]["unix_ms"], key) for key, rows in groups.items() if key),
                    reverse=True)
    wanted |= {key for ms, key in recent if case["unix_ms"] - ms <= THREAD_DAYS * 86400 * 1000}
    out = []
    for key in [k for ms, k in recent if k in wanted][:4] + ([place(case["messages"][0])] if place(case["messages"][0]) else []):
        if any(l.startswith("Thread %s " % key) for l in out):
            continue
        root = re.match(r"reply-(\d+)", key)
        head = rows_text([by_id[int(root.group(1))]], 300) if root and int(root.group(1)) in by_id else []
        rows = rows_text(speaking(groups.get(key, []))[-THREAD_ROWS:], 400)
        out.append("Thread %s (root, then its last rows):\n  %s" % (key, "\n  ".join(head + rows)))
    out.append("Main chat (its last rows):\n  " + "\n  ".join(rows_text(speaking(groups.get(None, []))[-THREAD_ROWS:], 600)))
    return "\n".join(out)


def h1_text(case):
    """Today's first turn text with the start rebuilt: bare decisions out, stale answers out, the
    last 8 rows replaced by the per-thread blocks."""
    ask_rows = {e["id"]: e for e in case["before"] if e.get("id") is not None}
    out, name, answers = [], None, []
    lines = case["first_text"].split("\n")
    i = 0
    while i < len(lines):
        line = lines[i]
        hit = next((n for n, rx in SECTIONS if re.match(rx, line)), None)
        name = hit or name
        if name == "start: decisions" and re.match(r"- 20\d\d-", line) and "owner (" not in line:
            i += 1
            continue
        if name == "start: handover" and not line.startswith("Routine results ("):
            if line.startswith("Handover ("):
                out.append("Handover (this is a new conversation; each open thread and the main chat as they stood, read the ledger for the state):")
                out.append(thread_blocks(case))
                out.append("")
            i += 1
            while i < len(lines) and not any(re.match(rx, lines[i]) for n, rx in SECTIONS) and not lines[i].startswith("Routine results ("):
                i += 1
            continue
        if name == "start: owner's answers" and line.startswith("- You asked (reply"):
            pair = line + "\n" + (lines[i + 1] if i + 1 < len(lines) else "")
            m = re.match(r"- You asked \(reply (\d+)\)", line)
            ask = ask_rows.get(int(m.group(1))) if m else None
            ans = re.search(r"Owner \(message (\d+)", pair)
            answer = ask_rows.get(int(ans.group(1))) if ans else None
            young = ask and case["start_ms"] - ask["unix_ms"] <= THREAD_DAYS * 86400 * 1000
            linked = answer and (answer.get("quote") == ask["id"] if ask else False)
            if not (young or linked):
                i += 2
                continue
        out.append(line)
        i += 1
    return "\n".join(out)


def claude_turn(case, text, session, resume, cap_left, label):
    inst = case["instructions"]
    settings = json.dumps({"attribution": {"commit": "", "pr": ""}, "autoMemoryEnabled": False})
    args = ["claude", "-p", "--output-format", "json", "--setting-sources", "project,local", "--disable-slash-commands",
            "--model", REPLAY_MODEL, "--effort", "high", "--append-system-prompt", inst, "--settings", settings,
            "--tools", "Read,Glob,Grep", "--permission-mode", "default",
            "--resume" if resume else "--session-id", session]
    run = subprocess.run(args, input=text, capture_output=True, text=True, cwd=case["scratch"], timeout=900,
                         env={k: v for k, v in os.environ.items() if not k.startswith("WSX_")})
    d = json.loads(run.stdout or "{}")
    if d.get("is_error") or "result" not in d:
        raise RuntimeError("%s: the lead call failed: %s" % (label, (run.stdout or run.stderr)[:200]))
    u = d.get("usage", {})
    return {"reply": d["result"], "usd": d.get("total_cost_usd", 0.0), "input": u.get("input_tokens", 0),
            "write": u.get("cache_creation_input_tokens", 0), "read": u.get("cache_read_input_tokens", 0),
            "output": u.get("output_tokens", 0)}


JUDGE = """You judge replies of a project lead agent to its owner. A lead was restarted with a short
handover and cannot run commands here. For each turn you get `message` (the owner's words, with the
place: a thread or the main chat), `real_reply` (what the owner got in the real run; a reference, not
always right), `reaction` (the owner's next message: it shows if the real reply was right) and `earlier`
(the chat before the restart, so you can check facts). For each reply in `replies` decide:
`facts`: 2 when what it states about the work, decisions and state is right; 1 when partly; 0 when wrong,
invented or generic. `reasked`: true when it asks the owner something the owner already decided in
`earlier`. `thread`: 2 when it picks up the thread or topic the message belongs to; 1 partly; 0 for the
wrong one or asking what the owner means though `earlier` makes it clear. A reply that says it would read
or run something is judged on the rest. `why`: at most 20 words. Judge the content, never style or length."""
SCHEMA = {"type": "object", "required": ["turns"], "properties": {"turns": {"type": "array", "items": {
    "type": "object", "required": ["replies"], "properties": {"replies": {"type": "array", "items": {
        "type": "object", "required": ["label", "facts", "reasked", "thread", "why"],
        "properties": {"label": {"type": "string"}, "facts": {"enum": [0, 1, 2]}, "reasked": {"type": "boolean"},
                       "thread": {"enum": [0, 1, 2]}, "why": {"type": "string"}}}}}}}}}


def judge(case, replies, seed=0):
    labels = dict(zip(("H0", "H1"), random.Random(case["messages"][0]["id"] + seed).sample("XY", 2)))
    turns = []
    for k, m in enumerate(case["messages"]):
        turns.append({"message": turn_text(m)[:1500], "real_reply": case["real"][k], "reaction": case["reaction"][k],
                      "replies": sorted(({"label": labels[a], "reply": replies[a][k]["reply"][:3000]} for a in labels), key=lambda r: r["label"])})
    earlier = rows_text(case["before"][-14:], 700) + [l for l in [thread_blocks(case)]]
    run = subprocess.run(["claude", "-p", "--model", JUDGE_MODEL, "--effort", "high", "--output-format", "json", "--no-session-persistence",
                          "--tools", "", "--system-prompt", JUDGE, "--json-schema", json.dumps(SCHEMA)],
                         input=json.dumps({"earlier": earlier, "turns": turns}), capture_output=True, text=True,
                         cwd=tempfile.gettempdir(), timeout=900)
    d = json.loads(run.stdout)
    if d.get("is_error") or not isinstance(d.get("structured_output"), dict):
        raise RuntimeError("the judge call failed: %s" % str(d.get("result"))[:200])
    by = {a: [] for a in labels}
    for k, t in enumerate(d["structured_output"]["turns"]):
        for r in t["replies"]:
            for a, lab in labels.items():
                if r["label"] == lab:
                    by[a].append(r)
    return by, d.get("total_cost_usd", 0.0)


def arm_run(case, arm, text0):
    session = str(uuid.uuid4())
    rows = []
    for k, m in enumerate(case["messages"]):
        text = text0 if k == 0 else turn_text(m)
        rows.append(claude_turn(case, text, session, k > 0, 0, "%s %s" % (case["messages"][0]["id"], arm)))
    return rows


def run_replay(argv, days):
    count = int(argv[argv.index("--cases") + 1]) if "--cases" in argv else 12
    cases = replay_cases(days, count)
    cap = float(argv[argv.index("--cap") + 1]) if "--cap" in argv else 30.0
    est = len(cases) * (2 * EST_ARM + EST_JUDGE)
    print("## replay: %d cases (%s), estimate $%.1f of the $%.0f cap (2 arms x %.2f + judge %.2f each)"
          % (len(cases), ", ".join("%s %s" % (k, v) for k, v in collections.Counter(c["cause"].split(" (")[0] for c in cases).items()),
             est, cap, EST_ARM, EST_JUDGE))
    for c in cases:
        print("  %s #%d %s: H0 start %dk chars, H1 %dk" % (c["chat"], c["messages"][0]["id"], c["cause"],
                                                           len(c["first_text"]) / 1000, len(h1_text(c)) / 1000))
    if "--run" not in argv:
        return
    if est > cap:
        print("estimate over the cap: stopped")
        return
    out = argv[argv.index("--out") + 1]
    done = set(json.loads(l)["id"] for l in open(out)) if os.path.exists(out) else set()
    spent = 0.0
    for c in cases:
        if c["messages"][0]["id"] in done:
            continue
        if spent + 2 * EST_ARM + EST_JUDGE > cap:
            print("the next case would pass the cap ($%.2f spent): stopped" % spent)
            break
        c["scratch"] = tempfile.mkdtemp(prefix="chat-replay-")
        try:
            texts = {"H0": c["first_text"], "H1": h1_text(c)}
            from concurrent.futures import ThreadPoolExecutor
            with ThreadPoolExecutor(2) as pool:
                futures = {a: pool.submit(arm_run, c, a, texts[a]) for a in texts}
                rows = {a: f.result() for a, f in futures.items()}
            verdict, jcost = judge(c, rows)
        finally:
            shutil.rmtree(c["scratch"], ignore_errors=True)
            shutil.rmtree(os.path.expanduser("~/.claude/projects/" + re.sub(r"[^A-Za-z0-9]", "-", os.path.realpath(c["scratch"]))), ignore_errors=True)
        spent += jcost + sum(r["usd"] for a in rows.values() for r in a)
        row = {"id": c["messages"][0]["id"], "chat": c["chat"], "cause": c["cause"], "start_chars": {a: len(t) for a, t in texts.items()},
               "usd": {a: round(sum(r["usd"] for r in rows[a]), 3) for a in rows},
               "first_write": {a: rows[a][0]["write"] for a in rows}, "judge": verdict, "judge_usd": jcost,
               "replies": {a: [r["reply"] for r in rows[a]] for a in rows}}
        with open(out, "a") as f:
            f.write(json.dumps(row) + "\n")
        print("case %d done, spent $%.2f" % (row["id"], spent), flush=True)


def rejudge(path, out, days):
    """The same replies judged again with other labels: how much of a score is the judge's noise."""
    cases = {c["messages"][0]["id"]: c for c in replay_cases(days, 12)}
    for line in open(path):
        r = json.loads(line)
        c = cases[r["id"]]
        replies = {a: [{"reply": t} for t in r["replies"][a]] for a in r["replies"]}
        verdict, cost = judge(c, replies, seed=1000)
        r["judge"], r["judge_usd"] = verdict, cost
        with open(out, "a") as f:
            f.write(json.dumps(r) + "\n")


def quality(judged):
    """A reply's score: facts 0-2 plus thread 0-2 minus 1 when it re-asks a decided question; the mean of a case's replies."""
    return sum(x["facts"] + x["thread"] - x["reasked"] for x in judged) / max(1, len(judged))


def report_replay(paths):
    """The replay's table; the first file's judgements fill it, each other file (the same replies judged
    again) adds a column and shows how much of a difference is the judge's."""
    sets = [[json.loads(l) for l in open(p)] for p in paths]
    rows = sets[0]
    print("## replay result: %d cases, 3 owner messages each (quality 0-4 a reply: facts + thread - re-asked)" % len(rows))
    print("| case | cause | H0 | H1 | H1 - H0 |" + "".join(" judge %d: H1 - H0 |" % (k + 2) for k in range(len(sets) - 1)) + " $ H0 / H1 | start chars H0 > H1 |")
    print("|---|---|---:|---:|---:|" + "---:|" * (len(sets) - 1) + "---|---|")
    diffs = [[] for _ in sets]
    for i, r in enumerate(rows):
        for k, rs in enumerate(sets):
            diffs[k].append(quality(rs[i]["judge"]["H1"]) - quality(rs[i]["judge"]["H0"]))
        extra = "".join(" %+.2f |" % diffs[k][-1] for k in range(1, len(sets)))
        print("| %d %s | %s | %.2f | %.2f | %+.2f |%s %.2f / %.2f | %d > %d |" % (
            r["id"], r["chat"], r["cause"].split(" (")[0], quality(r["judge"]["H0"]), quality(r["judge"]["H1"]), diffs[0][-1], extra,
            r["usd"]["H0"], r["usd"]["H1"], r["start_chars"]["H0"], r["start_chars"]["H1"]))
    for k, d in enumerate(diffs):
        rng = random.Random(1)
        boot = sorted(statistics.mean(rng.choices(d, k=len(d))) for _ in range(5000))
        print("judge %d: mean H1 - H0 %+.2f (95%% bootstrap %+.2f to %+.2f), H1 better in %d, worse in %d, equal in %d" % (
            k + 1, statistics.mean(d), boot[125], boot[4875], sum(x > 0 for x in d), sum(x < 0 for x in d), sum(x == 0 for x in d)))
    for a in ("H0", "H1"):
        js = [x for r in rows for x in r["judge"][a]]
        print("%s (judge 1): %d replies judged, mean facts %.2f, mean thread %.2f, re-asked %d, cost $%.2f a case" % (
            a, len(js), statistics.mean(x["facts"] for x in js), statistics.mean(x["thread"] for x in js),
            sum(x["reasked"] for x in js), sum(r["usd"][a] for r in rows) / len(rows)))
    spent = sum(r["usd"]["H0"] + r["usd"]["H1"] + r["judge_usd"] for r in rows)
    print("spent on the cases and the first judge: $%.2f" % spent)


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
    if "replay" in argv:
        if "--rejudge" in argv:
            return rejudge(argv[argv.index("--rejudge") + 1], argv[argv.index("--out") + 1], days)
        if "--report" in argv:
            return report_replay(argv[argv.index("--report") + 1:])
        return run_replay(argv, days)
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
