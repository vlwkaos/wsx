#!/bin/sh
# Signs a binary with a fixed identifier and a fixed designated requirement, so every build has
# the same `codesign -d -r-` and macOS keeps the privacy grants (Full Disk Access, Removable
# Volumes) and keychain approvals the owner gave the program. A linker's ad-hoc signature has
# `cdhash` as its requirement, a hash of the build: every deploy would drop them.
#   scripts/codesign-local.sh <identifier> <binary>      e.g. dev.wsx.wsxd, a copy of wsxd
# Still an ad-hoc signature, not a certificate: a self-signed code-signing identity only signs
# once the user has trusted it (`security add-trusted-cert` asks for the owner's approval, and
# without it codesign says "no identity found", CSSMERR_TP_NOT_TRUSTED), and a deploy has no
# owner to ask. No team ID, no Apple account. docs/web-deploy.md "Privacy grants for wsxd".
set -eu
[ $# -eq 2 ] || { echo "usage: codesign-local.sh <identifier> <binary>" >&2; exit 2; }
identifier=$1
codesign --force --sign - --identifier "$identifier" \
  --requirements "=designated => identifier \"$identifier\"" "$2"
