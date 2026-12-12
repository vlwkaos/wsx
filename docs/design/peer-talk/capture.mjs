// Mockups of a lead-to-lead message that says sent or received (task 638): `node docs/design/peer-talk/capture.mjs`.
// The web pictures are static pages on the real crates/wsx-web/web/app.css and the default theme's tokens (light and
// dark), with the markup of `Bubble` and `TalkLine` (bubbles.js); the one CSS rule a mockup adds is in MOCK_CSS.
// The TUI pictures are 80-column cell grids in the TUI's own colours (crates/wsx/src/ui/theme.rs), drawn as in
// ../deploy-running/capture.mjs. Chrome needs --no-sandbox in the boundary: set CHROME_BIN to a wrapper that adds it
// (README.md). The case is iam-studio's main chat: Rowan (wsx's lead) wrote to Beaver (this chat's lead), then Beaver
// answered wsx.
import fs from "node:fs";
import path from "node:path";
import { designLint, launch, pause } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(new URL(import.meta.url).pathname);
const root = path.resolve(here, "../../..");
const web = path.join(root, "crates/wsx-web/web");
const out = path.join(here, "built");
const work = path.join(root, ".work/peer-talk");
fs.mkdirSync(out, { recursive: true });
fs.mkdirSync(work, { recursive: true });

