// Renders the mockups of docs/design/private-chats/README.md at 390 px (2x) and 1280 px, light and dark,
// and lints each with scripts/design-lint.js. Run: node docs/design/private-chats/render.mjs In a task boundary Chrome needs --no-sandbox (CHROME_BIN=a wrapper that adds it).
// Another design's mock.html and pictures: node docs/design/private-chats/render.mjs <its folder> <screen>... (docs/design/private-copy).
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launch } from "../../../scripts/web-cdp.mjs";

const own = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(own, "../../..");
const [folder, ...named] = process.argv.slice(2);
const here = folder ? path.resolve(folder) : own;
const screens = named.length ? named : ["home", "new", "remote", "chat"];
const web = path.join(root, "crates/wsx-web/web");
const work = path.join(root, ".work", path.basename(here));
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
  setTimeout(() => page.problems.length && console.log(page.problems.join("\n")), 8000).unref();
  await page.send("Page.navigate", { url });
  await page.until(`location.href === ${JSON.stringify(url)} && document.readyState === 'complete' && (${ready})`, url);
};
const SIZES = [[390, 844, 2], [1280, 800, 1]];
const lints = [];
for (const [width, height, scale] of SIZES) {
  await page.viewport(width, height, scale);
  for (scheme of ["dark", "light"]) {
    for (const screen of screens) {
      const name = `${screen}-${width}-${scheme}`;
      await open(`${base}/${path.relative(root, here)}/mock.html?screen=${screen}${width >= 900 ? "&wide" : ""}&at=${name}`,
        "window.mockReady && [...document.images].every((image) => image.complete && image.naturalWidth)");
      // ^ Past the sheet's entrance.
      await new Promise((resolve) => setTimeout(resolve, 700));
      await page.evaluate(`globalThis.DESIGN_LINT = ${JSON.stringify({ touch: width < 900, gutter: 16, keep })}`);
      const result = await page.evaluate(lintSource);
      const errors = result.findings.filter((finding) => finding.level === "error" && !finding.kept);
      lints.push({ name, counts: result.counts, findings: result.findings });
      console.log(`lint ${name}: ${errors.length} errors, ${result.counts.warn} warns`);
      for (const error of errors) console.log(`  ${JSON.stringify(error)}`);
      fs.writeFileSync(path.join(here, `${name}.png`), await page.capture(name));
    }
  }
}
fs.writeFileSync(path.join(work, "design-lint.json"), JSON.stringify(lints, null, 1));

if (page.problems.length) console.log(page.problems.join("\n"));
await page.cleanup();
server.close();
process.exit(lints.some((lint) => lint.findings.some((f) => f.level === "error" && !f.kept)) ? 1 : 0);
