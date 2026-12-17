#!/usr/bin/python3
"""The four build numbers of docs/design/language-choice.md, for one language and size.

  /usr/bin/python3 -B docs/design/language-choice/measure.py <rust|go|goose|goose-debug|swift|zig|zig-safe> <copies> [clean]   (zig, zig-safe also: <copies> shared)

The sample is the cron module beside this file with its checks, repeated <copies> times under
different names (24 copies are about 5k lines, 240 about 50k). Each run starts from an empty
build folder under .work/lang/gen and removes it afterwards; a failed build keeps its tree. It prints one JSON line:
  clean   build + checks from nothing: wall s, CPU s (user + sys), peak RSS MB of the largest process
  folder  MB the build left on disk
  edit    the same after one added function in one copy
  four    four copies of the tree built at once: wall s and CPU s
`clean` stops after the clean build (the run at wsx's size). `shared` (zig, zig-safe) builds the tree
twice at two paths on one Zig global cache and prints the second build and what it added to the cache.
Zig is the 0.15.2 on PATH; `zig` is its Debug build and `zig-safe` ReleaseSafe. Each tree keeps its own
Zig caches, a clean build compiles the standard library.
The Goose compiler and the Go toolchain are the release archives unpacked under .work/lang
(GOOSE and GO below). Go keeps its cache and its home inside the tree it builds.
"""
import json
import os
import re
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
WORK = os.path.join(REPO, ".work", "lang", "gen")
GOOSE = os.path.join(REPO, ".work", "lang", "goose-dl", "goose-v2026.6-macos-arm64", "goose")
GO = os.path.join(REPO, ".work", "lang", "go-dl", "go", "bin", "go")
# ^ The sample's top-level Go names: a copy carries its number on each, so 24 copies share a package.
GO_NAMES = r"\b(LocalTime|At|cronField|Schedule|longest|Parse|parseField|parseNumber|parseByte|errorOf|parsed|moment|Test\w+)\b"


def read(*parts):
    with open(os.path.join(HERE, *parts)) as f:
        return f.read()


def write(root, path, text):
    full = os.path.join(root, path)
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "w") as f:
        f.write(text)
    return text.count("\n")


def gen_rust(root, copies):
    lines = write(root, "Cargo.toml", read("rust", "Cargo.toml"))
    shutil.copy(os.path.join(HERE, "rust", "Cargo.lock"), root)
    module = read("rust", "src", "cron.rs")
    cases = "".join(
        line for line in read("rust", "tests", "cron.rs").splitlines(True)
        if not line.startswith(("//!", "use sample"))
    )
    lines += write(root, "tests/shared/cases.rs", cases)
    names = ["m%03d" % i for i in range(copies)]
    for name in names:
        lines += write(root, "src/%s.rs" % name, module)
    write(root, "src/lib.rs", "".join("pub mod %s;\n" % n for n in names))
    # ^ include! compiles the checks once for each copy, as a module of its own would be.
    write(root, "tests/cron.rs", "".join(
        'mod t%s { use sample::%s::{CronSchedule, LocalTime}; include!("shared/cases.rs"); }\n' % (n, n)
        for n in names))
    return lines + cases.count("\n") * (copies - 1)


def gen_goose(root, copies):
    lines = write(root, "wsx_c.h", read("goose", "wsx_c.h"))
    module = read("goose", "cron.goose")
    checks = read("goose", "cron_test.goose")
    names = ["%03d" % i for i in range(copies)]
    for n in names:
        lines += write(root, "cron%s.goose" % n, module.replace("namespace cron;", "namespace cron%s;" % n))
        lines += write(root, "test%s.goose" % n, checks
                       .replace("import cron;", "import cron%s;\nnamespace test%s;" % (n, n))
                       .replace("cron::", "cron%s::" % n)
                       .replace("fn main()", "fn run()")
                       .replace('    print("16 passed");\n', ""))
    write(root, "cron_test.goose", "import std;\n" + "".join("import test%s;\n" % n for n in names)
          + "fn main() {\n" + "".join("    test%s::run();\n" % n for n in names) + '    print("passed");\n}\n')
    return lines


