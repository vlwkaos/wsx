#!/usr/bin/env bash
# Read bench, one script with a case per area: what each read path of the web server, the CLI, wsxd and
# the TUI costs, on the startup bench's isolated state (19 projects, chats padded to the sizes of the
# owner's real chat logs, 3 tasks, 30 shell sessions), and each wsx-core reader in isolation, in process,
# on that state and (read-only) on the owner's real one. `scripts/io-census.py` is its static half. A
# bench, never a test; it calls no model.
#   scripts/bench-reads.sh [runs]       print the tables as JSON (also to $B/reads.json)
#   scripts/bench-reads.sh stop|reset   as bench-startup.sh
# Needs `cargo build --release -p wsx -p wsx-daemon` and python3.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
B="$REPO/.work/bench"
BIN="${WSX_BENCH_BIN:-$REPO/target/release}"
PORT="${WSX_BENCH_PORT:-4698}"
SITE_PORT=$((PORT - 2))
case "${1:-}" in stop | reset) exec "$REPO/scripts/bench-startup.sh" "$1" ;; esac
RUNS="${1:-15}"
unset WSX_PANE_ID WSX_TASK_BROKER WSX_TASK_ACTOR WSX_AGENT_TREE
REAL_HOME_ENV=("-u" WSX_HOME "-u" WSX_SOCKET)

# ^ A `git` in front of the real one logs each call: the count of git subprocesses a path starts, with no code in wsx.
mkdir -p "$B/shim"
printf '#!/bin/sh\necho "$*" >>"$WSX_BENCH_GIT_LOG"\nexec %s "$@"\n' "$(command -v git)" >"$B/shim/git"
chmod +x "$B/shim/git"
export WSX_BENCH_GIT_LOG="$B/git-calls.log" PATH="$B/shim:$PATH"
"$REPO/scripts/bench-startup.sh" stop >/dev/null
"$REPO/scripts/bench-startup.sh" start >/dev/null
export WSX_HOME="$B" WSX_SOCKET="$B/state/wsx.sock" WSX_DAEMON_BIN="$BIN/wsxd" PATH="$BIN:$PATH"
code="$("$BIN/wsx" web pair bench | grep -Eo '[A-Z0-9]{5}-[A-Z0-9]{5}' | head -1)"
(cd "$REPO" && cargo build --release -q -p wsx-core --example bench_reads)
EX="$REPO/target/release/examples/bench_reads"
export BENCH_REPO="$REPO"
# ^ First without the sessions the python half creates, on a fresh state: wsxd's snapshot at 0 sessions.
BENCH_SCAN=1 "$EX" 5 >"$B/reads.state-bench-before-sessions.json"
python3 -B "$REPO/scripts/bench-reads.py" "$B" "$BIN/wsx" "$SITE_PORT" "$PORT" "$code" "$RUNS" >"$B/reads.web.json"
"$EX" "$RUNS" >"$B/reads.state-bench.json"
# ^ The owner's real state, read-only: the example calls readers only. Without WSX_HOME it reads the real store.
env "${REAL_HOME_ENV[@]}" "$EX" "$RUNS" >"$B/reads.state-real.json" 2>/dev/null || echo '{"error":"real state unreadable here"}' >"$B/reads.state-real.json"
python3 -B - "$B" <<'PY' | tee "$B/reads.json"
import json, sys
b = sys.argv[1]
print(json.dumps({k: json.load(open(f"{b}/reads.{k}.json")) for k in ("web", "state-bench-before-sessions", "state-bench", "state-real")}, indent=1))
PY
