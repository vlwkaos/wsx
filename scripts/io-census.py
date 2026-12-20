"""Static I/O census of the Rust sources: which functions read or run something, and which of them also hold
logic. A reading aid for docs/design/io-layers.md and the base of its guard test, not a proof: a marker is a
name pattern, a function is a `fn` to its closing brace, and a callee's I/O is not followed. Test code and
files under tests/ are skipped. Python 3.9 compatible.
  python3 scripts/io-census.py [--json]     one table per area; the biggest mixed functions per area
"""
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
AREAS = [  # (area, path prefixes)
    ("core: task (store, view, status, needs, ledger, report, chats, chat host)", ["crates/wsx-core/src/task/"]),
    ("core: git, ops, stale, project_search, cache, panel, process", [
        "crates/wsx-core/src/git/", "crates/wsx-core/src/ops.rs", "crates/wsx-core/src/stale.rs",
        "crates/wsx-core/src/project_search.rs", "crates/wsx-core/src/cache.rs", "crates/wsx-core/src/panel.rs",
        "crates/wsx-core/src/process.rs", "crates/wsx-core/src/folders.rs"]),
    ("core: memory, routine, integration, config, secret, media", [
        "crates/wsx-core/src/memory/", "crates/wsx-core/src/routine/", "crates/wsx-core/src/integration/",
        "crates/wsx-core/src/config/", "crates/wsx-core/src/secret/", "crates/wsx-core/src/media_store.rs",
        "crates/wsx-core/src/hooks.rs", "crates/wsx-core/src/fs_util.rs"]),
    ("core: runtime client and protocol", ["crates/wsx-core/src/runtime/"]),
    ("web server (routes, events, site, tasks, usage)", ["crates/wsx-web/src/"]),
    ("TUI: render (ui/), chat views", ["crates/wsx/src/ui/", "crates/wsx/src/chat_view.rs", "crates/wsx/src/home.rs",
                                       "crates/wsx/src/project_chat.rs", "crates/wsx/src/chat_areas.rs"]),
    ("TUI: app, input, refresh (session and chat mode)", ["crates/wsx/src/app", "crates/wsx/src/event.rs",
                                                          "crates/wsx/src/refresh.rs", "crates/wsx/src/follow.rs",
                                                          "crates/wsx/src/tui.rs", "crates/wsx/src/attach.rs",
                                                          "crates/wsx/src/search.rs", "crates/wsx/src/review.rs"]),
    ("task host and worker commands (wsx/src/task)", ["crates/wsx/src/project/"]),
    ("CLI (wsx/src/cli)", ["crates/wsx/src/cli"]),
    ("wsxd (non-terminal: state, exchanges, scanners, dispatch)", ["crates/wsx-daemon/src/"]),
]
KINDS = {
    "fs": re.compile(r"\b(std::fs::|fs::(read|write|metadata|symlink_metadata|read_dir|read_to_string|create_dir|remove|rename|copy|canonicalize|File)|File::(open|create)|OpenOptions|read_to_string|read_dir\(|read_bounded|write_atomic|\.read_log|\.read_tail|\.read_record|read_back|read_approvals|project_tasks|fs_util::)"),
    "proc": re.compile(r"(Command::new|git_cmd\(|git_read\(|output_with_timeout|run_clearing_stale_lock|\.spawn\(\)|spawn_detached|lsof|\.output\(\))"),
    "sock": re.compile(r"(Client::(new|local)|\.call\(&|call_socket|UnixStream|TcpStream|chat::snapshot|Request::)"),
}
FN = re.compile(r"^\s*(pub(\([a-z:]+\))?\s+)?(async\s+)?(unsafe\s+)?fn\s+([a-z_0-9A-Z]+)")


def files():
    for base, _, names in os.walk(os.path.join(ROOT, "crates")):
        rel = os.path.relpath(base, ROOT)
        if "/tests" in rel or rel.endswith("/tests") or "/vendor" in rel or "/examples" in rel or "node_modules" in rel:
            continue
        for name in names:
            if name.endswith(".rs") and not name.endswith("_tests.rs") and name != "tests.rs":
                yield os.path.join(rel, name)


def functions(path):
    lines = open(os.path.join(ROOT, path), errors="replace").read().split("\n")
    # ^ Code after `#[cfg(test)]` at column 0 is test code.
    cut = next((i for i, l in enumerate(lines) if l.startswith("#[cfg(test)]")), len(lines))
    lines = lines[:cut]
    out, i = [], 0
    while i < len(lines):
        m = FN.match(lines[i])
        if not m:
            i += 1
            continue
        depth, j, started = 0, i, False
        while j < len(lines):
            depth += lines[j].count("{") - lines[j].count("}")
            started = started or "{" in lines[j]
            if started and depth <= 0:
                break
            if not started and lines[j].rstrip().endswith(";"):
                break
            j += 1
        body = lines[i:j + 1]
        code = [l for l in body if l.strip() and not l.strip().startswith("//")]
        kinds = {k: sum(len(p.findall(l)) for l in code) for k, p in KINDS.items()}
        out.append({"name": m.group(5), "line": i + 1, "lines": len(code), "io": {k: v for k, v in kinds.items() if v}})
        i = j + 1 if started else i + 1
    return out


def main():
    table = {}
    for path in sorted(files()):
        area = next((a for a, prefixes in AREAS if any(path.startswith(p) for p in prefixes)), None)
        if area is None:
            continue
        for fn in functions(path):
            table.setdefault(area, []).append(dict(fn, file=path))
    report = []
    for area, _ in AREAS:
        fns = table.get(area, [])
        io = [f for f in fns if f["io"]]
        # ^ Mixed: reads something and holds more logic than the read itself (at least 25 code lines).
        mixed = [f for f in io if f["lines"] >= 25]
        kinds = {k: sum(f["io"].get(k, 0) for f in fns) for k in KINDS}
        lines_all = sum(f["lines"] for f in fns)
        lines_io = sum(f["lines"] for f in io)
        report.append({
            "area": area, "functions": len(fns), "with_io": len(io), "mixed_25_lines": len(mixed),
            "io_sites": kinds, "code_lines": lines_all, "lines_in_io_functions": lines_io,
            "biggest_mixed": [f"{f['file'].replace('crates/', '')}:{f['line']} {f['name']} ({f['lines']} lines, io {sum(f['io'].values())})"
                              for f in sorted(mixed, key=lambda f: -f["lines"] * sum(f["io"].values()))[:6]],
        })
    if "--json" in sys.argv:
        print(json.dumps(report, indent=1))
        return
    print(f"{'area':<75}{'fns':>6}{'w/ io':>7}{'mixed':>7}{'fs':>6}{'proc':>6}{'sock':>6}{'%lines in io fns':>18}")
    for r in report:
        pct = 100 * r["lines_in_io_functions"] // max(1, r["code_lines"])
        print(f"{r['area'][:74]:<75}{r['functions']:>6}{r['with_io']:>7}{r['mixed_25_lines']:>7}"
              f"{r['io_sites']['fs']:>6}{r['io_sites']['proc']:>6}{r['io_sites']['sock']:>6}{pct:>17}%")
    for r in report:
        print("\n" + r["area"])
        for line in r["biggest_mixed"]:
            print("  " + line)


main()