def gen_go(root, copies):
    # ^ One package for every 24 copies (about 5k lines): each Go package links its own test program.
    lines = write(root, "go.mod", read("go", "go.mod"))
    for i in range(copies):
        for name in ("cron.go", "cron_test.go"):
            lines += write(root, "p%03d/c%03d_%s" % (i // 24, i, name), re.sub(GO_NAMES, r"\g<1>%03d" % i, read("go", name)))
    return lines


def gen_swift(root, copies):
    lines = write(root, "Package.swift", read("swift", "Package.swift"))
    module = read("swift", "Sources", "cron-test", "Cron.swift")
    checks = read("swift", "Sources", "cron-test", "Checks.swift")
    names = ["%03d" % i for i in range(copies)]
    for n in names:
        lines += write(root, "Sources/cron-test/Cron%s.swift" % n, module.replace("enum Cron {", "enum Cron%s {" % n))
        lines += write(root, "Sources/cron-test/Checks%s.swift" % n,
                       checks.replace("func checks()", "func checks%s()" % n).replace("Cron.", "Cron%s." % n))
    write(root, "Sources/cron-test/main.swift", "import Darwin\n\nvar failed = 0\n"
          + "".join("failed += checks%s()\n" % n for n in names)
          + 'if failed > 0 {\n    print("\\(failed) failed")\n    exit(1)\n}\nprint("passed")\n')
    return lines


def gen_zig(root, copies):
    lines = 0
    names = ["%03d" % i for i in range(copies)]
    for n in names:
        lines += write(root, "cron%s.zig" % n, read("zig", "cron.zig"))
        lines += write(root, "test%s.zig" % n, read("zig", "cron_test.zig").replace("cron.zig", "cron%s.zig" % n))
    write(root, "all.zig", "".join('test { _ = @import("test%s.zig"); }\n' % n for n in names))
    return lines


def goose(flags):
    return (gen_goose, "GOOSE_HOME=$PWD/.goose-home %s build cron_test.goose%s --include wsx_c.h -o out/cron_test"
            " && out/cron_test" % (GOOSE, flags), [".goose-home", "out"],
            "cron000.goose", "\nfn edited() -> i64 { return 1; }\n")


def zig(mode):
    return (gen_zig, "ZIG_GLOBAL_CACHE_DIR=$PWD/.zig/global ZIG_LOCAL_CACHE_DIR=$PWD/.zig/local"
            " zig test all.zig -O %s" % mode, [".zig"], "cron000.zig", "\npub fn edited() u8 {\n    return 1;\n}\n")


# language: (generator, build + checks command, build folders, file and text of the one-function edit)
LANGS = {
    "rust": (gen_rust, "cargo +1.96.1 test --offline -q", ["target"],
             "src/m000.rs", "\npub fn edited() -> u8 {\n    1\n}\n"),
    "go": (gen_go, "HOME=$PWD/.gohome GOCACHE=$PWD/.gohome/cache GOPATH=$PWD/.gohome/go GOTOOLCHAIN=local"
           " GOPROXY=off %s test ./..." % GO, [".gohome"],
           "p000/c000_cron.go", "\nfunc Edited() int { return 1 }\n"),
    "goose": goose(""),
    "goose-debug": goose(" --debug"),
    "zig": zig("Debug"),
    "zig-safe": zig("ReleaseSafe"),
    "swift": (gen_swift, "swift build --disable-sandbox --cache-path $PWD/.build/cache -q"
              " && .build/debug/cron-test", [".build"],
              "Sources/cron-test/Cron000.swift", "\nfunc edited000() -> Int { 1 }\n"),
}


def timed(command):
    """Runs a shell command under /usr/bin/time -l; wall s, CPU s and peak RSS MB."""
    env = dict(os.environ, TZ="UTC")
    env.pop("RUSTC_WRAPPER", None)
    run = subprocess.run(["/usr/bin/time", "-l", "/bin/sh", "-c", command], env=env,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, universal_newlines=True)
    if run.returncode != 0:
        sys.exit("failed: %s\n%s\n%s" % (command, run.stdout[-2000:], run.stderr[-4000:]))
    real, user, system = re.search(r"([\d.]+) real\s+([\d.]+) user\s+([\d.]+) sys", run.stderr).groups()
    rss = int(re.search(r"(\d+)\s+maximum resident set size", run.stderr).group(1))
    return {"wall_s": round(float(real), 2), "cpu_s": round(float(user) + float(system), 2),
            "peak_rss_mb": round(rss / 1048576)}


def folder_mb(root, folders):
    kib = 0
    for folder in folders:
        out = subprocess.run(["du", "-sk", os.path.join(root, folder)], stdout=subprocess.PIPE, universal_newlines=True)
        kib += int(out.stdout.split()[0])
    return round(kib / 1024, 1)


def shared(lang, copies):
    """The same tree at two paths on one Zig global cache: the second build, and what it added to the cache."""
    if lang not in ("zig", "zig-safe"):
        sys.exit("shared works only for zig and zig-safe: only their command has a Zig global cache to share")
    generate, command, folders, _, _ = LANGS[lang]
    cache = os.path.join(WORK, "zig-shared-cache")
    command = command.replace("$PWD/.zig/global", cache)
    trees = [os.path.join(WORK, "%s-%d-%s" % (lang, copies, name)) for name in ("a", "b")]
    for tree in trees + [cache]:
        shutil.rmtree(tree, ignore_errors=True)
    result = {"lang": lang, "copies": copies, "shared": True, "lines": generate(trees[0], copies)}
    generate(trees[1], copies)
    result["first"] = timed("cd %s && %s" % (trees[0], command))
    result["cache_mb_after_first"] = folder_mb(WORK, ["zig-shared-cache"])
    result["second"] = timed("cd %s && %s" % (trees[1], command))
    result["cache_mb_after_second"] = folder_mb(WORK, ["zig-shared-cache"])
    result["second_tree_mb"] = folder_mb(trees[1], [".zig"])
    for tree in trees + [cache]:
        shutil.rmtree(tree)
    print(json.dumps(result))


def main():
    lang, copies = sys.argv[1], int(sys.argv[2])
    if sys.argv[3:] == ["shared"]:
        return shared(lang, copies)
    generate, command, folders, edit_file, edit_text = LANGS[lang]
    base = os.path.join(WORK, "%s-%d" % (lang, copies))
    trees = [base] + ["%s-p%d" % (base, i) for i in range(4)]
    for tree in trees:
        shutil.rmtree(tree, ignore_errors=True)
    result = {"lang": lang, "copies": copies, "lines": generate(base, copies)}
    result["clean"] = timed("cd %s && mkdir -p out && %s" % (base, command))
    result["folder_mb"] = folder_mb(base, folders)
    if sys.argv[3:] == ["clean"]:
        shutil.rmtree(base)
        print(json.dumps(result))
        return
    with open(os.path.join(base, edit_file), "a") as f:
        f.write(edit_text)
    result["edit"] = timed("cd %s && %s" % (base, command))
    shutil.rmtree(base)
    for tree in trees[1:]:
        generate(tree, copies)
    # A bare `wait` answers 0 when a build failed: wait for each one and keep its status.
    four = timed(" ".join('(cd %s && mkdir -p out && %s) & pids="$pids $!";' % (tree, command) for tree in trees[1:])
                 + " status=0; for pid in $pids; do wait $pid || status=1; done; exit $status")
    result["four"] = {"wall_s": four["wall_s"], "cpu_s": four["cpu_s"]}
    for tree in trees[1:]:
        shutil.rmtree(tree)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
