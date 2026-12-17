#!/usr/bin/env python3
"""Cargo dependencies wsx names but may not need. ref: docs/design/loc-cut.md

    python3 -B docs/design/loc-cut/deps.py [--without a,b,c]

Per workspace crate and dependency: `uses` = how often the dependency's name appears as a word in
that crate's Rust sources (src, tests, benches, build.rs; 0 = no source file uses it), the
features wsx turns on, and what leaves the build with it: `packages` = the Cargo.lock packages
only this dependency brings, `lines` = their Rust lines in the cargo registry (0 when the
registry source is not on this machine). `--without` prints only what leaves when every crate
drops all of the named dependencies at once (two that share packages free them only together).
No cargo run, no build.
"""
import collections
import glob
import os
import re
import subprocess
import sys

import common

SECTION = re.compile(r"^\[(?:target\.[^\]]*\.)?((?:dev-|build-)?dependencies)\]")
ENTRY = re.compile(r"^([A-Za-z0-9_-]+)\s*=\s*(.*)$")


def manifest(path):
    """[(section, name, package, features, default_features, optional, workspace)]"""
    out, section = [], None
    for line in common.read(path).split("\n"):
        if line.startswith("["):
            found = SECTION.match(line)
            section = found.group(1) if found else ("workspace" if line.startswith("[workspace.dependencies]") else None)
            continue
        entry = ENTRY.match(line)
        if section and entry:
            spec = entry.group(2)
            package = re.search(r'package\s*=\s*"([^"]+)"', spec)
            features = re.search(r"features\s*=\s*\[([^\]]*)\]", spec)
            out.append((section, entry.group(1), package.group(1) if package else entry.group(1),
                        re.findall(r'"([^"]+)"', features.group(1)) if features else [],
                        "default-features = false" not in spec, "optional = true" in spec,
                        "workspace = true" in spec))
    return out


def lock():
    packages, name, deps = {}, None, None
    for line in common.read("Cargo.lock").split("\n"):
        if line.startswith("name = "):
            name = line.split('"')[1]
        elif line.startswith("version = ") and name:
            version = line.split('"')[1]
            packages.setdefault(name, []).append({"version": version, "deps": [], "local": True})
            deps = packages[name][-1]
        elif line.startswith("source = ") and deps:
            deps["local"] = False
        elif line.startswith(' "') and deps:
            deps["deps"].append(line.split('"')[1].split(" ")[0])
    return packages


def reach(packages, roots, cut=None, without=()):
    seen, todo = set(), list(roots)
    while todo:
        name = todo.pop()
        if name in seen:
            continue
        seen.add(name)
        for version in packages.get(name, []):
            todo.extend(d for d in version["deps"] if (name, d) != cut and not (name in roots and d in without))
    return seen


def registry_lines(packages, names):
    total = 0
    for name in names:
        for version in packages.get(name, []):
            for folder in glob.glob(os.path.expanduser(f"~/.cargo/registry/src/*/{name}-{version['version']}")):
                for root, _, files in os.walk(folder):
                    total += sum(common.read(os.path.join(root, f)).count("\n") for f in files if f.endswith(".rs"))
    return total


def uses(crate, name):
    word = re.compile(r"(?<![\w-])" + re.escape(name.replace("-", "_")) + r"(?![\w-])")
    listed = subprocess.check_output(["git", "ls-files", crate], text=True).split()
    return sum(len(word.findall(common.read(p))) for p in listed if p.endswith(".rs"))


workspace = {name: (features, default) for _, name, _, features, default, _, _ in manifest("Cargo.toml")}
packages = lock()
roots = [name for name, versions in packages.items() if any(v["local"] for v in versions)]
everything = reach(packages, roots)
if "--without" in sys.argv:
    gone = sorted(everything - reach(packages, roots, without=sys.argv[sys.argv.index("--without") + 1].split(",")))
    print(f"{len(gone)} packages, {registry_lines(packages, gone)} Rust lines: {' '.join(gone)}")
    sys.exit()
print("| Crate | Dependency | Kind | uses | Features on | Defaults | packages | lines | Only it brings |\n|---|---|---|---:|---|---|---:|---:|---|")
for path in sorted(glob.glob("crates/*/Cargo.toml") + glob.glob("tools/*/Cargo.toml")):
    crate = os.path.dirname(path)
    own = re.search(r'^name\s*=\s*"([^"]+)"', common.read(path), re.M).group(1)
    for section, name, package, features, default, optional, shared in manifest(path):
        if section == "workspace":
            continue
        if shared and name in workspace:
            features = workspace[name][0] + features
            default = workspace[name][1]
        gone = sorted(everything - reach(packages, roots, cut=(own, package)))
        print(f"| {own} | {package}{' (optional)' if optional else ''} | {section.replace('dependencies', '').strip('-') or 'normal'} "
              f"| {uses(crate, name)} | {' '.join(features) or '-'} | {'on' if default else 'off'} "
              f"| {len(gone)} | {registry_lines(packages, gone)} | {' '.join(gone[:8])}{' …' if len(gone) > 8 else ''} |")
