// Writes golden.json: this repository's mermaid blocks and a few written here for what the docs
// lack, each drawn by the vendored lovely-mermaid under node (with node's own Intl.Segmenter).
// Run after a version bump: node crates/wsx-mermaid/tests/golden.mjs
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { render } from '../lovely-mermaid/index.js';

const root = new URL('../../../', import.meta.url);
const docs = readdirSync(new URL('docs/', root), { recursive: true })
  .filter((name) => name.endsWith('.md'))
  .sort()
  .map((name) => `docs/${name}`);
const sources = new Set();
for (const file of ['README.md', ...docs]) {
  const text = readFileSync(new URL(file, root), 'utf8');
  for (const [, indent, body] of text.matchAll(/^([ \t]*)```[ \t]*mermaid[^\n]*\n([\s\S]*?)^[ \t]*```/gm)) {
    const source = body.trimEnd().split('\n').map((line) => line.slice(indent.length)).join('\n');
    if (source.trim()) sources.add(source);
  }
}
for (const source of [
  'flowchart LR\n  subgraph Host\n    a[daemon] -->|stream| b[client]\n  end\n  b --> c{ok?}',
  'flowchart TD\n  a["설정을 읽는다"] -->|예| b["👨‍👩‍👧 family 🇰🇷"]\n  a -.->|é| c[ﾊﾝｶｸ ＡＢ]',
  'classDiagram\n  class Task { +id: u64\n +land() }\n  Task <|-- Chat',
  'erDiagram\n  PROJECT ||--o{ TASK : holds',
  'pie title Blocks\n  "LR" : 146\n  "state" : 15',
  'mindmap\n  root((wsx))\n    tui\n    web',
  'timeline\n  title Release\n  0.42 : chat\n  0.43 : web',
  'gitGraph\n  commit\n  branch wsx\n  commit\n  checkout main\n  merge wsx',
  'zenuml\n  title Demo',
  'flowchart TD\n  a[one; two] --> b',
]) sources.add(source);

const golden = [...sources].map((source) => {
  const art = render(source);
  return { source, art: art && { plain: art.plain, warnings: art.warnings } };
});
writeFileSync(new URL('golden.json', import.meta.url), `${JSON.stringify(golden, null, 1)}\n`);
console.log(`${golden.length} blocks`);
