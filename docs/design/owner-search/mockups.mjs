// The mockups of README.md: `node docs/design/owner-search/mockups.mjs` writes the pictures beside it.
// Web: four screens at 390 px, dark, drawn with the app's own tokens (themes/default/theme.toml) and
// checked with the design lint. TUI: the same four at 80 columns, drawn from text (`{b}` bold, `{d}` dim,
// `{m}` a marked word, `{s}` the selected row, `{a}` accent; `{/}` ends one); a line wider than 80 fails.
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { designLint, launch, pause } from "../../../scripts/web-cdp.mjs";

const out = path.dirname(new URL(import.meta.url).pathname);
const icon = {
  search: '<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>',
  back: '<svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 5-7 7 7 7"/></svg>',
};
const css = `
:root{--bg:#0a0b0d;--surface:#121417;--raised:#1a1d22;--hair:#ffffff14;--text:#ecedee;--muted:#9aa0a8;--faint:#80858e;--accent:#6fe3c1;--accent-text:#06231b;--attn:#f2b84b;--sec:#6cb6f5}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text);font:15px/1.4 system-ui,-apple-system,sans-serif}
.app{height:844px;display:flex;flex-direction:column;overflow:hidden;position:relative}
a{color:inherit;text-decoration:none}button{font:inherit;color:inherit;background:none;border:0;padding:0}
h1{font-size:22px;font-weight:600;margin:0;padding:12px 16px 8px}
.top{display:flex;align-items:center;min-height:56px;padding:0 8px;gap:4px;border-bottom:1px solid var(--hair)}.top b{font-weight:600;flex:1;padding-left:4px}
.icon{width:44px;height:44px;display:grid;place-items:center;color:var(--muted)}
.field{display:flex;align-items:center;gap:8px;margin:0 16px;height:44px;padding:0 12px;border-radius:16px;background:var(--raised);color:var(--muted)}
.field span{flex:1;color:var(--text);font-size:16px}.field i{font-style:normal;color:var(--muted);width:44px;height:44px;display:grid;place-items:center;margin-right:-12px}
.chips{flex:0 0 auto;display:flex;gap:8px;padding:8px 16px;overflow:hidden}
.chip{min-height:44px;padding:0 14px;border-radius:22px;border:1px solid var(--hair);color:var(--muted);font-size:13px;display:inline-flex;align-items:center;white-space:nowrap}
.chip[aria-pressed=true]{background:var(--accent);color:var(--accent-text);border-color:var(--accent);font-weight:600}
.meta{padding:4px 16px;font-size:13px;color:var(--muted)}
ul{list-style:none;margin:0;padding:0}
.hit{display:block;padding:10px 16px;border-bottom:1px solid var(--hair);min-height:44px}
.hit .l1{display:flex;gap:8px;align-items:baseline}.hit .l1 b{font-weight:600;flex:1;min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.hit time,.hit .kind{font-size:13px;color:var(--muted)}.hit .kind{border:1px solid var(--hair);border-radius:8px;padding:0 6px}
.hit p{margin:2px 0 0;color:var(--muted);display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden}.hit p em{font-style:normal;color:var(--text);margin-right:6px}
.hit .quote{display:inline-flex;align-items:center;min-height:44px;margin:-12px -4px -12px 0;padding:0 4px;color:var(--sec);font-size:13px}
.hit[aria-current]{background:var(--surface)}
mark{background:color-mix(in srgb,var(--attn) 30%,transparent);color:var(--text);text-decoration:underline;border-radius:3px}
mark.now{background:var(--attn);color:var(--bg)}
.tabs{margin:auto 16px 12px;display:flex;border:1px solid var(--hair);border-radius:32px;background:var(--surface);padding:6px}
.tabs div{flex:1;text-align:center;font-size:13px;color:var(--muted);padding:12px 0;border-radius:24px;min-height:44px}.tabs .on{background:var(--raised);color:var(--text)}
.find{display:flex;align-items:center;gap:4px;padding:4px 8px 4px 16px;border-bottom:1px solid var(--hair)}
.find .f{flex:1;height:44px;display:flex;align-items:center;font-size:16px}.find .n{font-size:13px;color:var(--muted);min-width:4ch;text-align:right}
.log{padding:12px 16px;display:flex;flex-direction:column;gap:12px}
.msg{max-width:88%;padding:10px 12px;border-radius:16px;background:var(--surface)}.msg.me{align-self:flex-end;background:var(--raised)}
.msg small{display:block;color:var(--muted);font-size:13px;margin-bottom:2px}.msg.target{outline:2px solid var(--attn);outline-offset:2px}
.sheet{margin-top:auto;overflow:hidden;border-top:1px solid var(--hair);background:var(--surface);border-radius:16px 16px 0 0;display:flex;flex-direction:column;min-height:0}
.composer{margin-top:auto;padding:8px 16px 16px;border-top:1px solid var(--hair);background:var(--bg)}
.q{border-left:3px solid var(--sec);padding:2px 10px;margin-bottom:8px;color:var(--muted);font-size:13px}
.input{min-height:44px;border-radius:16px;background:var(--raised);padding:10px 14px;font-size:16px}
.pick{margin:0 16px 8px;border:1px solid var(--hair);border-radius:16px;background:var(--surface);overflow:hidden}
.pick .hit:last-child{border-bottom:0}
`;
const page = (body) => `<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>${css}</style><div class="app">${body}</div>`;
const chips = (...items) => `<div class="chips">${items.map(([name, on]) => `<button class="chip" type="button" aria-pressed="${on}">${name}</button>`).join("")}</div>`;
const hit = ({ line, time, kind, who, text, current, quote }) => `
  <li><a class="hit" href="#"${current ? ' aria-current="true"' : ""}><div class="l1"><b>${line}</b>${kind ? `<span class="kind">${kind}</span>` : ""}<time>${time}</time>${quote ? '<button class="quote" type="button">Quote</button>' : ""}</div>
    <p>${who ? `<em>${who}</em>` : ""}${text}</p></a></li>`;
