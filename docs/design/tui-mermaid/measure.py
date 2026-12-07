"""README.md's counts for the renderer wsx had and Pi's: every mermaid block of the wsx chats' logs and of
this repository's docs, drawn by `mermaid-text` (what wsx ran) and by `lovely-mermaid` (what Pi runs;
needs node and an installed Pi, for the measurement only). The blocks stay under .work/tui-mermaid:
chat text does not enter the repository.

    python3 -B docs/design/tui-mermaid/measure.py
"""
import glob
import json
import os
import re
import subprocess
import unicodedata
from pathlib import Path

root = Path(__file__).resolve().parents[3]
work = root / '.work/tui-mermaid'
harness = work / 'harness'
(harness / 'src').mkdir(parents=True, exist_ok=True)
lovely = ('/opt/homebrew/lib/node_modules/@earendil-works/pi-coding-agent/node_modules/lovely-mermaid/dist/index.js')
fence = re.compile(r'^([ \t]*)```[ \t]*mermaid[^\n]*\n(.*?)^[ \t]*```', re.S | re.M)


def strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, (dict, list)):
        for item in value.values() if isinstance(value, dict) else value:
            yield from strings(item)


def blocks():
    texts = []
    for log in glob.glob(os.path.expanduser('~/.local/state/wsx/tasks/chats/*/log.jsonl')):
        meta = json.loads(Path(log).with_name('chat.json').read_text())
        if any(repo.startswith('wsx-') for repo in meta.get('repos', [])):
            for line in Path(log).read_text(errors='replace').splitlines():
                texts.extend(strings(json.loads(line)))
    texts.extend(path.read_text() for path in [root / 'README.md', *sorted((root / 'docs').rglob('*.md'))])
    found = {}
    for text in texts:
        for indent, body in fence.findall(text):
            source = '\n'.join(line[len(indent):] for line in body.rstrip().split('\n'))
            if source.strip():
                found[source] = None
    return list(found)


(harness / 'Cargo.toml').write_text(
    '[package]\nname = "draw-today"\nversion = "0.0.0"\nedition = "2021"\npublish = false\n[workspace]\n'
    '[dependencies]\nmermaid-text = "=0.58.0"\nserde_json = "1"\n')
# ^ As `ui/diagram.rs` calls it: the width budget, then every row must fit.
(harness / 'src/main.rs').write_text('''fn main() {
    let sources: Vec<String> = serde_json::from_reader(std::io::stdin()).unwrap();
    let drawn: Vec<Vec<Option<String>>> = sources
        .iter()
        .map(|s| [80, 120].map(|w| mermaid_text::render_with_width(s, Some(w)).ok()).to_vec())
        .collect();
    println!("{}", serde_json::to_string(&drawn).unwrap());
}
''')
(work / 'lovely.mjs').write_text('''import { readFileSync } from 'node:fs'
const { render } = await import(process.argv[2])
console.log(JSON.stringify(JSON.parse(readFileSync(0, 'utf8')).map((s) => render(s))))
''')

sources = blocks()
feed = json.dumps(sources)
run = lambda *argv: json.loads(subprocess.run(argv, input=feed, check=True, capture_output=True, text=True).stdout)
today = run('cargo', 'run', '-q', '--release', '--manifest-path', str(harness / 'Cargo.toml'))
pi = run('node', str(work / 'lovely.mjs'), lovely)


def cells(row):
    return sum(2 if unicodedata.east_asian_width(c) in 'WF' else 0 if unicodedata.combining(c) else 1 for c in row.rstrip())


def cut(source, rows):
    return '…' not in source and any('…' in row for row in rows)


print('blocks', len(sources))
for at, width in enumerate((80, 120)):
    ours = [(s, d[at].splitlines()) for s, d in zip(sources, today) if d[at]]
    ours = [(s, rows) for s, rows in ours if max(map(cells, rows)) <= width]
    theirs = [(s, a['plain']) for s, a in zip(sources, pi) if a and not a['warnings'] and a['width'] <= width]
    for name, drawn in (('mermaid-text', ours), ('lovely-mermaid', theirs)):
        print('%3d columns  %-15s drawn %3d  cut with … %2d  tallest %d rows' % (
            width, name, len(drawn), sum(cut(s, rows) for s, rows in drawn), max(len(rows) for _, rows in drawn)))
(work / 'drawn.json').write_text(json.dumps({'sources': sources, 'today': today, 'pi': pi}, ensure_ascii=False))
