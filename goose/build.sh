#!/usr/bin/env bash
# goose/build.sh <program> [--debug]
# Builds a Goose program of wsx with the compiler pinned in goose.lock and prints the path of the
# executable (the last line). No cargo: Goose code is built here only. Programs:
#   wsx-run   the routine run supervisor (goose/wsx-run)
#   trap      a test program that traps (goose/tests)
# Env: WSX_GOOSE_HOME  where the compiler is kept (default <repo>/.work/goose)
#      WSX_GOOSE_OUT   where executables go (default <repo>/target/goose)
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
KEEP=${WSX_GOOSE_HOME:-"$ROOT/.work/goose"}
OUT=${WSX_GOOSE_OUT:-"$ROOT/target/goose"}
PROGRAM=${1:?usage: goose/build.sh <wsx-run|trap> [--debug]}
MODE=release
FLAGS=()
if [[ ${2:-} == --debug ]]; then MODE=debug; FLAGS=(--debug); fi

case "$PROGRAM" in
  wsx-run) SOURCE="$HERE/wsx-run/wsx_run.goose" ;;
  trap) SOURCE="$HERE/tests/trap.goose" ;;
  *) echo "goose/build.sh: unknown program $PROGRAM" >&2; exit 2 ;;
esac

VERSION=$(awk '$1 == "version" { print $2 }' "$HERE/goose.lock")
BASE=$(awk '$1 == "source" { print $2 }' "$HERE/goose.lock")
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) PLATFORM=macos-arm64 ;;
  Darwin-x86_64) PLATFORM=macos-x64 ;;
  Linux-x86_64) PLATFORM=linux-x64 ;;
  *) echo "goose/build.sh: no Goose compiler for $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac
ASSET="goose-$VERSION-$PLATFORM.tar.gz"
WANT=$(awk -v asset="$ASSET" '$1 == "sha256" && $2 == asset { print $3 }' "$HERE/goose.lock")
[[ -n $WANT ]] || { echo "goose/build.sh: goose.lock has no hash for $ASSET" >&2; exit 1; }

mkdir -p "$KEEP" "$OUT/$MODE"
# One build at a time: tests start this script from several processes. A kernel lock on fd 9
# lasts as long as the process holds that descriptor, SIGKILL included, so a killed build never
# leaves the lock behind (macOS has no `flock` binary; perl ships on macOS and Linux).
exec 9>"$KEEP/build.lock"
perl -MFcntl=:flock -e 'open(my $f, ">&=", 9) or die "fd 9: $!"; flock($f, LOCK_EX) or die "flock: $!"'

COMPILER="$KEEP/$VERSION/$ASSET.dir/goose-$VERSION-$PLATFORM/goose"
if [[ ! -x $COMPILER ]]; then
  rm -rf "$KEEP/$VERSION"
  mkdir -p "$KEEP/$VERSION/fetch"
  curl -fsSL --retry 3 -o "$KEEP/$VERSION/fetch/$ASSET" "$BASE/$VERSION/$ASSET"
  GOT=$(shasum -a 256 "$KEEP/$VERSION/fetch/$ASSET" | awk '{ print $1 }')
  if [[ $GOT != "$WANT" ]]; then
    echo "goose/build.sh: $ASSET has sha256 $GOT, goose.lock pins $WANT" >&2
    rm -rf "$KEEP/$VERSION"
    exit 1
  fi
  mkdir -p "$KEEP/$VERSION/$ASSET.dir"
  tar -xzf "$KEEP/$VERSION/fetch/$ASSET" -C "$KEEP/$VERSION/$ASSET.dir"
  rm -rf "$KEEP/$VERSION/fetch"
fi

TARGET="$OUT/$MODE/$PROGRAM"
if [[ ! -x $TARGET || -n $(find "$HERE" -type f \( -name '*.goose' -o -name '*.h' -o -name '*.build' -o -name goose.lock \) -newer "$TARGET" -print -quit) ]]; then
  GOOSE_HOME="$KEEP/home" "$COMPILER" build ${FLAGS[@]+"${FLAGS[@]}"} "$SOURCE" -o "$TARGET" >&2
fi
echo "$TARGET"
