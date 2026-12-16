#!/bin/sh
# Proof of `wsx daemon adopt` against an isolated wsxd: run from the repository after
# `cargo build -p wsx -p wsx-daemon`, with the pid of a user service (pgrep -x cfprefsd):
#   sh docs/design/boot-without-login/adopt-proof.sh <pid>
set -u
repo=$(pwd); s=/tmp/wsxa$$; mkdir -m 700 $s; mkdir -m 700 -p $s/home $s/state $s/state/wsx
export HOME=$s/home XDG_STATE_HOME=$s/state WSX_SOCKET=$s/d.sock WSX_DAEMON_BIN=$repo/target/debug/wsxd
unset WSX_HOME WSX_PANE_ID wsx_owner WSX_TASK_BROKER
wsx=$repo/target/debug/wsx
st() { $wsx daemon status --json | python3 -c 'import json,sys; d=json.load(sys.stdin); l=d.get("lifecycle") or {}; print("epoch", l.get("epoch"), "context", l.get("launch_context"))'; }
echo "== start wsxd under a dead bootstrap (bsexec into cfprefsd $1)"
launchctl bsexec "$1" "$WSX_DAEMON_BIN" >/dev/null 2>$s/d1.log &
i=0; while [ ! -S $WSX_SOCKET ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done
sleep 0.5; st
echo "== adopt under the same dead bootstrap: must keep"
launchctl bsexec "$1" $wsx daemon adopt; echo "exit $?"; st
echo "== adopt from this shell"
$wsx daemon adopt; echo "exit $?"; st
echo "== adopt again: kept"
$wsx daemon adopt; echo "exit $?"
echo "== adopt under the dead bootstrap now: kept"
launchctl bsexec "$1" $wsx daemon adopt; echo "exit $?"
$wsx daemon stop --force >/dev/null 2>&1; echo "stopped: $?"
wait; rm -rf $s
