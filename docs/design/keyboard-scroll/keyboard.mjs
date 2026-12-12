// The chat log while the iPhone's keyboard opens and closes, in WebKit: `node keyboard.mjs` with
// PLAYWRIGHT_DIR set to a folder that has the `playwright` package (not a repo dependency) and
// `WSX_LIB` optionally a lib.js to try instead of the page's (the "before" run). Not a test: it is
// the picture of docs/design/keyboard-scroll/README.md (`CAPTURE=<prefix>` also saves the screen of
// each reader with the keyboard up: the part of the page above the keyboard); the test is tests/follow.test.mjs.
// The page is the real app.css, the real lib.js `useFollowEnd` and the real main.js `followViewport`
// (cut out of the file); only `window.visualViewport` is a stand-in that steps the way iOS does:
// height and offsetTop change, `resize` and `scroll` after each step.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";

const web = new URL("../../../crates/wsx-web/web/", import.meta.url).pathname;
const { webkit } = createRequire(`${process.env.PLAYWRIGHT_DIR}/`)("playwright");
const main = fs.readFileSync(path.join(web, "main.js"), "utf8");
const follow = main.match(/^const SHORT_HEIGHT[\s\S]*?^}\n/m)?.[0];
if (!follow) throw new Error("followViewport is not in main.js any more");

const fixture = `<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<link rel="stylesheet" href="/app.css"><style>:root{--space-1:4px;--space-2:8px;--space-3:12px;--space-4:16px;--border-width:1px;--color-bg:#fff;--color-text:#000}.row{background:#eef;border-bottom:1px solid #99c}</style></head>
<body><div id="app" class="app"></div><script type="module">
import { html, render, useFollowEnd } from "/lib.js";
${follow}
followViewport();
function Chat() {
  const { log, scrolled } = useFollowEnd("keyboard", true);
  return html\`<main class="chat"><div class="log-wrap"><div class="log" ref=\${log} onScroll=\${scrolled}>
    \${Array.from({ length: 40 }, (_, i) => html\`<div key=\${i} data-key=\${"r" + i} class="row" style="height:60px;flex:none">row \${i}</div>\`)}</div></div>
    <div class="composer"><textarea class="composer-field" rows="1"></textarea></div></main>\`;
}
render(html\`<\${Chat}/>\`, document.getElementById("app"));
</script></body></html>`;
const server = http.createServer((req, res) => {
  const name = req.url.split("?")[0];
  if (name === "/") { res.setHeader("content-type", "text/html"); return res.end(fixture); }
  let file = name === "/lib.js" && process.env.WSX_LIB ? process.env.WSX_LIB : path.join(web, name);
  if (!fs.existsSync(file)) file = path.join(web, "vendor", name);
  if (!fs.existsSync(file)) { res.statusCode = 404; return res.end(); }
  res.setHeader("content-type", file.endsWith(".css") ? "text/css" : "text/javascript");
  res.end(fs.readFileSync(file));
}).listen(0);

const browser = await webkit.launch();
const context = await browser.newContext({ viewport: { width: 390, height: 800 } });
await context.addInitScript(`
  const vv = Object.assign(new EventTarget(), { height: 800, width: 390, offsetTop: 0, offsetLeft: 0, scale: 1 });
  Object.defineProperty(window, "visualViewport", { value: vv });
  window.__vv = vv;`);
const page = await context.newPage();
page.on("pageerror", (error) => { throw error; });
const viewport = (height, top) => page.evaluate(([height, top]) => {
  const vv = window.__vv;
  [vv.height, vv.offsetTop] = [height, top];
  vv.dispatchEvent(new Event("resize"));
  vv.dispatchEvent(new Event("scroll"));
  window.dispatchEvent(new Event("scroll"));
}, [height, top]);
// ^ The row at the log's bottom edge and how far its bottom is above the log's bottom.
const measure = () => page.evaluate(() => {
  const log = document.querySelector(".log");
  const edge = log.getBoundingClientRect().bottom;
  const row = [...log.children].filter((child) => child.getBoundingClientRect().top < edge).at(-1);
  return { row: row.dataset.key, above: Math.round(edge - row.getBoundingClientRect().bottom), box: log.clientHeight, end: Math.round(log.scrollHeight - log.clientHeight - log.scrollTop) };
});
let failed = false;
for (const [name, up] of [["at the end", 0], ["40 px up", 40], ["in the middle", 400]]) {
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
  await page.waitForSelector(".log .row");
  await page.waitForTimeout(100);
  await page.evaluate((up) => { const log = document.querySelector(".log"); log.scrollTop = log.scrollHeight - log.clientHeight - up; }, up);
  await page.waitForTimeout(100);
  const before = await measure();
  await page.focus("textarea");
  for (const [height, top] of [[760, 0], [700, 40], [600, 140], [480, 320]]) { await viewport(height, top); await page.waitForTimeout(30); }
  await page.waitForTimeout(100);
  const open = await measure();
  if (process.env.CAPTURE) {
    // ^ What the phone shows above the keyboard: the visual viewport's part of the page.
    const clip = await page.evaluate(() => ({ x: 0, y: window.__vv.offsetTop, width: 390, height: window.__vv.height }));
    await page.screenshot({ path: `${process.env.CAPTURE}-${name.replaceAll(" ", "-")}.png`, clip });
  }
  await viewport(800, 0);
  await page.evaluate(() => document.activeElement.blur());
  await page.waitForTimeout(600);
  const closed = await measure();
  // ^ A reader within 80 px of the end stays at the end; any other reader's bottom row stays at the bottom edge.
  const kept = up < 80 ? open.end === 0 && closed.end === 0 : open.row === before.row && open.above === before.above && closed.row === before.row && closed.above === before.above;
  if (!kept) failed = true;
  console.log(`${kept ? "ok  " : "FAIL"} ${name}: bottom row ${before.row} (${before.above} px above) -> keyboard up ${open.row} (${open.above} px, box ${open.box}) -> closed ${closed.row} (${closed.above} px)`);
}
await browser.close();
server.close();
process.exit(failed ? 1 : 0);
