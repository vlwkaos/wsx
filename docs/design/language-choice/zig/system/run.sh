#!/bin/sh
# Builds and runs the five system programs. Usage: sh run.sh <scratch folder> <repo root>
# Prints each program's output and `<name>: exit <code>`; the repo root holds vendor/libghostty-vt
# with its built zig-out/lib/libghostty-vt.a.
here=$(cd "$(dirname "$0")" && pwd)
scratch=$1; repo=$2; mkdir -p "$scratch"; cd "$scratch" || exit 1
export ZIG_GLOBAL_CACHE_DIR=$scratch/g ZIG_LOCAL_CACHE_DIR=$scratch/l TZ=UTC
vt=$repo/vendor/libghostty-vt
run() { name=$1; shift; echo "== $name"; zig build-exe "$here/$name.zig" "$@" -femit-bin="$scratch/$name" 2>&1 | head -5; "$scratch/$name" 2>&1; echo "$name: exit $?"; }
run ghostty_pty -I "$vt/include" "$vt/zig-out/lib/libghostty-vt.a" -lc
run spawn_disclaim -lc
run hello_server -lc
run peer_token -lc -lbsm
run fd_pass -lc
