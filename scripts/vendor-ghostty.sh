#!/bin/sh
# Rebuilds vendor/libghostty-vt from an unpacked upstream source dist, pruned to what the
# libghostty-vt build reads. The pin is in vendor/libghostty-vt.vendor.json.
#   scripts/vendor-ghostty.sh <unpacked-source-dir>
# Kept: every source file Zig lists as an input in its cache manifests, for each target of
# crates/wsx-terminal/build.rs, plus include/ (installed headers), VERSION, every LICENSE
# file, pkg/README.md (the license of pkg/) and the pkg/ build.zig and build.zig.zon files
# (Zig loads those path packages before it builds). The source's VERSION must match the pin.
# The inputs are those a macOS host reads; CI's Linux job is the check for a Linux host.
# The pruned tree is built for every target before it replaces the vendored one.
# Needs macOS (for the macOS targets) and Zig; ZIG names another zig.
set -eu
[ $# -eq 1 ] || { echo "usage: $0 <unpacked-source-dir>" >&2; exit 2; }
source=$(cd "$1" && pwd)
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vendor-ghostty.XXXXXX")
trap 'rm -rf "$work"' EXIT

python3 -I - "$root" "$source" "$work" <<'PY'
import json, os, pathlib, re, shutil, subprocess, sys

root, source, work = (pathlib.Path(arg).resolve() for arg in sys.argv[1:])
targets = re.findall(r'=> "([\w-]+)",', (root / "crates/wsx-terminal/build.rs").read_text())
if not targets:
    sys.exit("vendor-ghostty: no targets found in build.rs")
pin = json.loads((root / "vendor/libghostty-vt.vendor.json").read_text())["extracted_dir"]
if pin != f"libghostty-vt-{(source / 'VERSION').read_text().strip()}":
    sys.exit(f"vendor-ghostty: the source is not {pin}; change the pin in vendor/libghostty-vt.vendor.json first")
full, pruned = work / "full", work / "pruned"
shutil.copytree(source, full, ignore=shutil.ignore_patterns(".zig-cache", "zig-out"))


def build(tree, target):
    # The arguments of crates/wsx-terminal/build.rs; keep the two in step.
    cache = work / f"cache-{tree.name}-{target}"
    print(f"vendor-ghostty: build {tree.name} {target}", flush=True)
    subprocess.run([os.environ.get("ZIG", "zig"), "build", "-Demit-lib-vt", "-Doptimize=ReleaseFast", "-Dsimd=true",
                    f"-Dtarget={target}", f"-Dversion-string={(tree / 'VERSION').read_text().strip()}",
                    "-Demit-xcframework=false", "--cache-dir", str(cache), "--prefix", str(work / "out")],
                   cwd=tree, check=True)
    return cache


keep = {"VERSION", "build.zig", "build.zig.zon", "pkg/README.md"}
for path in [*(full / "include").rglob("*"), *full.rglob("LICENSE*"), *(full / "pkg").rglob("build.zig"), *(full / "pkg").rglob("build.zig.zon")]:
    if path.is_file():
        keep.add(str(path.relative_to(full)))
for target in targets:
    cache = build(full, target)
    for manifest in cache.glob("h/*.txt"):
        # "size inode mtime digest prefix path"; prefix 0 is the build's own directory.
        for line in manifest.read_text(errors="surrogateescape").splitlines()[1:]:
            fields = line.split(" ", 5)
            if len(fields) == 6 and fields[4] == "0":
                path = pathlib.Path(os.path.realpath(full / fields[5]))
                if path.is_relative_to(full) and path.is_file():
                    keep.add(str(path.relative_to(full)))
    shutil.rmtree(cache)


def assemble(tree):
    for name in sorted(keep):
        (tree / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(full / name, tree / name)


assemble(pruned)
for target in targets:
    shutil.rmtree(build(pruned, target))
vendored = root / "vendor/libghostty-vt"
if vendored.exists():
    shutil.rmtree(vendored)
assemble(vendored)
size = sum((vendored / name).stat().st_size for name in keep)
print(f"vendor-ghostty: wrote {len(keep)} files, {size} bytes to {vendored}")
PY
