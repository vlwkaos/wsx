#!/bin/sh
# Render a plist template of this folder for the owner:
#   render.sh <template> <user> <home> <live> <site> <path>
# ref: docs/design/boot-without-login.md
set -eu
lang=${LANG:-en_US.UTF-8}
for value in "$2" "$3" "$4" "$5" "$6" "$lang"; do
  case $value in *[\&\<\>\|\\]*) echo "render.sh: refusing a value with & < > | or \\: $value" >&2; exit 1 ;; esac
done
sed -e "s|@USER@|$2|g" -e "s|@HOME@|$3|g" -e "s|@LIVE@|$4|g" -e "s|@SITE@|$5|g" \
  -e "s|@PATH@|$6|g" -e "s|@LANG@|$lang|g" "$1"
