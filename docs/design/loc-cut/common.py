"""What the loc-cut scripts share: the file list, the areas and the tokens. ref: docs/design/loc-cut.md

Python 3.9, standard library only. Read only.
"""
import re
import subprocess

SKIP = ("/vendor/", "ghostty/bindings.rs", "lovely-mermaid/", "/web-types/", "/fixtures/")
# ^ Vendored or generated: not wsx's to cut.
AREAS = (
    ("tests (integration)", re.compile(r"^crates/[^/]+/tests/")),
    ("tasks and chats", re.compile(r"^crates/(wsx-core|wsx)/src/(task/|task_chat)")),
    ("TUI", re.compile(r"^crates/wsx/src/(ui/|app/|app\.rs|home\.rs)")),
    ("CLI", re.compile(r"^crates/wsx/src/cli/")),
    ("web server", re.compile(r"^crates/wsx-web/src/")),
    ("browser", re.compile(r"^crates/wsx-web/web/")),
    ("daemon", re.compile(r"^crates/wsx-daemon/")),
    ("terminal", re.compile(r"^crates/wsx-terminal/")),
    ("core (rest)", re.compile(r"^crates/wsx-core/")),
    ("wsx (rest)", re.compile(r"^crates/wsx/")),
    ("other", re.compile(r"")),
)
TEST_FILE = re.compile(r"(^crates/[^/]+/tests/|(^|/|_)tests?\.rs$|\.test\.mjs$)")
TEST_MOD = re.compile(r"^#\[cfg\(test\)\]\s*\n\s*(pub(\(crate\))? )?mod \w+ \{", re.M)
# ^ An inline test module runs to the end of its file in this code base.
TOKEN = re.compile(
    r"(?P<c>//[^\n]*|/\*[\s\S]*?\*/)"
    r"|(?P<s>r(#*)\"[\s\S]*?\"\3|b?\"(?:\\[\s\S]|[^\"\\])*\"|b?'(?:\\.[^']*|[^'\\])'|'(?:\\.|[^'\\\n])*'(?=[\s,;)\]}]))"
    r"|(?P<i>[A-Za-z_$][A-Za-z0-9_$]*)"
    r"|(?P<n>\d[\w.]*)"
    r"|(?P<p>\S)"
)
KEYWORDS = frozenset(
    "as async await break const continue crate dyn else enum extern false fn for if impl in let loop "
    "match mod move mut pub ref return self Self static struct super trait true type unsafe use where "
    "while function var class new this null undefined typeof of import export from default try catch "
    "finally throw switch case delete instanceof void yield Some None Ok Err".split()
)


def files(kinds=(".rs", ".js", ".mjs")):
    listed = subprocess.check_output(["git", "ls-files", "crates", "tools"], text=True).split("\n")
    return [f for f in listed if f.endswith(kinds) and not any(s in f for s in SKIP)]


def area(path):
    return next(name for name, pattern in AREAS if pattern.search(path))


def read(path):
    with open(path, errors="replace") as handle:
        return handle.read()


def test_from(path, text):
    """The first line that is test code: 1 for a test file, past the end for none."""
    if TEST_FILE.search(path):
        return 1
    found = TEST_MOD.search(text)
    return text.count("\n", 0, found.start()) + 1 if found else 1 << 30


def tokens(text, fold=False):
    """(token, line) pairs without comments. `fold` turns each name, string and number into one
    mark, so two copies that differ only in names compare equal."""
    out, line, last = [], 1, 0
    for match in TOKEN.finditer(text):
        line += text.count("\n", last, match.start())
        last = match.start()
        kind = match.lastgroup
        if kind == "c":
            continue
        word = match.group()
        if fold:
            if kind == "i" and word not in KEYWORDS:
                word = "I"
            elif kind in "sn":
                word = kind
        out.append((word, line))
    return out