const tabs = `<nav class="tabs"><div class="on">Home</div><div>Sessions</div><div>Machine</div><div>Settings</div></nav>`;

// The same words, the same hits on every screen (README "Hits").
const H1 = { line: "wsx · Land buttons", time: "2h ago", who: "owner", text: "the owner does not want <mark>Land</mark> or Pass <mark>buttons</mark> to press for a look" };
const H2 = { line: "wsx", time: "2h ago", who: "lead", text: "a screen change that is easy to undo is not held: it will <mark>land</mark> by itself after review and checks" };
const H3 = { line: "iam-studio", time: "1d ago", kind: "decision", text: "<mark>Land</mark> and Pass <mark>buttons</mark> are gone from the To check sheet; the owner answers in words" };
const H4 = { line: "wsx · #612 To check in words", time: "4d ago", kind: "task", text: "the sheet's <mark>Land</mark> <mark>button</mark> moves under To check" };
const chatH = [
  { ...H1, line: "Land buttons", quote: true },
  { ...H2, line: "main", quote: true },
  { line: "main", time: "30 Nov", who: "lead", text: "the <mark>Land</mark> <mark>button</mark> on the sheet stays until the owner says otherwise", quote: true },
  { line: "main", time: "3 Nov", who: "owner", text: "can I <mark>land</mark> it without pressing a <mark>button</mark>?", quote: true },
];

const web = {
  "web-home-results-390": page(`
    <h1>Home</h1>
    <div class="field">${icon.search}<span>land button</span><i aria-label="Clear">✕</i></div>
    ${chips(["Your turn", false], ["Chat: all", false], ["Tasks", false], ["Decisions", false])}
    <div class="meta">4 hits in 3 chats · 41 ms</div>
    <ul>${[H1, H2, H3, H4].map(hit).join("")}</ul>${tabs}`),
  "web-chat-find-390": page(`
    <div class="top"><span class="icon">${icon.back}</span><b>wsx</b><span class="icon">${icon.search}</span></div>
    <div class="find"><div class="f">land button</div><span class="n">1/4</span><span class="icon">↑</span><span class="icon">↓</span><span class="icon">✕</span></div>
    <div class="log">
      <div class="msg me"><small>owner</small>the owner does not want <mark class="now">Land</mark> or Pass <mark class="now">buttons</mark> to press for a look</div>
    </div>
    <div class="sheet">${chips(["This chat", true], ["All chats", false])}<div class="meta">4 hits · 22 ms</div>
      <ul>${chatH.map(hit).join("")}</ul></div>`),
  "web-hit-opened-390": page(`
    <div class="top"><span class="icon">${icon.back}</span><b>Land buttons</b><span class="icon">${icon.search}</span></div>
    <div class="find"><div class="f">land button</div><span class="n">1/4</span><span class="icon">↑</span><span class="icon">↓</span><button class="quote" type="button" style="color:var(--sec);font-size:13px;min-height:44px;padding:0 8px">Quote</button><span class="icon">✕</span></div>
    <div class="log">
      <div class="msg"><small>lead · 3h ago</small>The sheet's <mark>Land</mark> <mark>button</mark> stays until you say otherwise.</div>
      <div class="msg me target"><small>owner · 2h ago</small>the owner does not want <mark class="now">Land</mark> or Pass <mark class="now">buttons</mark> to press for a look</div>
      <div class="msg"><small>lead · 2h ago</small>Understood. Easy-to-undo changes <mark>land</mark> by themselves after review.</div>
    </div>
    <div class="composer"><div class="input" style="color:var(--faint)">Message the lead</div></div>`),
  "web-composer-pick-390": page(`
    <div class="top"><span class="icon">${icon.back}</span><b>wsx</b><span class="icon">${icon.search}</span></div>
    <div class="log">
      <div class="msg"><small>lead · 2h ago</small>Understood. Easy-to-undo changes land by themselves after review.</div>
    </div>
    <div class="pick"><ul>${[
      { line: "wsx #612 To check in words", time: "4d", kind: "task", text: "the sheet's <mark>Land</mark> <mark>button</mark> moves under To check" },
      { line: "wsx #601 Land after review", time: "6d", kind: "task", text: "changes <mark>land</mark> by themselves after review; no <mark>Land</mark> <mark>button</mark>" },
      { line: "wsx:7590", time: "2h", who: "owner", text: "the owner does not want <mark>Land</mark> or Pass <mark>buttons</mark>…" },
    ].map(hit).join("")}</ul></div>
    <div class="composer"><div class="q">&gt; message 7590 · owner: the owner does not want Land or Pass buttons…</div><div class="input">why did we drop #<mark>land</mark></div></div>`),
};

