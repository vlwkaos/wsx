#!/usr/bin/env python3
"""Names nothing reads, and names written twice. ref: docs/design/loc-cut.md

    python3 -B docs/design/loc-cut/reach.py items|variants|fields|routes|twins
    python3 -B docs/design/loc-cut/reach.py tests '<regex>' [--list]
    python3 -B docs/design/loc-cut/reach.py fns '<name regex>' ['<body regex>'] [--list]

Counts by name, not by path, with no compiler: a hit is a candidate to check with `rg`, and a
name that is common (`new`, `id`) is never a hit. Private dead code is not looked for: the
clippy gate (`-D warnings`) already refuses it.

- `items`: a `pub` Rust item or a JS function whose name appears nowhere in product code but
  at its definition (`tests` = uses in test code only: an item kept alive by its tests).
- `variants`: a `pub enum` variant named at most once outside its definition (built but never
  matched, or matched but never built).
- `fields`: a struct field never read as `.name` in Rust and never named in the browser files
  (snake_case or camelCase); `other` counts literals and patterns that name it.
- `routes`: an HTTP route of wsx-web whose path no browser file, TUI/CLI source, script or doc
  names.
- `twins`: one function name defined in two product files (Rust and JS compared by the name
  without `_` and case), with how alike the two bodies are (shared tokens / all tokens).
- `tests`: the `#[test]` functions whose body matches the regex, per file: how many and their
  lines (`--list` names each). `tests .` counts every test.
- `fns`: the product Rust functions whose name (and body) match, per file: how many and their
  lines. Sizes one repeated idiom, for example `fns '^as_str$'`.
"""
import collections
import re
import subprocess
import sys

import common

DEF = re.compile(
    r"^[ \t]*(?P<pub>pub(?:\([^)]*\))? )?(?:(?:async|const|unsafe|default|extern \"C\") )*"
    r"(?P<kind>fn|struct|enum|trait|type|const|static) (?P<name>[A-Za-z_]\w*)", re.M)
JS_DEF = re.compile(r"^[ \t]*(?:export )?(?:async )?(?:function\*? (?P<a>[\w$]+)|(?:const|let) (?P<b>[\w$]+) = (?:async )?(?:\([^)]*\)|[\w$]+) =>)", re.M)
WORD = re.compile(r"[A-Za-z_$][\w$]*")
OPEN, CLOSE = "([{", ")]}"


class File:
    def __init__(self, path):
        self.path, self.text = path, common.read(path)
        self.toks = common.tokens(self.text)
        self.tests = common.test_ranges(path, self.text, self.toks)
        self.at_line = {}
        for at, (_, line) in enumerate(self.toks):
            self.at_line.setdefault(line, at)

    def is_test(self, line):
        return common.in_test(self.tests, line)

    def line_of(self, offset):
        return self.text.count("\n", 0, offset) + 1

    def extent(self, line):
        """The last line of the item that starts at `line`: its closing brace or `;`."""
        at, depth = self.at_line.get(line), 0
        if at is None:
            return line
        for word, where in self.toks[at:]:
            if word in OPEN:
                depth += 1
            elif word in CLOSE:
                depth -= 1
                if depth <= 0 and word == "}":
                    return where
            elif word == ";" and depth == 0:
                return where
        return line


FILES = [File(path) for path in common.files()]
RUST = [f for f in FILES if f.path.endswith(".rs")]
JS = [f for f in FILES if not f.path.endswith(".rs")]
WEB = [f for f in JS if "/wsx-web/web/" in f.path]


def counts(files):
    """name -> uses in product code, name -> uses in test code. Words inside strings count:
    `#[serde(default = "name")]` and a JS template name a function too."""
    product, test = collections.Counter(), collections.Counter()
    for f in files:
        for word, line in f.toks:
            into = test if f.is_test(line) else product
            if word[0] in "\"'br`" and len(word) > 2 and not word.isidentifier():
                into.update(WORD.findall(word))
            else:
                into[word] += 1
    return product, test


def table(head, rows):
    print("| " + " | ".join(head) + " |\n|" + "---|" * len(head))
    for row in rows:
        print("| " + " | ".join(str(cell) for cell in row) + " |")


def defs(files, pattern):
    for f in files:
        for found in pattern.finditer(f.text):
            line = f.line_of(found.start()) + found.group().count("\n")
            yield f, line, found


