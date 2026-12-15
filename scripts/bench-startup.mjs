// Web half of scripts/bench-startup.sh: how long a phone waits from navigation to Home's rows, cold
// (first visit: no HTTP cache, no service worker, cookie kept) and warm (the second visit). Headless
// Chrome behind a shaped link and CPU. A bench, never a test.
//   node scripts/bench-startup.mjs <site url> <pairing code> [runs]
import fs from "node:fs";
import http from "node:http";
import http2 from "node:http2";
import { launch, pair } from "./web-cdp.mjs";

const [url, code, runs = "3", upstream = "4696", tls = ""] = process.argv.slice(2);
const RTT = Number(process.env.BENCH_RTT_MS ?? 70);
const KBPS = Number(process.env.BENCH_KBPS ?? 1250); // 10 Mbit/s down
const CPU = Number(process.env.BENCH_CPU ?? 4); // a phone's CPU against this machine's
// The phone's link, between Chrome and the site, so the service worker's own requests are shaped too
// (CDP's network emulation reaches only the page's): every reply waits one RTT (half before the request
// is passed on, half after the reply head) and its body takes its size / KBPS on one shared link; an
// event stream's chunks wait half an RTT. The site listens on <upstream> and answers to this URL's host.
// The link speaks HTTP/2 over a certificate of the bench's own, as `tailscale serve` does: one connection
// carries every request, where HTTP/1.1 would open 6 and queue the rest behind round trips.
const CONNECTION = new Set(["connection", "transfer-encoding", "keep-alive", "upgrade", "proxy-connection"]);
function shaper(port, to) {
  let linkFree = 0;
  const [key, cert] = tls.split(",").map((file) => fs.readFileSync(file));
  http2.createSecureServer({ key, cert, allowHTTP1: true }, (req, res) => {
    const headers = Object.fromEntries(Object.entries(req.headers).filter(([name]) => !name.startsWith(":")));
    headers.host = req.headers[":authority"] ?? req.headers.host;
    setTimeout(() => {
      const up = http.request({ host: "127.0.0.1", port: to, method: req.method, path: req.url, headers }, (reply) => {
        const sent = Object.fromEntries(Object.entries(reply.headers).filter(([name]) => !CONNECTION.has(name)));
        const stream = String(reply.headers["content-type"]).startsWith("text/event-stream");
        setTimeout(() => {
          res.writeHead(reply.statusCode, sent);
          if (stream) reply.on("data", (chunk) => setTimeout(() => res.write(chunk), RTT / 2)).on("end", () => res.end());
        }, RTT / 2);
        if (stream) return;
        const parts = [];
        reply.on("data", (chunk) => parts.push(chunk));
        reply.on("end", () => {
          const body = Buffer.concat(parts);
          const at = Math.max(Date.now() + RTT / 2, linkFree);
          linkFree = at + (body.length / (KBPS * 1024)) * 1000;
          setTimeout(() => res.end(body), linkFree - Date.now());
        });
      });
      up.on("error", () => res.destroy());
      req.pipe(up);
    }, RTT / 2);
  }).listen(port, "127.0.0.1");
}
shaper(Number(new URL(url).port), Number(upstream));

const ROWS = ".home-row, .chat-row";

const page = await launch({ captures: process.env.TMPDIR ?? "/tmp", prefix: "bench-", timeoutSeconds: 600 });
const { send, evaluate } = page;
await page.viewport(390, 844, 3);
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// Injected into every document before its scripts: when the first row and the first anything painted.
await send("Page.addScriptToEvaluateOnNewDocument", { source: `(() => {
  const mark = (window.__bench = { rows: null, app: null });
  new MutationObserver(() => {
    const at = performance.now();
    if (mark.app == null && document.querySelector(".app")) mark.app = at;
    if (mark.rows == null && document.querySelector(${JSON.stringify(ROWS)})) { mark.rows = at; requestAnimationFrame(() => requestAnimationFrame(() => { mark.painted = performance.now(); })); }
  }).observe(document, { childList: true, subtree: true });
})()` });