const color = { b: "font-weight:700", d: "color:#7d8590", m: "background:#f2b84b;color:#08090b", s: "background:#252c3a", a: "color:#6c9bf5;font-weight:700", n: "background:#f2b84b;color:#08090b;font-weight:700", r: "color:#08090b;background:#6c9bf5;font-weight:700" };
const text = (line) => line.replace(/\{\/?[a-z]?\}/g, "");
// ^ `left` and `right` meet at column 80; a selected row has the background over all of it.
const row = (left, right = "", selected = false) => {
  const gap = " ".repeat(Math.max(1, 80 - [...text(left)].length - [...text(right)].length));
  const all = `${left}${gap}${right}`;
  return selected ? `{s}${all.replaceAll("{/}", "{/}{s}")}{/}` : all;
};
const fill = (lines, rows, last) => [...lines, ...Array(Math.max(0, rows - lines.length - 1)).fill(""), last];
const tui = {
  "tui-home-results-80": fill([
    "{r} Home {/}  Activity   Routines",
    "",
    row("/land button█", "{d}4 hits · 3 chats · 41 ms{/}"),
    "{d}[Your turn] [chat: all] [tasks] [decisions]{/}",
    "",
    row("{b}wsx{/} · Land buttons", "2h", true),
    row("  {d}owner{/}  the owner does not want {m}Land{/} or Pass {m}buttons{/} to press for a look", "", true),
    row("{b}wsx{/}", "{d}2h{/}"),
    "  {d}lead{/}   an easy-to-undo screen change is not held: it will {m}land{/} by itself…",
    row("{b}iam-studio{/} {d}decision{/}", "{d}1d{/}"),
    "  {m}Land{/} and Pass {m}buttons{/} are gone from the To check sheet; the owner answers…",
    row("{b}wsx · #612 To check in words{/} {d}task{/}", "{d}4d{/}"),
    "  the sheet's {m}Land{/} {m}button{/} moves under To check",
  ], 24, "{r} HOME {/} (j/k)move (enter)open at hit (tab)filter (esc)clear"),
  "tui-chat-find-80": fill([
    "{b}wsx{/} · main chat",
    "",
    "{d}owner  2h{/}  the owner does not want {n}Land{/} or Pass {n}buttons{/} to press for a",
    "          look",
    "",
    "{d}── 4 hits in this chat · 22 ms " + "─".repeat(27) + " (tab) all chats ──{/}",
    row("Land buttons", "2h", true),
    row("  {d}owner{/}  the owner does not want {m}Land{/} or Pass {m}buttons{/} to press for a look", "", true),
    row("main", "{d}2h{/}"),
    "  {d}lead{/}   an easy-to-undo screen change is not held: it will {m}land{/} by itself…",
    row("main", "{d}30 Nov{/}"),
    "  {d}lead{/}   the {m}Land{/} {m}button{/} on the sheet stays until the owner says otherwise",
    row("main", "{d}3 Nov{/}"),
    "  {d}owner{/}  can I {m}land{/} it without pressing a {m}button{/}?",
  ], 24, "/land button 1/4  {d}(enter)open (q)uote (n/N)step (esc)close{/}"),
  "tui-hit-opened-80": fill([
    "{b}wsx{/} · Land buttons {d}(thread){/}",
    "",
    " {d}lead   3h{/} The sheet's {m}Land{/} {m}button{/} stays until you say otherwise.",
    "",
    "{a}▌{/}{d}owner  2h{/} the owner does not want {n}Land{/} or Pass {n}buttons{/} to press for a",
    "{a}▌{/}         look",
    "",
    " {d}lead   2h{/} Understood. Easy-to-undo changes {m}land{/} by themselves after review.",
  ], 24, "/land button 1/4  {d}(n/N)step (q)uote (i)message (esc)close{/}"),
  "tui-composer-pick-80": fill([
    "{b}wsx{/} · main chat",
    "",
    "{d}lead   2h{/}  Understood. Easy-to-undo changes land by themselves after review.",
    "", "", "", "", "",
    "{d}┌─ #land " + "─".repeat(70) + "┐{/}",
    row("{d}│{/}{b}wsx #612 To check in words{/} {d}task{/}", "{d}4d{/} {d}│{/}", true),
    row("{d}│{/}  the sheet's {m}Land{/} {m}button{/} moves under To check", "{d}│{/}", true),
    row("{d}│{/}{b}wsx #601 Land after review{/} {d}task{/}", "{d}6d │{/}"),
    row("{d}│{/}  changes {m}land{/} by themselves after review; no {m}Land{/} {m}button{/}", "{d}│{/}"),
    row("{d}│{/}{b}wsx:7590{/} {d}owner{/}", "{d}2h │{/}"),
    row("{d}│{/}  the owner does not want {m}Land{/} or Pass {m}buttons{/}…", "{d}│{/}"),
    "{d}└" + "─".repeat(58) + " (enter)insert ref ─┘{/}",
    "> message 7590 {d}owner: the owner does not want Land or Pass buttons…{/}",
  ], 24, "why did we drop #land█"),
};