def items():
    rows = []
    for files, pattern in ((RUST, DEF), (JS, JS_DEF)):
        product, test = counts(files)
        named = collections.Counter()
        found = list(defs(files, pattern))
        for f, line, d in found:
            if not f.is_test(line):
                named[d.groupdict().get("name") or d.group("a") or d.group("b")] += 1
        for f, line, d in found:
            groups = d.groupdict()
            name = groups.get("name") or groups.get("a") or groups.get("b")
            if f.is_test(line) or (pattern is DEF and groups["pub"] != "pub "):
                continue
            if product[name] - named[name] <= 0:
                size = f.extent(line) - line + 1
                rows.append((size, f"`{name}`", groups.get("kind") or "js", f"`{f.path}:{line}`", test[name]))
    rows.sort(reverse=True)
    table(("lines", "name", "kind", "at", "tests"), rows)
    print(f"\n{len(rows)} items, {sum(r[0] for r in rows)} lines")


def variants():
    product, test = counts(RUST)
    rows = []
    for f, line, d in defs(RUST, DEF):
        if d.group("kind") != "enum" or d.group("pub") != "pub " or f.is_test(line):
            continue
        end = f.extent(line)
        body = f.text.split("\n")[line:end - 1]
        for offset, text in enumerate(body):
            found = re.match(r"^    ([A-Z]\w*)\s*[,({=]?", text)
            if found and product[found.group(1)] <= 2:
                rows.append((product[found.group(1)] - 1, f"`{d.group('name')}::{found.group(1)}`",
                             f"`{f.path}:{line + 1 + offset}`", test[found.group(1)]))
    rows.sort()
    table(("uses", "variant", "at", "tests"), rows)


def camel(name):
    head, *rest = name.split("_")
    return head + "".join(part.title() for part in rest)


def fields():
    product, test = counts(RUST)
    web = counts(WEB)[0]
    dots = collections.Counter()
    for f in RUST:
        for at, (word, line) in enumerate(f.toks[:-1]):
            if word == "." and not f.is_test(line):
                dots[f.toks[at + 1][0]] += 1
    named = collections.Counter()
    found = []
    for f, line, d in defs(RUST, DEF):
        if d.group("kind") != "struct" or f.is_test(line):
            continue
        lines = f.text.split("\n")
        for offset, text in enumerate(lines[line:f.extent(line) - 1]):
            field = re.match(r"^\s+(?:pub(?:\([^)]*\))? )?(?:r#)?([a-z_][a-z0-9_]*): ", text)
            if field:
                named[field.group(1)] += 1
                found.append((f, line + 1 + offset, d.group("name"), field.group(1)))
    rows = []
    for f, line, owner, name in found:
        if dots[name] == 0 and web[name] + web[camel(name)] == 0:
            rows.append((product[name] - named[name], f"`{owner}.{name}`", f"`{f.path}:{line}`", test[name]))
    rows.sort()
    table(("other", "field", "at", "tests"), rows)


def routes():
    served = []
    for f in RUST:
        if "/wsx-web/src/" in f.path:
            for found in re.finditer(r"\.(get|post|put|patch|delete|other)\(\s*\"(/[^\"]*)\"", f.text):
                served.append((found.group(2), found.group(1), f"{f.path}:{f.line_of(found.start())}"))
    listed = subprocess.check_output(["git", "ls-files", "crates/wsx/src", "scripts", "docs", "README.md"], text=True).split()
    readers = {"browser": "".join(f.text for f in WEB),
               "tests": "".join(f.text for f in FILES if common.TEST_FILE.search(f.path)),
               "wsx, scripts, docs": "".join(common.read(p) for p in listed if p.endswith((".rs", ".md", ".py", ".sh", ".js", ".mjs")))}
    rows = []
    for path, method, where in served:
        # The browser writes `api/tasks/${project}/say`: no leading slash, a `${...}` per parameter.
        parts = [re.escape(part) for part in re.split(r"\{[^}]*\}", path.lstrip("/"))]
        tail = r"(?:\$\{|['\"`+ ]|<)" if path.endswith("}") else r"(?![\w/-])"
        pattern = re.compile(r"[^\n/]{1,90}?".join(parts[:-1] if path.endswith("}") else parts) + tail)
        seen = [name for name, text in readers.items() if pattern.search(text)]
        if "browser" not in seen:
            rows.append((f"`{method} {path}`", f"`{where}`", ", ".join(seen) or "none"))
    table(("route", "at", "named in"), rows)
    print(f"\n{len(served)} routes, {len(rows)} the browser files do not name")


