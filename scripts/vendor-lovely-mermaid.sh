#!/bin/sh
# Rebuilds crates/wsx-mermaid/lovely-mermaid from the pinned npm tarball: the package's built
# JavaScript and its LICENSE, unchanged. After a version bump: change MODULES in
# crates/wsx-mermaid/src/lib.rs if files came or went, THIRD-PARTY-NOTICES.md, and rewrite the
# golden drawings (crates/wsx-mermaid/tests/golden.mjs).
set -eu

VERSION=0.3.3
SHA512='EMLJS934qwt2MLO/a5o+T/89HGbuXZPwmCpHIhHO+DVrm+y5tHlEHgpZzlC2o4yW/rFPHRFO9xSMafzqH4wH5A=='

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/crates/wsx-mermaid/lovely-mermaid"
work=$(mktemp -d "${TMPDIR:-/tmp}/vendor-lovely-mermaid.XXXXXX")
trap 'rm -rf "$work"' EXIT

curl -fsS -o "$work/package.tgz" "https://registry.npmjs.org/lovely-mermaid/-/lovely-mermaid-$VERSION.tgz"
actual=$(openssl dgst -sha512 -binary "$work/package.tgz" | base64 | tr -d '\n')
if [ "$actual" != "$SHA512" ]; then
    echo "vendor-lovely-mermaid: lovely-mermaid@$VERSION does not match its pinned sha512" >&2
    exit 1
fi
tar -xzf "$work/package.tgz" -C "$work"

rm -rf "$out"
mkdir -p "$out/diagrams"
cp "$work"/package/dist/*.js "$out/"
cp "$work"/package/dist/diagrams/*.js "$out/diagrams/"
cp "$work/package/LICENSE" "$out/LICENSE"