const tuiHtml = (lines) => {
  const body = lines.map((line) => {
    let open = 0;
    const html = line.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/\{(\/|[a-z])\}/g, (_, code) => {
      if (code === "/") { const close = "</span>".repeat(open); open = 0; return close; }
      open += 1;
      return `<span style="${color[code]}">`;
    });
    return html + "</span>".repeat(open);
  });
  return `<!doctype html><meta charset="utf-8"><style>body{margin:0;background:#08090b;color:#e0e5ed;font:14px/normal Menlo,monospace}pre{margin:0;padding:16px}</style><pre>${body.join("\n")}</pre>`;
};

for (const [name, lines] of Object.entries(tui)) {
  const wide = lines.filter((line) => [...text(line)].length > 80);
  if (wide.length) throw new Error(`${name}: ${wide.length} lines over 80 columns, first: ${text(wide[0])}`);
}

const pages = { ...web, ...Object.fromEntries(Object.entries(tui).map(([name, lines]) => [name, tuiHtml(lines)])) };
const server = http.createServer((request, response) => {
  const html = pages[request.url.slice(1)];
  if (!html) return response.writeHead(404).end();
  response.writeHead(200, { "content-type": "text/html" }).end(html);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const browser = await launch({ captures: out, prefix: "", timeoutSeconds: 120 });
const work = fs.mkdtempSync(path.join(os.tmpdir(), "owner-search-"));
const lint = designLint({ evaluate: browser.evaluate, captures: work, file: "owner-search" });
for (const name of Object.keys(pages)) {
  const isWeb = name.startsWith("web-");
  await browser.viewport(isWeb ? 390 : 707, 844, isWeb ? 2 : 1);
  if (isWeb) await browser.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
  await browser.send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/${name}` });
  await browser.until("document.readyState === 'complete'", name);
  await pause(150);
  // ^ A TUI picture is as tall as its rows: lines of the font's own height, so box glyphs join.
  if (!isWeb) {
    await browser.viewport(707, await browser.evaluate("Math.ceil(document.querySelector('pre').getBoundingClientRect().height)"), 1);
    // ^ Box glyphs join when a line is as tall as the font's own cell: measured, not assumed.
    const { line, cell } = await browser.evaluate(`(() => {
      const pre = document.querySelector("pre");
      const metrics = Object.assign(document.createElement("canvas").getContext("2d"), { font: "14px Menlo, monospace" }).measureText("│");
      return { line: (pre.getBoundingClientRect().height - 32) / ${tui[name].length}, cell: metrics.fontBoundingBoxAscent + metrics.fontBoundingBoxDescent };
    })()`);
    if (Math.abs(line - cell) > 0.5) throw new Error(`${name}: lines are ${line}px, the font's cell is ${cell}px: box lines would not join`);
    console.log(`${name}: line ${line.toFixed(2)} px = cell ${cell.toFixed(2)} px`);
  }
  await browser.capture(name);
  if (isWeb) await lint.lint(name);
}
await lint.finish((message) => { console.error(message); process.exitCode = 1; });
server.close();
await browser.cleanup();
process.exit(process.exitCode ?? 0);