async function visit() {
  await send("Page.navigate", { url: "about:blank" });
  await pause(300);
  await send("Page.navigate", { url: url.split("#")[0] });
  await page.until("window.__bench?.painted != null", "Home's rows never painted", 300, 100);
  await pause(1500); // the stream and late requests settle
  return evaluate(`(() => {
    const nav = performance.getEntriesByType("navigation")[0];
    const paint = Object.fromEntries(performance.getEntriesByType("paint").map((entry) => [entry.name, entry.startTime]));
    const res = performance.getEntriesByType("resource").map((entry) => ({
      name: entry.name.replace(location.origin, ""), start: entry.startTime, end: entry.responseEnd, size: entry.transferSize, body: entry.encodedBodySize, kind: entry.initiatorType,
    }));
    return { mark: window.__bench, nav: { response: nav.responseEnd, dcl: nav.domContentLoadedEventEnd }, paint, res,
      sw: navigator.serviceWorker?.controller != null };
  })()`);
}

// Longest chain of module requests: a module starts only after one it was imported by ended.
function depth(modules) {
  const sorted = [...modules].sort((a, b) => a.start - b.start);
  const level = new Map();
  for (const entry of sorted) {
    const parents = sorted.filter((other) => other !== entry && other.end <= entry.start + 1);
    level.set(entry, 1 + Math.max(0, ...parents.map((parent) => level.get(parent) ?? 0)));
  }
  return Math.max(0, ...level.values());
}

function summarize(run) {
  const { res, mark, nav } = run;
  const first = (pattern) => res.find((entry) => pattern.test(entry.name));
  const modules = res.filter((entry) => /\/assets\/[0-9a-f]+\/.*\.js$/.test(entry.name));
  const api = (pattern) => res.find((entry) => pattern.test(entry.name));
  const row = { html: nav.response, main_js: first(/main\.js$/)?.end, modules: modules.length,
    modules_done: Math.max(...modules.map((entry) => entry.end)), depth: depth(modules),
    from_cache: modules.filter((entry) => entry.size === 0).length,
    session: api(/api\/session/)?.end, tasks: api(/api\/tasks$/)?.end, events: api(/api\/events/)?.start,
    presence: api(/api\/presence/)?.end, rows_painted: mark.painted, bytes: modules.reduce((sum, entry) => sum + entry.size, 0), sw: run.sw };
  if (process.env.BENCH_DETAIL) row.resources = res.map((entry) => `${Math.round(entry.start)}-${Math.round(entry.end)} ${entry.size}B/${entry.body} ${entry.name}`);
  return row;
}

const out = { rtt_ms: RTT, kbps: KBPS, cpu: CPU, cold: [], warm: [] };
// The first visit pairs, and the page's own load fills the caches the cold runs then drop.
await pair(page, url.split("#")[0], code);
await pause(1500);
await send("Emulation.setCPUThrottlingRate", { rate: CPU });
for (let run = 0; run < Number(runs); run++) {
  await send("Network.clearBrowserCache");
  await send("Storage.clearDataForOrigin", { origin: new URL(url).origin, storageTypes: "cache_storage,service_workers,local_storage" });
  out.cold.push(summarize(await visit()));
  await pause(2000); // the worker installs and fills its cache
  await visit(); // the first warm visit may still fill caches
  out.warm.push(summarize(await visit()));
}
// The median of each phase, in ms from navigation: the table the plan and the results quote.
const median = (rows, key) => {
  const values = rows.map((row) => row[key]).filter((value) => typeof value === "number").sort((a, b) => a - b);
  return values.length ? Math.round(values[Math.floor(values.length / 2)]) : null;
};
const keys = ["html", "main_js", "modules_done", "session", "tasks", "rows_painted", "modules", "depth", "bytes"];
console.log(`${"phase (ms from navigation)".padEnd(28)}${"cold".padStart(8)}${"warm".padStart(8)}`);
for (const key of keys) console.log(`${key.padEnd(28)}${String(median(out.cold, key)).padStart(8)}${String(median(out.warm, key)).padStart(8)}`);
console.log(JSON.stringify(out));
await page.cleanup();
process.exit(0);
