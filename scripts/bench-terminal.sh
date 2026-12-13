#!/usr/bin/env bash
# The terminal hot-path benchmark (docs/design/hot-paths/README.md): wsxd CPU time of the PTY to
# stream path in a release build, throughput, many panes and idle, each against a saved baseline.
#   scripts/bench-terminal.sh baseline            build and keep this tree as the baseline
#   scripts/bench-terminal.sh [bench-terminal.py options]   build, then run new against baseline
# It needs a PTY and a Unix socket; both work in the task boundary. Everything lives in .work/bench.
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
BENCH="$REPO/.work/bench"
mkdir -p "$BENCH/baseline"

(cd "$REPO" && cargo build -q --release -p wsx -p wsx-daemon)

if [ "${1:-}" = baseline ]; then
  cp "$REPO/target/release/wsx" "$REPO/target/release/wsxd" "$BENCH/baseline/"
  echo "baseline saved: $(git -C "$REPO" rev-parse --short HEAD)"
  exit 0
fi

builds=(--build "new=$REPO/target/release")
[ -x "$BENCH/baseline/wsxd" ] && builds=(--build "base=$BENCH/baseline" "${builds[@]}")
exec python3 -B "$REPO/scripts/bench-terminal.py" "${builds[@]}" "$@"
