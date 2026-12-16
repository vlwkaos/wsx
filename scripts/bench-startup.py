"""TUI half of scripts/bench-startup.sh: `wsx chat` (or `BENCH_TUI_ARGS`: empty for the session mode) from exec to the first frame, and to the frame that
holds Home's rows, on a PTY. A bench, never a test (AGENTS.md "Test placement").
  python3 scripts/bench-startup.py <wsx> <cwd> <project name to wait for> [runs]
"""
import json
import os
import statistics
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from tui_pty import TuiPty  # noqa: E402

wsx, cwd, wanted = sys.argv[1:4]
runs = int(sys.argv[4]) if len(sys.argv) > 4 else 5
SILENT = bool(os.environ.get("BENCH_TERMINAL_SILENT"))  # a terminal that never answers: wsx's 150 ms wait shows
env = {k: v for k, v in os.environ.items() if k != "WSX_PANE_ID"}


def once():
    start = time.monotonic()
    tui = TuiPty([wsx] + os.environ.get("BENCH_TUI_ARGS", "chat").split(), cwd, env, rows=50, cols=120)
    first = rows = None
    answered = False
    try:
        while time.monotonic() - start < 15:
            if first is None and tui.raw:
                first = time.monotonic() - start
            # A real terminal answers the device-attributes probe (`ESC [ c`) at once; wsx waits up to
            # 150 ms for it before its first frame, so a silent PTY would measure that wait.
            if not answered and not SILENT and b"\x1b[c" in tui.raw:
                answered = True
                tui.send(b"\x1b[?62;c")
            # Home's rows: a chat row names its project (the seeded ones are bench-NN) under a header row.
            if first is not None and wanted in tui.text():
                rows = time.monotonic() - start
                break
            time.sleep(0.002)
    finally:
        try:
            tui.send("q")
        except OSError:
            pass
        time.sleep(0.2)
        tui.proc.kill()
        tui.proc.wait()
    return first, rows


once()  # the first run after a daemon start is not the usual one
firsts, rowss = zip(*[once() for _ in range(runs)])
ms = lambda values: [round(v * 1000) for v in values if v is not None]
print(json.dumps({"first_byte_ms": ms(firsts), "rows_ms": ms(rowss),
                  "median_first_ms": statistics.median(ms(firsts)), "median_rows_ms": statistics.median(ms(rowss)) if ms(rowss) else None}))
