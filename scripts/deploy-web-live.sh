#!/bin/sh
# tasks.deploy.command for wsx: put this commit's wsx on the hosted web site that runs from
# <main checkout>/.work/web-live under pm2 app wsx-web (docs/tasks.md "Deploy and release").
# `wsx project deploy` runs it in a temporary copy of one default-branch commit.
# Back to the previous build:  mv .work/web-live/wsx.previous .work/web-live/wsx && pm2 restart wsx-web
set -eu
main=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
live="$main/.work/web-live"
test -x "$live/wsx" || { echo "no live site at $live" >&2; exit 1; }
command -v pm2 >/dev/null || { echo "pm2 is not on PATH" >&2; exit 1; }
command -v tmux >/dev/null || { echo "tmux is not on PATH (scripts/test-terminal-context.py needs it)" >&2; exit 1; }

# ^ The whole output goes to $live/deploy.log (the run before stays as deploy.log.1) and to wsx,
# which keeps only its tail. The script runs again under tee; its exit goes through a file
# because sh has no pipefail.
if [ -z "${WSX_DEPLOY_LOGGED:-}" ]; then
  [ -f "$live/deploy.log" ] && mv "$live/deploy.log" "$live/deploy.log.1"
  status="$live/deploy.status"
  { code=0; WSX_DEPLOY_LOGGED=1 sh "$0" 2>&1 || code=$?; echo "$code" >"$status"; } | tee "$live/deploy.log"
  code=$(cat "$status"); rm -f "$status"
  exit "$code"
fi
step=start
step() { step=$1; echo "== deploy step: $1 ($(date '+%H:%M:%S'))"; }
trap 'code=$?; [ $code -eq 0 ] || echo "deploy failed at step: $step (exit $code); full output in $live/deploy.log"' EXIT

# ^ The deploy gate is the PTY and stream smoke test, the live handoff scenario, and the
# `tasks.scenarios` that the default branch's change since the last good deploy touches: a land
# that breaks main is caught once here, not by each task after it (docs/tasks.md "Deploy and release").
step "debug build"
cargo build --locked -p wsx -p wsx-daemon
here=$(pwd)
since=$(cd "$main" && "$here/target/debug/wsx" project deployed --json \
  | python3 -c 'import json, sys; print((json.load(sys.stdin).get("deploy") or {}).get("commit") or "")')
# ^ An assignment keeps its command's exit, so a failed listing stops the deploy (set -e).
touched=$("$here/target/debug/wsx" task touched-scenarios --since "$since")
# ^ `smoke` is runtime-smoke.py, which the gate runs anyway.
touched=$(printf '%s\n' "$touched" | grep -v '^smoke	' || true)
echo "end-to-end tests touched since ${since:-no good deploy}: $(printf '%s\n' "$touched" | cut -f1 | tr '\n' ' ')"
# ^ The gate holds the host-wide scenario test slot once, for every step, and goes before every
# task round (`wsx task slot`, Priority::Deploy): a second queue entry for the handoff sat behind
# task rounds until the 2 h timeout. A `wsx task slot` inside the steps runs at once, as the slot is held.
step "gate: runtime-smoke.py, test-terminal-context.py, touched end-to-end tests"
target/debug/wsx task slot sh -c 'python3 -B scripts/runtime-smoke.py && sh scripts/terminal-context-check.sh &&
  printf "%s\n" "$1" | while IFS="	" read -r name command; do
    [ -n "$name" ] || continue; echo "== end-to-end: $name"; sh -c "$command" </dev/null || exit 1
  done' gate "$touched"
step "release build"
cargo build --release --locked -p wsx -p wsx-daemon
# ^ wsxd sits next to wsx so the web build and the daemon it hands off to stay one revision.
step install
cp target/release/wsxd "$live/wsxd.new"
mv "$live/wsxd.new" "$live/wsxd"
cp target/release/wsx "$live/wsx.new"
# ^ Replace, never overwrite in place: hosts exec the new file. The rename over wsx is atomic, so
# the path never goes missing (a host or `wsx task new` that starts then finds a file to run).
rm -f "$live/wsx.previous"
ln "$live/wsx" "$live/wsx.previous"
mv "$live/wsx.new" "$live/wsx"
echo "installed ${WSX_DEPLOY_COMMIT:-this commit} at $live/wsx"

# ^ The deploy may run under the web server itself (an approval tapped in the web client), and pm2
# kills the app's process tree on restart. Restart once `wsx project deploy` has recorded the deploy
# and removed this temporary copy (at most 120 s), from a process outside that tree.
copy=$(pwd)
log="$live/restart.log"
# ^ cd out first: pm2 (node) exits with ENOENT when its working directory, this copy, is gone.
cd "$live"
nohup sh -c 'i=0; while [ -d "$1" ] && [ $i -lt 120 ]; do sleep 1; i=$((i+1)); done
  date; echo "copy gone after ${i}s"; pm2 restart wsx-web; echo "pm2 exit $?"' \
  restart "$copy" >"$log" 2>&1 </dev/null &
echo "wsx-web restarts after the deploy is recorded; see $log"

# ^ wsx-web never replaces wsxd, and a client replaces it only for a newer daemon revision, so the
# deploy hands off itself and fails with the daemon's reason when the live wsxd stays on an older
# build (docs/daemon-live-upgrade.md "Restart and stop"). A wsxd from before the live-pane rule
# refuses for its exited panes: --close-exited closes those sessions once and asks again. The unset
# env is the web server's (switch.sh). The log shows the closed count, the pid and the ptmx fds.
step "wsxd handoff"
wsxd_fds() {
  sock=$(env -u XDG_STATE_HOME -u WSX_SOCKET "$live/wsx" daemon status | sed -n 's/^Socket: //p')
  pid=$(lsof -a -c wsxd -U -Fpn 2>/dev/null | awk -v s="$sock" '/^p/{p=substr($0,2)} index($0,"n" s)==1 {print p; exit}')
  echo "wsxd $1: pid ${pid:-unknown}, $([ -n "$pid" ] && lsof -p "$pid" 2>/dev/null | grep -c ptmx || echo unknown) ptmx fds"
}
wsxd_fds before
env -u XDG_STATE_HOME -u WSX_SOCKET "$live/wsx" daemon restart --if-needed --close-exited
wsxd_fds after