// ---- the theme's tokens, as the page's CSS ----
const toml = fs.readFileSync(path.join(web, "themes/default/theme.toml"), "utf8");
const table = (name) => {
  const body = toml.split(new RegExp(`^\\[${name}\\]\\s*$`, "m"))[1].split(/^\[/m)[0];
  return Object.fromEntries([...body.matchAll(/^([a-z0-9-]+)\s*=\s*"(.*)"\s*$/gm)].map((match) => [match[1], match[2]]));
};
const light = table("tokens");
const dark = { ...light, ...table("tokens_dark") };
const tokensOf = (tokens) => `:root{${Object.entries(tokens).map(([key, value]) => `--${key}:${value}`).join(";")}}`;
const appCss = fs.readFileSync(path.join(web, "app.css"), "utf8");
// ^ The log is a scroll box in the app; here it is as tall as its rows, so one picture holds them all. A card's open
// bubbles sit on its inset under the head, as its `.reply-open` words do (app.css, the talk card).
const MOCK_CSS = `
  body { margin: 0; background: var(--color-bg); color: var(--color-text); font: var(--font-size-md)/var(--line-height) var(--font-body); }
  .log { overflow: visible; padding-bottom: var(--space-4); }
  .fold.talk > .bubble { margin: 0 var(--space-3) var(--space-2); max-width: none; }
  .fold.talk > .bubble:not([data-first]) { margin-top: 0; }
  .fold.talk > .talk-bar + .bubble { margin-top: calc(-1 * var(--space-2)); }
  .talk-dir { font-weight: var(--font-weight-medium); }
  .talk .talk-writer { color: var(--speaker, var(--color-text)); }
  .bubble-author { color: var(--speaker, var(--color-muted)); }
`;

// ---- the case ----
// ^ The peer's color is bubbles.js `peerColor` of its key: the same hash.
const peerOf = (key) => { let hash = 0; for (const char of key) hash = (hash * 31 + char.codePointAt(0)) >>> 0; return hash % 4 + 1; };
const PEER = peerOf("chat:wsx");
const ROWAN = { name: "Rowan", peer: true, at: "10:42", text: "Beaver, wsx 7521 asks how iam-studio runs <code>wsx project deploy</code>. Does it pass a commit, or take main's head?" };
const BEAVER = { name: "Beaver", peer: false, at: "10:44", text: "It takes main's head, no commit flag. I'll write that in the project's README." };
const OWNER_SAYS = "Ask wsx how deploy picks the commit.";
const LEAD_SAYS = "Told wsx: iam-studio deploys main's head.";

// ---- web ----
const Chevron = `<svg class="icon" viewBox="0 0 20 20" aria-hidden="true"><path d="M7.5 4.5 13 10l-5.5 5.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
const bubble = ({ side = "in", author, role, peer, tag, text, time, first = true }) => `
  <article class="bubble" data-side="${side}" ${peer ? `data-peer="${PEER}"` : author ? `data-speaker="manager"` : ""} ${first ? "data-first" : ""} data-last>
    ${author ? `<p class="bubble-author" ${role ? `data-role="lead"` : ""}>${author}</p>` : ""}
    <div class="bubble-box">${tag ? `<p class="bubble-tag" style="--speaker:var(--color-peer-${PEER})">${tag}</p>` : ""}<div class="markdown"><p class="prose">${text}</p></div></div>
    ${time ? `<p class="bubble-time">${time}</p>` : ""}
  </article>`;
const plain = (text) => text.replace(/<[^>]+>/g, "");
const peerName = `<a class="talk-name" href="#/c/wsx">wsx</a>`;
// Option A: one card per direction. Folded it is its head and the newest words; opened, its messages are bubbles.
const card = (said, open) => {
  const arrow = said.peer ? "←" : "→";
  const head = said.peer ? `<span class="talk-dir">${arrow}</span> ${peerName}` : `<span class="talk-dir">${arrow}</span> ${peerName}`;
  return `
  <div class="fold talk" data-talk data-peer="${PEER}">
    <div class="talk-bar">
      <span class="talk-head"><span class="fold-count">${head} · 1 message</span><span class="talk-time">${said.at}</span></span>
      <span class="talk-open" aria-hidden="true">${Chevron.replace("<svg ", `<svg style="${open ? "transform:rotate(90deg)" : ""}" `)}</span>
      <button class="fold-toggle" type="button" aria-expanded="${open}" aria-label="${open ? "Hide" : "Show"} the messages with wsx">
        ${open ? "" : `<span class="talk-preview"><span class="talk-writer"${said.peer ? "" : ' style="color:var(--color-text)"'}>${said.name}:</span> ${plain(said.text)}</span>`}
      </button>
    </div>
    ${open ? bubble({ author: said.name, role: true, peer: said.peer, text: said.text }) : ""}
  </div>`;
};
// Option B: no card; each message is a bubble with a tag that says which way it went.
const sentTag = `to ${peerName}`;
const receivedTag = `from ${peerName}`;
const page = (rows) => `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=390">
  <style>${appCss}</style><style>@SCHEME@</style><style>${MOCK_CSS}</style>
  <main class="screen"><div class="chat"><div class="log-wrap"><div class="log">
    ${bubble({ side: "out", text: OWNER_SAYS, time: "10:40" })}
    ${rows}
    ${bubble({ author: "Beaver", role: true, text: LEAD_SAYS, time: "10:45" })}
  </div></div></div></main>`;
const WEB = {
  "a-folded": page(card(ROWAN, false) + card(BEAVER, false)),
  "a-opened": page(card(ROWAN, true) + card(BEAVER, true)),
  "b-bubbles": page(
    bubble({ author: ROWAN.name, role: true, peer: true, tag: receivedTag, text: ROWAN.text, time: ROWAN.at }) +
    bubble({ author: BEAVER.name, role: true, tag: sentTag, text: BEAVER.text, time: BEAVER.at })),
};

// ---- TUI: lines of [text, color, bold, underline] cells ----
const C = { text: [224, 229, 237], muted: [143, 152, 166], subtle: [99, 108, 123], accent: [102, 153, 255], peer: [226, 190, 118], lead: [91, 199, 188] };
const wrap = (text, width) => {
  const lines = [];
  let line = "";
  for (const word of text.split(" ")) {
    if (line && line.length + 1 + word.length > width) { lines.push(line); line = word; } else line = line ? `${line} ${word}` : word;
  }
  return line ? [...lines, line] : lines;
};
const L = (...runs) => runs.map((run) => (typeof run === "string" ? [run, C.text] : run));
const words = (text) => plain(text);
const tuiHead = (said, open) => L([said.peer ? "← " : "→ ", C.muted], ["wsx", C.peer], [" · 1 message  ", C.muted], [open ? "Hide" : "Show", C.accent, false, true]);
const tuiBody = (said) => [
  L(["  " + said.name, said.peer ? C.peer : C.lead, true], [" (lead)", C.subtle], [`  ${said.at}`, C.subtle]),
  ...wrap(words(said.text), 76).map((line) => L("  " + line)),
];
const ownerLines = [L(["you", C.accent, true], ["  10:40", C.subtle]), L("  " + OWNER_SAYS)];
const leadLines = [L(["Beaver", C.lead, true], [" (lead)", C.subtle], ["  10:45", C.subtle]), L("  " + LEAD_SAYS)];
const blank = L("");
const TUI = {
  "a-folded": [...ownerLines, blank, tuiHead(ROWAN, false), tuiHead(BEAVER, false), blank, ...leadLines],
  "a-opened": [...ownerLines, blank, tuiHead(ROWAN, true), ...tuiBody(ROWAN), blank, tuiHead(BEAVER, true), ...tuiBody(BEAVER), blank, ...leadLines],
  "b-bubbles": [...ownerLines, blank,
    L(["Rowan", C.peer, true], [" (lead)", C.subtle], ["  from wsx  10:42", C.subtle]), ...wrap(words(ROWAN.text), 78).map((line) => L("  " + line)), blank,
    L(["Beaver", C.lead, true], [" (lead)", C.subtle], ["  to wsx  10:44", C.subtle]), ...wrap(words(BEAVER.text), 78).map((line) => L("  " + line)), blank, ...leadLines],
};
const tuiPage = (lines) => {
  const rgb = (color) => `rgb(${color.join(",")})`;
  const row = (runs) => {
    const width = runs.reduce((sum, [text]) => sum + [...text].length, 0);
    if (width > 80) throw new Error(`TUI line over 80 columns (${width}): ${runs.map(([text]) => text).join("")}`);
    return runs.map(([text, color, bold, underline]) => `<span style="color:${rgb(color)}${bold ? ";font-weight:700" : ""}${underline ? ";text-decoration:underline" : ""}">${text.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</span>`).join("");
  };
  return `<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#08090b;font:14px/20px Menlo,monospace}pre{margin:0;padding:16px}</style><pre>${lines.map(row).join("\n")}</pre>`;
};

// ---- capture ----
const browser = await launch({ captures: out, prefix: "", timeoutSeconds: 180 });
const lint = designLint({ evaluate: browser.evaluate, captures: work, file: "peer-talk" });
const open = async (name, html) => {
  const file = path.join(work, `${name}.html`);
  fs.writeFileSync(file, html);
  await browser.send("Page.navigate", { url: `file://${file}` });
  await pause(500);
};
const problems = [];
for (const [scheme, tokens] of [["dark", dark], ["light", light]]) {
  for (const [name, html] of Object.entries(WEB)) {
    const shot = `${name}-${scheme}-390`;
    await browser.viewport(390, 844, 2);
    await open(shot, html.replace("@SCHEME@", `${tokensOf(tokens)}:root{color-scheme:${scheme}}`));
    const height = await browser.evaluate("Math.ceil(document.querySelector('.log').lastElementChild.getBoundingClientRect().bottom + 16)");
    await browser.viewport(390, height, 2);
    await pause(300);
    // ^ What each picture must say: the heads differ by direction, and the two writers' names differ in color.
    const facts = await browser.evaluate(`(() => {
      const heads = [...document.querySelectorAll('.talk .talk-head .fold-count')].map((node) => node.textContent.trim());
      const names = [...document.querySelectorAll('.bubble-author[data-role], .talk-writer')].map((node) => [node.textContent.replace(/:$/, '').trim(), getComputedStyle(node).color]);
      return { heads, names, wide: document.documentElement.scrollWidth > innerWidth };
    })()`);
    if (facts.wide) problems.push(`${shot}: sideways scroll`);
    if (name !== "b-bubbles" && !(facts.heads[0]?.startsWith("←") && facts.heads[1]?.startsWith("→"))) problems.push(`${shot}: heads ${JSON.stringify(facts.heads)}`);
    const colors = new Map();
    for (const [who, color] of facts.names) if (!colors.has(who)) colors.set(who, color);
    if (colors.get("Rowan") === colors.get("Beaver")) problems.push(`${shot}: Rowan and Beaver share a color ${colors.get("Rowan")}`);
    await browser.capture(shot);
    if (scheme === "dark") await lint.lint(shot);
    console.log(shot, JSON.stringify(facts.heads), [...colors].map(([who, color]) => `${who} ${color}`).join(", "));
  }
}
for (const [name, lines] of Object.entries(TUI)) {
  await browser.viewport(707, lines.length * 20 + 32, 1);
  await open(`tui-${name}-80`, tuiPage(lines));
  await browser.capture(`tui-${name}-80`);
}
await lint.finish((message) => console.log(`design lint: ${message}`));
await browser.cleanup();
if (problems.length) { console.error(problems.join("\n")); process.exit(1); }
