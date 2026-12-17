#!/bin/sh
# Builds each wrong program in Debug, ReleaseSafe and ReleaseFast, runs it, and prints one line each:
#   <program> <mode>: <compile error | exit code or signal | survived line>
# A program is run alone and, with an argument ("crowded"), with 512 other blocks live. The two
# races (01*) run three times each, and with ThreadSanitizer (-fsanitize-thread).
# Usage: sh run.sh <scratch folder, empty or new>
here=$(cd "$(dirname "$0")" && pwd)
scratch=$1; mkdir -p "$scratch"; cd "$scratch" || exit 1
export ZIG_GLOBAL_CACHE_DIR=$scratch/g ZIG_LOCAL_CACHE_DIR=$scratch/l
try() { # name mode extra-flags
  name=$1; mode=$2; shift 2; args=${ARGS:-}
  if ! zig build-exe "$here/$name.zig" -O "$mode" "$@" -femit-bin="$scratch/$name-$mode" 2> "$scratch/err"; then
    echo "$name $mode ${ARGS:+crowded }$*: COMPILE ERROR: $(grep -m1 'error:' "$scratch/err" | sed 's/.*error: //')"; return
  fi
  "$scratch/$name-$mode" $args > "$scratch/out" 2>&1 < /dev/null; code=$?
  echo "$name $mode ${ARGS:+crowded }$*: exit $code: $(grep -m1 -i 'survived\|panic\|overflow\|out of bounds\|double\|invalid\|reached\|attempt\|ThreadSanitizer\|segmentation\|corrupt\|cast' "$scratch/out" | cut -c1-110)"
}
for f in "$here"/[0-9]*.zig; do
  name=$(basename "$f" .zig)
  for mode in Debug ReleaseSafe ReleaseFast; do
    case $name in
      01*) for i in 1 2 3; do try $name $mode; done ;;
      *) try $name $mode; (ARGS=crowded; try $name $mode) ;;
    esac
  done
done
for name in 01_race_table 01b_race_counters; do for i in 1 2 3; do try $name Debug -fsanitize-thread; done; done
clang -fsanitize=thread -g "$here/tsan_check.c" -o "$scratch/tsan_check" && "$scratch/tsan_check" > "$scratch/out" 2>&1; echo "tsan_check.c (clang, C): exit $?: $(head -c 100 "$scratch/out")"