SKIP_TWINS = {"new", "default", "from", "fmt", "drop", "main", "run", "render", "draw", "next", "deref", "eq", "hash"}


def twins():
    bodies = collections.defaultdict(list)
    for files, pattern in ((RUST, DEF), (JS, JS_DEF)):
        for f, line, d in defs(files, pattern):
            groups = d.groupdict()
            name = groups.get("name") or groups.get("a") or groups.get("b")
            if f.is_test(line) or groups.get("kind", "fn") not in ("fn", None) or name in SKIP_TWINS:
                continue
            end = f.extent(line)
            if end - line + 1 >= 6:
                start = f.at_line[line]
                bag = collections.Counter(w for w, where in f.toks[start:] if where <= end and (w[0].isalnum() or w[0] == "_"))
                bodies[name.replace("_", "").lower()].append((f, line, end, name, bag))
    rows = []
    for same in bodies.values():
        for i, (fa, la, ea, na, ba) in enumerate(same):
            for fb, lb, eb, nb, bb in same[i + 1:]:
                if fa.path == fb.path:
                    continue
                alike = 2 * sum((ba & bb).values()) / (sum(ba.values()) + sum(bb.values()))
                cross = fa.path.endswith(".rs") != fb.path.endswith(".rs")
                if alike >= (0.25 if cross else 0.5):
                    rows.append((min(ea - la, eb - lb) + 1, f"{alike:.2f}", f"`{na}`",
                                 f"`{fa.path}:{la}-{ea}`", f"`{fb.path}:{lb}-{eb}`"))
    rows.sort(reverse=True)
    table(("lines", "alike", "name", "A", "B"), rows)
    print(f"\n{len(rows)} pairs, {sum(r[0] for r in rows)} lines in the smaller copies")


def tests():
    pattern = re.compile(sys.argv[2])
    rows, names = [], []
    for f in RUST:
        lines = f.text.split("\n")
        count = size = total = 0
        for found in re.finditer(r"^[ \t]*#\[(?:tokio::)?test[^\n]*\n(?:[ \t]*#\[[^\n]*\n)*[ \t]*(?:async )?fn (\w+)", f.text, re.M):
            line = f.line_of(found.end())
            end = f.extent(line)
            total += 1
            if pattern.search("\n".join(lines[line - 1:end])):
                count, size = count + 1, size + end - line + 1
                names.append(f"{end - line + 1:5} {f.path}:{line} {found.group(1)}")
        if count:
            rows.append((size, count, total, f"`{f.path}`"))
    rows.sort(reverse=True)
    table(("lines", "tests", "of", "file"), rows)
    print(f"\n{sum(r[1] for r in rows)} tests, {sum(r[0] for r in rows)} lines")
    if "--list" in sys.argv:
        print("\n".join(sorted(names, reverse=True)))


def fns():
    name = re.compile(sys.argv[2])
    body = re.compile(sys.argv[3]) if len(sys.argv) > 3 and not sys.argv[3].startswith("--") else None
    rows, names = [], []
    for f, line, d in defs(RUST, DEF):
        if d.group("kind") != "fn" or f.is_test(line) or not name.search(d.group("name")):
            continue
        end = f.extent(line)
        if body and not body.search("\n".join(f.text.split("\n")[line - 1:end])):
            continue
        rows.append((f.path, end - line + 1))
        names.append(f"{end - line + 1:5} {f.path}:{line} {d.group('name')}")
    per = collections.Counter()
    size = collections.Counter()
    for path, lines in rows:
        per[path] += 1
        size[path] += lines
    table(("lines", "fns", "file"), [(size[p], per[p], f"`{p}`") for p in sorted(size, key=lambda p: -size[p])])
    print(f"\n{len(rows)} functions, {sum(size.values())} lines")
    if "--list" in sys.argv:
        print("\n".join(sorted(names, reverse=True)))


if __name__ == "__main__":
    {"items": items, "variants": variants, "fields": fields, "routes": routes, "twins": twins, "tests": tests, "fns": fns}.get(
        sys.argv[1] if len(sys.argv) > 1 else "", lambda: sys.exit(__doc__))()
