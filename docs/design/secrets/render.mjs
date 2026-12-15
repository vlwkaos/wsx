// Renders the mockups of docs/secrets.md at 390 px (2x) and 1280 px, light and dark,
// lints each with scripts/design-lint.js, and checks that every mermaid block of the doc renders
// with the web client's bundled mermaid. Run: node docs/design/secrets/render.mjs
// Another design reuses it: node docs/design/secrets/render.mjs --out docs/design/secrets-access
//   --doc docs/design/secrets-access/README.md --screens approve,grants,scan --widths 390
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const hasFlag = (name) => process.argv.includes(`--${name}`);
const flag = (name, fallback) => (hasFlag(name) ? process.argv[process.argv.indexOf(`--${name}`) + 1] : fallback);
// ^ The mock page and its components stay here; --out and --doc name where the pictures and the mermaid source are.
const out = hasFlag("out") ? path.resolve(root, flag("out")) : here;
const docPath = hasFlag("doc") ? path.resolve(root, flag("doc")) : path.join(here, "../../secrets.md");
const screens = flag("screens", "list,shown,paste,gate,save").split(",");
const widths = flag("widths", "390,1280").split(",").map(Number);
const web = path.join(root, "crates/wsx-web/web");
const work = path.join(root, ".work/secrets-mock");
fs.mkdirSync(work, { recursive: true });

// The default theme's tokens as the server writes them (crates/wsx-web/src/theme.rs).
const theme = fs.readFileSync(path.join(web, "themes/default/theme.toml"), "utf8");
const tokens = (table) => (theme.split(`\n[${table}]\n`)[1] ?? "").split("\n[")[0].split("\n")
  .map((line) => /^([a-z0-9-]+) = "(.*)"$/.exec(line)).filter(Boolean).map(([, key, value]) => `--${key}:${value};`).join("");
const css = (scheme) => `:root{color-scheme:light;${tokens("tokens")}}${scheme === "dark" ? `:root{color-scheme:dark;${tokens("tokens_dark")}}` : ""}`;

let scheme = "dark";
const TYPES = { ".js": "text/javascript", ".css": "text/css", ".html": "text/html", ".png": "image/png", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const server = http.createServer((request, response) => {
  const url = new URL(request.url, "http://mock");
  const send = (type, body) => { response.writeHead(200, { "content-type": type, "cache-control": "no-store" }); response.end(body); };
  if (url.pathname === "/theme.css") return send("text/css", css(scheme));
  if (url.pathname === "/mermaid.js") return send("text/javascript", zlib.gunzipSync(fs.readFileSync(path.join(web, "vendor/mermaid.js.gz"))));
  if (url.pathname === "/blank") return send("text/html", "<!doctype html><body></body>");
  let file = path.resolve(root, `.${decodeURIComponent(url.pathname)}`);
  // ^ The server gives web/vendor files beside the client's own.
  if (!fs.existsSync(file) && path.dirname(file) === web) file = path.join(web, "vendor", path.basename(file));
  if (!file.startsWith(root + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) { response.writeHead(404); return response.end(); }
  return send(TYPES[path.extname(file)] ?? "application/octet-stream", fs.readFileSync(file));
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
const base = `http://127.0.0.1:${server.address().port}`;

const lintSource = fs.readFileSync(path.join(root, "scripts/design-lint.js"), "utf8");
const keep = JSON.parse(fs.readFileSync(path.join(root, "scripts/design-lint-keep.json"), "utf8"));
const page = await launch({ captures: work, prefix: "", timeoutSeconds: 180 });
const open = async (url, ready) => {
  await page.send("Page.navigate", { url });
  await page.until(`location.href === ${JSON.stringify(url)} && document.readyState === 'complete' && (${ready})`, url);
};
const SIZES = [[390, 844, 2], [1280, 800, 1]].filter(([width]) => widths.includes(width));
const lints = [];
for (const [width, height, scale] of SIZES) {
  await page.viewport(width, height, scale);
  for (scheme of ["dark", "light"]) {
    for (const screen of screens) {
      const name = `${screen}-${width}-${scheme}`;
      await open(`${base}/docs/design/secrets/mock.html?screen=${screen}${width >= 900 ? "&wide" : ""}&at=${name}`,
        "window.mockReady && true");
      // ^ Past the dialog's entrance.
      await new Promise((resolve) => setTimeout(resolve, 700));
      await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: width < 900, gutter: 16, keep })}`);
      const result = await page.evaluate(lintSource);
      const errors = result.findings.filter((finding) => finding.level === "error" && !finding.kept);
      lints.push({ name, counts: result.counts, findings: result.findings });
      console.log(`lint ${name}: ${errors.length} errors, ${result.counts.warn} warns`);
      for (const error of errors) console.log(`  ${JSON.stringify(error)}`);
      fs.writeFileSync(path.join(out, `${name}.png`), await page.capture(name));
    }
  }
}
fs.writeFileSync(path.join(work, "design-lint.json"), JSON.stringify(lints, null, 1));

const doc = fs.readFileSync(docPath, "utf8");
const blocks = [...doc.matchAll(/```mermaid\n([\s\S]*?)```/g)].map((match) => match[1]);
await page.viewport(1000, 900, 1);
await open(`${base}/blank`, "true");
// ^ The vendored copy is patched to hand its style sheet to this (web/diagram.js).
await page.evaluate(`globalThis.__wsxDiagramStyle = (css) => { const sheet = new CSSStyleSheet(); sheet.replaceSync(css); document.adoptedStyleSheets = [sheet]; };
  new Promise((resolve, reject) => { const script = document.createElement("script"); script.src = "/mermaid.js";
  script.onload = () => { mermaid.initialize({ startOnLoad: false }); resolve(true); }; script.onerror = reject; document.head.append(script); })`);
let broken = 0;
for (const [index, source] of blocks.entries()) {
  const error = await page.evaluate(`mermaid.render("m${index}", ${JSON.stringify(source)}).then(({ svg }) => { document.body.innerHTML = svg; return ""; }, (error) => String(error.message ?? error))`);
  console.log(`mermaid ${index + 1} of ${blocks.length}: ${error || "renders"}`);
  if (error) broken += 1;
  else await page.capture(`mermaid-${index + 1}`);
}
if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
server.close();
process.exit(broken || !blocks.length ? 1 : 0);
