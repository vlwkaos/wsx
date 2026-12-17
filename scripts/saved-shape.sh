#!/bin/sh
# The saved shape of a file changed (a `saved_golden` test failed): keep the old shape as a folder
# every owner's test still opens, then write the current one again from the samples. Only a crate
# whose `current` no longer equals its samples is moved. ref: docs/saved-formats.md
set -eu
cd "$(git rev-parse --show-toplevel)"
short=$(git rev-parse --short "$(git merge-base HEAD main)")
golden='test(the_samples_are_the_committed_current_shape)'
for corpus in crates/*/tests/saved; do
  [ -d "$corpus/current" ] || continue
  crate=$(basename "$(dirname "$(dirname "$corpus")")")
  cargo nextest run -p "$crate" --locked -E "$golden" >/dev/null 2>&1 && continue
  # ^ A second change on the same base keeps the folder the first one made.
  [ -d "$corpus/$short" ] || cp -R "$corpus/current" "$corpus/$short"
  SAVED_WRITE=1 cargo nextest run -p "$crate" --locked -E "$golden" >/dev/null
  echo "$corpus: $short keeps the old shape of main, current is written again"
done
