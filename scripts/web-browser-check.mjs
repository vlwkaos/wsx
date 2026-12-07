#!/usr/bin/env node
// Real-browser check of the page: every screen and agent state at three sizes, driven
// over the Chrome DevTools Protocol. Called by `test-web-client.py --browser`.
//   tour <site-url> <code> <empty-site-url> <code> <sessions-json> <capture-dir> [slop-audit.js]
//   down <site-url> <code> <capture-dir> [slop-audit.js]     (wsxd is stopped)
// Each capture is saved with the slop audit of /ui-view-standards beside it.
import fs from "node:fs";
import path from "node:path";
import { designLint, fingerPath, jumps, launch, mobileAudit, pair, pause, shooter, soundCheck, thumbArc } from "./web-cdp.mjs";

const [mode, siteUrl, code, ...rest] = process.argv.slice(2);
//   restart <site-url> <code> <capture-dir> <signal-dir> [slop-audit.js]   (the caller restarts the server)
const [emptyUrl, emptyCode, sessionsJson, captures, auditPath] = mode === "tour" ? rest
  : mode === "restart" ? [null, null, "{}", rest[0], rest[2]] : [null, null, "{}", ...rest];
const ids = JSON.parse(sessionsJson);
const cdp = await launch({
  captures, prefix: "", timeoutSeconds: mode === "tour" ? 420 : 100,
});
const { send, evaluate, until, untilApi, viewport, capture, fail, cleanup, problems, go, text, count, key, keyboard, watch, watched, setMotion } = cdp;
const auditSource = auditPath ? fs.readFileSync(auditPath, "utf8") : null;
const mobileSource = mobileAudit().source;
// The main screens that get the design lint (scripts/design-lint.js), at 390x844 and 1280x800 only.
const linter = designLint({ evaluate, setMotion, captures, file: "browser" });
const LINTED = new Set(["inbox", "inbox-light", "projects", "projects-light", "project", "project-light", "chat-end", "chat-end-light",
  "files", "files-markdown", "settings", "settings-light", "settings-ui-light", "settings-ui-dark", "chat-queue-gaps", "chat-sent-gaps"]);
const SIZES = [[320, 568, 2], [390, 844, 2], [1280, 800, 1]];
let size = SIZES[0];
const phone = () => size[0] < 600;

// The colour the screen shows at one point, in CSS px, read from a one-pixel capture: a
// sandboxed frame cannot be read from the page.
async function pixel(x, y) {
  const { data } = await send("Page.captureScreenshot", { format: "png", clip: { x, y, width: 1, height: 1, scale: 1 } });
  return evaluate(`(async () => {
    const bytes = Uint8Array.from(atob(${JSON.stringify(data)}), (char) => char.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const context = new OffscreenCanvas(1, 1).getContext("2d");
    context.drawImage(bitmap, 0, 0);
    return [...context.getImageData(0, 0, 1, 1).data.slice(0, 3)];
  })()`);
}
const near = (seen, want) => seen.every((value, index) => Math.abs(value - want[index]) <= 8);

const shot = shooter(cdp, { captures, prefix: "", size: () => size, fileOf: (name) => `${size[0]}-${name}`, linter, linted: LINTED, auditSource, mobileSource,
  record: (file, mobile) => mobile && console.log(`mobile audit ${file} at ${mobile.viewport.join("x")}: contentShare ${mobile.contentShare}, smallTargets ${mobile.smallTargets.count} ${JSON.stringify(mobile.smallTargets.items.map((item) => `${item.label || item.el} ${item.size.join("x")}`))}, tinyText ${mobile.tinyText.count}, outsideGutter ${mobile.outsideGutter.count}`) });
// The composer enlarged three times, to judge its insets and the round Send.
async function zoom(name) {
  const box = await evaluate("(({ x, y, width, height }) => ({ x, y, width, height }))(document.querySelector('.composer').getBoundingClientRect())");
  await capture(`${size[0]}-${name}-zoom`, { ...box, scale: 3 });
}
// ^ The wide layout's rail is a list of its own, and a tall question sheet is bounded: both may scroll.
const sound = soundCheck(cdp, () => size, { free: ".crumbs, .terminal-keys, .row-slide, .code, .xterm, .code-block pre, .table-wrap, .diagram, .question-screen", apart: ".rail, .question, .slash" });
// A focused text field on a phone must not make the browser zoom or pan:
// iOS zooms when the field's font is below 16 px.
async function steadyOnFocus(selector, label) {
  const seen = await evaluate(`(() => { const field = document.querySelector(${JSON.stringify(selector)}); field.focus();
    return { focused: document.activeElement === field, font: parseFloat(getComputedStyle(field).fontSize),
      scale: visualViewport.scale, left: document.scrollingElement.scrollLeft, top: document.scrollingElement.scrollTop }; })()`);
  if (!seen.focused || (phone() && seen.font < 16) || seen.scale !== 1 || seen.left !== 0 || seen.top !== 0) {
    await fail(`${label} zooms or scrolls the page on focus at ${size[0]} px: ${JSON.stringify(seen)}`);
  }
}
// Type into the composer as an input event does.
const typeInto = (value) => evaluate(`(() => { const field = document.querySelector('.composer-field'); field.focus();
  field.value = ${JSON.stringify(value)}; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
// Paste into a text box: a ClipboardEvent that carries a DataTransfer, as a browser sends it.
// "image" is a small PNG named "image.png", as iOS and Chrome name a pasted screenshot; any
// other value is plain text. It returns false when the page cancelled the paste.
const pasteInto = (selector, what) => evaluate(`(async () => {
  const data = new DataTransfer();
  if (${JSON.stringify(what)} === 'image') {
    const canvas = Object.assign(document.createElement('canvas'), { width: 8, height: 8 });
    canvas.getContext('2d').fillRect(0, 0, 4, 4);
    data.items.add(new File([await new Promise((done) => canvas.toBlob(done, 'image/png'))], 'image.png', { type: 'image/png' }));
  } else data.setData('text/plain', ${JSON.stringify(what)});
  const field = document.querySelector(${JSON.stringify(selector)});
  field.focus();
  return field.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
})()`);
async function pairForm(url, pairingCode) {
  await pair(cdp, url, pairingCode, { form: async () => {
    await sound("pairing form");
    await steadyOnFocus("#pair-code", "the pairing code field");
    await steadyOnFocus("#pair-name", "the device name field");
  } });
  if (await evaluate("document.cookie.includes('wsx_web')")) await fail("credential cookie is readable by scripts");
}
async function resize(next) {
  size = next;
  await viewport(...next);
  await pause(250);
}

// The page's root holds the app and nothing else: index.html's "Loading…" placeholder,
// the pairing form and the error page are gone once the app runs.
async function alone(label) {
  await until("!!document.querySelector('.app')", `${label}: the app did not open`);
  const roots = await evaluate("[...document.querySelector('#app').children].map((node) => node.tagName.toLowerCase() + '.' + node.className)");
  if (roots.join() !== "div.app" || (await count(".pair"))) await fail(`${label}: the page root holds ${JSON.stringify(roots)}`);
  await sound(label);
}

if (mode === "restart") {
  const signals = rest[1];
  await resize(SIZES[1]);
  await pairForm(siteUrl, code);
  await alone("after pairing");
  await evaluate("navigator.serviceWorker.ready.then(() => true)");
  await until("!!navigator.serviceWorker.controller", "the service worker does not control the page");
  await send("Page.reload");
  await alone("a reload of a paired page");
  await go("#/projects");
  await until("!!document.querySelector('.row-open')", "the projects did not open");
  await send("Page.reload");
  await alone("a reload on another screen");
  await shot("reload");
  // A draft in a chat, then the server comes back as another build (docs/web-client.md "Build").
  await go("#/");
  const finished = "[...document.querySelectorAll('.row')].find((row) => /^done/.test(row.querySelector('.row-state')?.textContent.trim() ?? ''))";
  await until(`!!${finished}`, "no finished session in the inbox");
  const chatLink = await evaluate(`${finished}.querySelector('a').getAttribute('href')`);
  await go(chatLink);
  await until("!!document.querySelector('.composer-field:not([disabled])')", "the finished session's composer did not open");
  await typeInto("typed before the new build");
  const buildA = await evaluate("new URL(document.querySelector('script[type=module]').src).pathname.split('/').at(-2)");
  // ^ docs/web-client.md "Notices": a restart like a deploy's shows no "Connection lost".
  await evaluate("window.offlineSeen = false; new MutationObserver(() => { window.offlineSeen ||= !!document.querySelector('.notice[data-offline]'); }).observe(document.body, { subtree: true, childList: true, attributes: true }); true");
  // The caller adds a reply to this chat while the server is away.
  fs.writeFileSync(path.join(signals, "request"), `restart ${chatLink.match(/\d+/)[0]}\n`);
  for (let attempt = 0; !fs.existsSync(path.join(signals, "done")); attempt++) {
    if (attempt > 600) await fail("the server was not restarted");
    await pause(100);
  }
  await until("document.querySelector('.log')?.textContent.includes('written while the server was away')", "the chat did not read the reply it missed while the server was away", 100);
  if (await evaluate("window.offlineSeen")) await fail("a server restart showed Connection lost");
  // The page says so once and does not reload by itself: the draft stays in the field.
  await until("!!document.querySelector('.build-pill')", "the page did not offer the new build", 300);
  if ((await evaluate("document.querySelector('.composer-field').value")) !== "typed before the new build") await fail("the offer of a new build took the draft");
  await sound("new build offered");
  await shot("new-build");
  const buildB = (await evaluate("fetch('api/session').then((r) => r.json())")).build.id;
  if (buildB === buildA) await fail(`the server came back as the same build ${buildA}`);
  await evaluate("document.querySelector('.build-pill').click()");
  await until(`new URL(document.querySelector('script[type=module]')?.src ?? location.href).pathname.includes('/${buildB}/') && !!document.querySelector('.app')`, "Reload did not load the new build", 300);
  if (await count(".build-pill")) await fail("the new build still offers a reload");
  // ^ The new build's app opens before the chat draws its composer; its draft is set as it opens.
  await until("!!document.querySelector('.composer-field')", "the chat's composer did not open after the reload");
  if ((await evaluate("document.querySelector('.composer-field').value")) !== "typed before the new build") await fail("the draft did not survive the reload");
  await go("#/settings");
  await until("!!document.querySelector('.version')", "Settings shows no version");
  // ^ One line of version and build; the page files and the start time are one fold below it.
  const facts = await evaluate("Object.fromEntries([...document.querySelectorAll('.facts dt')].map((dt) => [dt.textContent, dt.nextElementSibling.textContent]))");
  const line = await evaluate("document.querySelector('.version').textContent");
  const shown = facts["Page files"] ?? line.split(" · ")[1];
  if (!/^wsx \d+\.\d+\.\d+ · \S+$/.test(line) || shown !== buildB || !facts["Server started"] || facts.Build || await evaluate("document.querySelector('.version-more').open") || await count(".settings .actions .muted code")) await fail(`Settings does not show build ${buildB}: ${line} ${JSON.stringify(facts)}`);
  await shot("settings-version");
  // Leave no draft for the later checks.
  await go(chatLink);
  await until("!!document.querySelector('.composer-field:not([disabled])')", "the chat did not reopen");
  await typeInto("");
  await send("Page.reload");
  await alone("a reload after a server restart");
  await shot("reload-after-restart");
  for (const next of [SIZES[2]]) {
    await resize(next);
    await send("Page.reload");
    await alone("a wide reload after a server restart");
  }
  // The restart cuts the open event stream once; the page reconnects by itself. A request that
  // the open chat sends while the server is down is refused once (ERR_CONNECTION_REFUSED).
  const defects = problems.filter((problem) => !/status of 401/.test(problem) && !/ERR_INCOMPLETE_CHUNKED_ENCODING \S+\/api\/events(\?page=\S+)?$/.test(problem) && !/ERR_CONNECTION_REFUSED \S+\/api\/\S+$/.test(problem));
  if (defects.length) await fail(`console errors: ${defects.join(" | ")}`);
  console.log("paired page reloaded with its service worker, on two screens, after a server restart and wide: the app alone in the page root");
  await cleanup();
  process.exit(0);
}

// The project screen's shell (docs/web-client-tasks.md "Project screen"): an icon at every width; it opens the project's shell in the terminal, and again the same session.
//   shell <site-url> <code> <capture-dir> <slop-audit.js or ""> <project-id>
if (mode === "shell") {
  const project = Number(rest[2]);
  const button = ".bar-tools .project-shell";
  await resize(SIZES[1]);
  await pairForm(siteUrl, code);
  const opened = [];
  for (const next of [SIZES[1], SIZES[2]]) {
    await resize(next);
    await go(`#/p/${project}`);
    await until(`!!document.querySelector(${JSON.stringify(button)})`, `the project screen has no shell button at ${size[0]} px`);
    await capture(`project-shell-header-${size[0]}`);
    await evaluate(`document.querySelector(${JSON.stringify(button)}).click()`);
    await until("/^#\\/s\\/\\d+\\/terminal$/.test(location.hash) && !!document.querySelector('.terminal-host')", `the shell button did not open a terminal at ${size[0]} px`);
    opened.push(Number(await evaluate("location.hash.split('/')[2]")));
  }
  if (opened[0] !== opened[1]) await fail(`the shell button opened sessions ${opened.join(" and ")}`);
  console.log(`project shell: the icon at 390 px and at 1280 px; it opens session ${opened[0]} in the terminal, the same both times`);
  await cleanup();
  process.exit(0);
}

if (mode === "down") {
  await resize(SIZES[1]);
  await pairForm(siteUrl, code);
  for (const next of SIZES) {
    await resize(next);
    await until("document.querySelector('#app').innerText.includes('wsx is not running on the host')", "the page does not say that wsx is stopped");
    await sound("daemon unavailable");
    await shot("daemon-down");
  }
  console.log("page with wsxd stopped: says so at 320, 390 and 1280 px");
  await cleanup();
  process.exit(0);
}

async function inbox() {
  await go("#/");
  await until("document.querySelectorAll('.row').length >= 8", "the inbox did not list the sessions");
  const labels = await text(".label");
  if (labels.join() !== "Needs you,Running,Finished,Sessions") await fail(`inbox sections are ${labels}`);
  const sections = await evaluate(`Object.fromEntries([...document.querySelectorAll('section')].map((section) => [section.getAttribute('aria-label'),
    [...section.querySelectorAll('.row')].map((row) => ({ work: [...row.querySelector('.row-work').children].map((node) => node.textContent).join(' '),
      session: row.querySelector('.row-context')?.textContent ?? null,
      state: row.querySelector('.row-state').textContent.trim().replace(/\\s+/g, ' '), activity: row.querySelector('.row-activity')?.textContent ?? null,
      })) ]))`);
  const states = (name) => sections[name].map((row) => row.state.replace(/ ?\d.*$/, "")).sort().join();
  if (states("Needs you") !== "error,exited,needs input,needs input") await fail(`Needs you shows ${JSON.stringify(sections["Needs you"])}`);
  const running = sections.Running[0];
  if (sections.Running.length !== 1 || running.activity !== "List the files" || !/^working ?\d+[smh]/.test(running.state)) await fail(`Running shows ${JSON.stringify(sections.Running)}`);
  // The work first, the session under it. Every session here is in one project, so the rows leave
  // the project out (docs/web-client.md, a list whose sessions all share one project).
  if (running.work !== "main" || running.session !== "release notes · claude") await fail(`the running row reads ${JSON.stringify(running)}`);
  if (sections.Sessions.find((row) => row.state === "idle")?.work !== "fix/login") await fail(`a row under its project heading repeats the project: ${JSON.stringify(sections.Sessions)}`);
  if (!sections.Finished.some((row) => /^done new$/.test(row.state))) await fail(`Finished marks nothing as new: ${JSON.stringify(sections.Finished)}`);
  // A shell is listed with its project, with no state group of its own.
  if (states("Sessions") !== "idle,open" || sections.Sessions[1].session !== "shell · shell") await fail(`Sessions shows ${JSON.stringify(sections.Sessions)}`);
  if (!(await count(`.scroll a[href="#/s/${ids.shell}/terminal"]`))) await fail("the inbox does not list the shell session on its terminal");
  // Opening a finished session and coming back moves no row, though it is no longer new.
  if (size === SIZES[0]) {
    const order = () => evaluate("[...document.querySelectorAll('.scroll .row-link')].map((node) => node.getAttribute('href')).join()");
    const before = await order();
    const opened = await evaluate(`(() => { const link = [...document.querySelectorAll('section[aria-label=Finished] .row-link')].find((node) => node.querySelector('.new'));
      link.click(); return link.getAttribute('href'); })()`);
    await until(`location.hash === ${JSON.stringify(opened)} && !!document.querySelector('.session .bar-label')`, "the finished session did not open");
    await until(`${JSON.stringify(opened.split("/")[2])} in JSON.parse(localStorage.getItem('wsx-seen') ?? '{}')`, "opening the chat did not record the session as seen");
    await evaluate("document.querySelector('.bar a.icon-button').click()");
    await until("location.hash === '#/' && document.querySelectorAll('.row').length >= 8", "Back did not return to the inbox");
    const after = await order();
    if (after !== before) await fail(`rows moved after a finished session was seen: ${before} then ${after}`);
    if (await evaluate(`!!document.querySelector('.scroll .row-link[href="${opened}"] .new')`)) await fail("the seen session is still new");
  }
  if ((await text(".group-name")).join() !== "design" || !(await count(".group-head .new-session"))) await fail("the Sessions group lacks its project or its New session action");
  // A touch slide to the left shows Remove at the row's right edge; it snaps back closed.
  // The removal itself is in test-web-client.py ("session remove").
  if (phone()) {
    const removeBox = () => evaluate(`(() => { const row = document.querySelector('.scroll .row-slide'); const r = row.querySelector('.row-remove').getBoundingClientRect();
      return { scrolled: Math.round(row.scrollLeft), right: Math.round(r.right), name: row.querySelector(".row-remove").getAttribute("aria-label"), filled: row.hasAttribute("data-open") }; })()`);
    const closed = await removeBox();
    if (closed.scrolled !== 0 || closed.filled) await fail(`Remove shows before a slide: ${JSON.stringify(closed)}`);
    // The slide starts on the row only once the row is in view, nothing covers that point and no
    // finite animation (the screen's fade-in) is still running.
    const aim = `(() => { const row = document.querySelector('.scroll .row-slide'); const r = row.getBoundingClientRect(); const [x, y] = [r.right - 40, r.top + r.height / 2];
      const moving = document.getAnimations().some((animation) => animation.effect.getComputedTiming().iterations !== Infinity);
      return r.width > 0 && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight && !moving && row.contains(document.elementFromPoint(x, y)) ? [x, y] : null; })()`;
    await until(`!!${aim}`, "the first row is not in view to slide");
    const start = await evaluate(aim);
    // ^ What the row receives, for a failure that says whether the touch reached the page.
    await evaluate(`(() => { const row = document.querySelector('.scroll .row-slide'); const seen = window.wsxSeen = {};
      window.wsxSlid = row;
      for (const type of ["touchstart", "touchmove", "touchend", "pointercancel", "scroll"]) row.addEventListener(type, () => { seen[type] = (seen[type] ?? 0) + 1; }, { passive: true }); })()`);
    // Explicit touch events, not Input.synthesizeScrollGesture: that gesture is paced by real time,
    // and on a loaded CI runner the row once stayed at scrollLeft 0 (runs 42341262262, 42348613484).
    const touch = (type, x) => send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y: start[1] }] });
    await touch("touchStart", start[0]);
    for (let step = 1; step <= 8; step++) await touch("touchMove", start[0] - step * 20);
    await touch("touchEnd");
    const slide = "(() => { const row = document.querySelector('.scroll .row-slide'); return { left: row.scrollLeft, same: row === window.wsxSlid, top: Math.round(row.getBoundingClientRect().top), page: document.querySelector('.scroll').scrollTop, seen: window.wsxSeen, width: innerWidth, scale: visualViewport.scale }; })()";
    await until(`${slide}.left > 0`, async () => `a slide did not move the row (from ${JSON.stringify(start)}: ${JSON.stringify(await evaluate(slide))})`);
    // ^ The row settles with a smooth scroll (interact.js `slideEnd`): a loaded page reads it half way (26 of 52 px) after a fixed pause, so the box is read once it is at the edge or after 4 s.
    for (let attempt = 0; attempt < 40 && (await removeBox()).right !== size[0]; attempt++) await pause(100);
    const open = await removeBox();
    if (!open.filled || !/^Remove session /.test(open.name)) await fail(`a slide did not open Remove: ${JSON.stringify(open)}`);
    await shot("inbox-remove");
    await evaluate("document.querySelector('.scroll .row-slide').scrollTo({ left: 0 })");
    // A slide a person means is not snapped back (interact.js `commits`, task 499): a short slow drag, a thumb's
    // arc and a flick open the row, a drag of 20 px leaves it closed (a touch under the slop is a tap, and opens the session); an open row closes by a drag back.
    const settled = (open, what) => until(`(() => { const row = document.querySelector('.scroll .row-slide'); const room = row.scrollWidth - row.clientWidth;
      return ${open ? "Math.abs(row.scrollLeft - room) < 1" : "row.scrollLeft === 0"} && !row.style.scrollSnapType; })()`, async () => `${what}: the row did not settle ${open ? "open" : "closed"}: ${JSON.stringify(await removeBox())}`);
    const aimed = async () => { await until(`!!${aim}`, "the first row is not in view to slide"); const [x, y] = await evaluate(aim); return { x, y }; };
    for (const [what, path, open] of [
      ["a slow drag of 38 px", thumbArc(0, -38, 8, 500), true],
      ["a 30 degree arc", thumbArc(30, -60, 8, 400), true],
      ["a 40 degree arc", thumbArc(40, -60, 8, 400), true],
      ["a flick of 40 px in 120 ms", thumbArc(20, -40, 4, 120), true],
      ["a short drag of 20 px", thumbArc(0, -20, 4, 300), false],
      // ^ A quick short drag starts a fling that went on past the snap's return and opened the row (interact.js `slideEnd`).
      ["a quick short drag of 20 px in 80 ms", thumbArc(0, -20, 4, 80), false],
    ]) {
      await fingerPath({ send }, await aimed(), path);
      await settled(open, what);
      await evaluate("document.querySelector('.scroll .row-slide').scrollTo({ left: 0, behavior: 'instant' })");
      await settled(false, `${what}, then the reset`);
    }
    await evaluate("(() => { const row = document.querySelector('.scroll .row-slide'); row.scrollTo({ left: row.scrollWidth, behavior: 'instant' }); })()");
    await settled(true, "the row set open");
    await fingerPath({ send }, { x: size[0] / 2, y: (await aimed()).y }, thumbArc(0, 60, 8, 400));
    await settled(false, "the drag back");
  }
  // The elapsed time of a working session counts on the page.
  const before = await text("section[aria-label=Running] .time");
  await until(`[...document.querySelectorAll("section[aria-label=Running] .time")].map((node) => node.textContent.trim().replace(/\\s+/g, " ")).join() !== ${JSON.stringify(before.join())}`, "the elapsed time does not count");
  if (phone()) {
    // ^ m2 may run commands: the Machine tab is there (docs/panels.md "Machine panels").
    if ((await text(".tabbar a")).join() !== "Inbox,Projects,Machine,Settings" || (await text(".tabbar a[aria-current=page]")).join() !== "Inbox") await fail("the tab bar is wrong");
  } else if ((await count(".tabbar")) || !(await count(".rail")) || (await text(".placeholder")).join() !== "Choose a session.") {
    await fail("the wide layout lacks its rail or shows a tab bar");
  }
  await sound("inbox");
  await shot("inbox");
}

async function openSession(role, tab = "chat") {
  await go(`#/s/${ids[role]}/${tab}`);
  await until("!!document.querySelector('.session .bar-label')", `the ${role} session did not open`);
  if (phone() && (await count(".tabbar"))) await fail("the tab bar shows inside a session");
}

// Nothing the reader did not do moves the session's chat (docs/web-client-chat.md "Following the
// end"), read at every frame with CSS scroll anchoring off, as iOS Safari has none: at the end a
// message that grows keeps the end; scrolled up, a refresh of the same timeline, the keyboard
// opening and closing and "Show N earlier" keep the text in view where it is; a drag down the
// log into its last 80 px follows the finger (no leap to the end, no step back).
// It runs in the long chat at its end, before a find shows every row.
async function steadySession() {
  const moves = [];
  const end = "(() => { const log = document.querySelector('.log'); return log.scrollHeight - log.scrollTop - log.clientHeight; })()";
  await evaluate("document.querySelector('.log').style.overflowAnchor = 'none'");
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  await pause(200);
  await watch(end);
  await evaluate(`new Promise((done) => { const message = document.querySelector('.log > .bubble:last-of-type'); let left = 12;
    const grow = () => { message.append(Object.assign(document.createElement('p'), { textContent: 'A line that the agent writes while the reader is at the end.', className: 'grown' }));
      if (--left) requestAnimationFrame(grow); else done(); };
    requestAnimationFrame(grow); })`);
  await pause(200);
  const grown = Math.max(...(await watched()));
  await evaluate("document.querySelectorAll('.log .grown').forEach((node) => node.remove())");
  if (grown > 2) moves.push(`a message that grew left the end by ${Math.round(grown)} px in a frame`);
  // A drag down that reaches the last 80 px follows the finger to the end (lib.js `settle`, task 515):
  // the end is no step of its own, and the text does not go back.
  await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight - log.clientHeight - 300; log.dispatchEvent(new Event('scroll')); })()");
  await pause(300);
  await watch("document.querySelector('.log').scrollTop");
  const [fingerX, fingerY] = await evaluate("(() => { const box = document.querySelector('.log').getBoundingClientRect(); return [Math.round(box.left + 120), Math.round(box.top + box.height * 0.85)]; })()");
  const finger = (type, y) => send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x: fingerX, y }] });
  await finger("touchStart", fingerY);
  for (let step = 1; step <= 40; step++) {
    await finger("touchMove", fingerY - step * 10);
    await pause(16);
  }
  await finger("touchEnd");
  await pause(1200);
  const dragged = await watched();
  const stepsBack = dragged.filter((top, at) => at > 0 && top < dragged[at - 1] - 0.5).length;
  const leaps = jumps(dragged, 45);
  const reached = await evaluate(end);
  if (stepsBack || leaps.length || reached > 1) {
    await fail(`a drag down the chat did not follow the finger to its end: ${stepsBack} steps back, frames that leapt ${JSON.stringify(leaps)}, ${Math.round(reached)} px short of the end`);
  }
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  await pause(200);
  // ^ The probe is the first message wholly in view; its place in the log box must not change.
  const probe = "(() => { const log = document.querySelector('.log'); return document.querySelector('[data-follow-probe]').offsetTop - log.scrollTop; })()";
  const markProbe = `(() => { const log = document.querySelector('.log'), top = log.getBoundingClientRect().top;
    document.querySelector('[data-follow-probe]')?.removeAttribute('data-follow-probe');
    [...log.querySelectorAll(':scope > .bubble')].find((node) => node.getBoundingClientRect().top > top + 20).setAttribute('data-follow-probe', ''); })()`;
  await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight - log.clientHeight * 2; log.dispatchEvent(new Event('scroll')); })()"); await pause(200);
  await evaluate(markProbe); await watch(probe);
  // A refresh: a history event reads the same timeline again and renders it.
  await evaluate(`import(new URL('store.js', document.querySelector('script[type=module]').src)).then(({ events }) => {
    events.dispatchEvent(new CustomEvent('history', { detail: {} })); })`); await pause(600);
  // The keyboard as an iPhone 13 shows it: 508 px left, the visual viewport 336 px down the page.
  await evaluate("document.querySelector('.composer-field').focus({ preventScroll: true })"); await keyboard(508, 336); await pause(400);
  await evaluate("document.activeElement.blur()"); await keyboard(null); await pause(700);
  const read = await watched();
  const frames = jumps(read);
  if (frames.length || Math.abs(read.at(-1) - read[0]) > 3) moves.push(`scrolled up, a refresh and the keyboard moved the text in frames ${JSON.stringify(frames)}, from ${Math.round(read[0])} to ${Math.round(read.at(-1))} px`);
  // Show N earlier: the rows go in above, the message read stays where it is on the screen.
  await evaluate("document.querySelector('.log').scrollTop = 0"); await pause(200); await evaluate(markProbe);
  const onScreen = "document.querySelector('[data-follow-probe]').getBoundingClientRect().top"; await watch(onScreen);
  await evaluate("document.querySelector('.log-earlier').click()"); await pause(400);
  const earlier = jumps(await watched());
  if (earlier.length) moves.push(`Show earlier moved the message in view in frames ${JSON.stringify(earlier)}`);
  // ^ With the keyboard up at the end, a new line keeps the last row's gap above the composer (task 570).
  await evaluate("document.querySelector('.log').style.overflowAnchor = ''; document.querySelector('.composer-field').focus({ preventScroll: true })"); await keyboard(508, 336);
  await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; log.dispatchEvent(new Event('scroll')); })()"); await pause(400);
  const lines = [];
  for (const value of ["one line", "one line\ntwo lines", "one line\ntwo lines\n", "one line\ntwo lines\n\n", ""]) {
    await typeInto(value); await pause(300);
    lines.push(await evaluate(`(() => { const log = document.querySelector('.log'); return { last: Math.round([...log.querySelectorAll(':scope > .bubble')].at(-1).getBoundingClientRect().bottom),
      composer: Math.round(document.querySelector('.composer').getBoundingClientRect().top), end: Math.round(log.scrollHeight - log.scrollTop - log.clientHeight) }; })()`));
    if (value.endsWith("\n\n")) await shot("chat-composer-new-lines");
  }
  if (lines.some((line) => line.end > 1 || Math.abs(line.composer - line.last - (lines[0].composer - lines[0].last)) > 1) || lines.at(-1).composer !== lines[0].composer) moves.push(`a new line in the composer moved the end of the chat: ${JSON.stringify(lines)}`);
  await evaluate("document.activeElement.blur()"); await keyboard(null);
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  if (moves.length) await fail(`the session's chat moved without the reader: ${moves.join("; ")}`);
}

async function chats() {
  // Working: the running tool is in the working row only, with the elapsed time and Stop;
  // the step list holds the finished steps; a message waits.
  await openSession("working");
  // ^ The top row's model comes from the chat's data one render after the working row.
  await until("!!document.querySelector('.working') && !!document.querySelector('.queued') && !!document.querySelector('.bar-model')", "the working row, the queue or the model did not show");
  const working = await evaluate(`({ state: [...document.querySelector('.bar-state').childNodes].find((node) => node.nodeType === 3).textContent, model: document.querySelector('.bar-model')?.textContent ?? '', activity: document.querySelector('.working-activity').textContent,
    live: [...document.querySelectorAll('.steps[data-live] .step')].map((step) => step.textContent.trim().replace(/\\s+/g, ' ')),
    send: document.querySelector('.composer .button-primary').textContent, stop: [...document.querySelectorAll('.working button')].map((b) => b.textContent).join(),
    queued: document.querySelector('.queued-text').textContent, switch: [...document.querySelectorAll('.switch a')].map((a) => a.textContent.trim() + (a.getAttribute('aria-current') ? '*' : '')).join() })`);
  if (working.state !== "working" || working.model !== "claude-opus-5-5" || working.activity !== "List the files" || working.send !== "Queue" || working.stop !== "Stop"
    || working.queued !== "Also mention the new terminal in the notes" || working.switch !== "Chat*,Terminal"
    || working.live.join() !== "Thinking") {
    await fail(`the working chat is wrong: ${JSON.stringify(working)}`);
  }
  // ^ The model shows in the wide layout only.
  const bar = await evaluate(`({ model: getComputedStyle(document.querySelector('.bar-model')).display !== 'none', wide: !!document.querySelector('.app[data-wide]') })`);
  if (bar.model !== bar.wide) await fail(`the session top row shows the model on a phone: ${JSON.stringify(bar)}`);
  // An agent in error says so in the chat, where the reason of the exited state's "Claude exited." stands.
  await openSession("error");
  await until("!!document.querySelector('.chat .chat-notice')", "the chat of an agent in error does not say so");
  if ((await text(".chat .chat-notice")).join() !== "The agent stopped with an error.") await fail(`the error chat says ${await text(".chat .chat-notice")}`);
  await openSession("working");
  // ^ The top row draws before the chat's data: until the working row shows, the button says Send, not Queue.
  await until("!!document.querySelector('.working')", "the working row did not show again");
  // A `!` line runs in Claude's shell mode: from the `!` on, the composer is marked and the button says Run; it sends once a command follows.
  const typeInto = (text) => evaluate(`(() => { const field = document.querySelector('.composer-field'); field.value = ${JSON.stringify(text)};
    field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  const shellState = () => evaluate(`(() => { const composer = document.querySelector('.composer');
    return { shell: composer.hasAttribute('data-shell'), send: composer.querySelector('.send-text').textContent,
      off: composer.querySelector('.composer-send').disabled }; })()`);
  const plain = await shellState();
  await typeInto("!");
  await until("document.querySelector('.composer').hasAttribute('data-shell')", "a ! did not mark the composer");
  const bare = await shellState();
  await typeInto("! ls -la");
  const shelled = await shellState();
  await typeInto("! ls\nmore");
  const twoLines = await shellState();
  await typeInto("");
  if (!bare.shell || bare.send !== "Run" || !bare.off
    || !shelled.shell || shelled.send !== "Run" || shelled.off
    || twoLines.shell || twoLines.send !== "Queue") {
    await fail(`the shell line state is wrong: ${JSON.stringify({ plain, bare, shelled, twoLines })}`);
  }
  await sound("working chat");
  await shot("chat-working", ".composer .button-primary");

  if (size === SIZES[1]) {
    await openSession("idle");
    await until("!!document.querySelector('.composer-field:not([disabled])') && !!document.querySelector('.log .bubble, .log .empty')", "the idle composer is not ready");
    // The field is short; a tap anywhere on the card outside its buttons focuses it.
    await evaluate("document.activeElement?.blur(); document.querySelector('.composer-row').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true }))");
    if (!(await evaluate("document.activeElement === document.querySelector('.composer-field')"))) await fail("a tap on the composer card did not focus the field");
    await shot("composer");
    await zoom("composer");
    await typeInto("Check the login redirect on Safari.\nThen the cookie settings.\nThen write the notes.");
    await shot("composer-text");
    await zoom("composer-text");
    await typeInto("");
  }

  // A long conversation: opens at its end; scrolled up, a jump button shows.
  await openSession("long");
  // ^ A long log renders its newest 60 rows (chat.js RECENT_ROWS) under a "Show N earlier" button.
  await until("(document.querySelector('.log > .bubble:last-of-type')?.textContent ?? '').includes('Step 24 covers')", "the long conversation did not load");
  const recent = await evaluate(`({ rows: document.querySelectorAll('.log > :is(.bubble, details.steps)').length,
    earlier: document.querySelector('.log > .log-earlier')?.textContent.trim() ?? '', first: document.querySelector('.log > .bubble[data-side=out]')?.textContent.trim() ?? '' })`);
  if (recent.rows !== 60 || !/^Show [1-9]\d* earlier$/.test(recent.earlier) || recent.first.startsWith('Question 1:')) await fail(`the long chat does not render its newest 60 rows under Show earlier: ${JSON.stringify(recent)}`);
  const long = await evaluate(`(() => { const log = document.querySelector('.log');
    return { end: log.scrollHeight - log.scrollTop - log.clientHeight, wide: log.scrollWidth - log.clientWidth,
      steps: [...document.querySelectorAll('details.steps > summary')].slice(-4).map((node) => node.textContent.trim()),
      jump: !!document.querySelector('.jump'), labels: document.querySelector('.log').innerText.includes('Agent') }; })()`);
  if (long.end > 2 || long.wide > 0 || long.jump || long.labels) await fail(`the long chat does not open at its end, or a 300-character word widens it: ${JSON.stringify(long)}`);
  if (!long.steps.every((line) => /^\d+ steps?: [A-Z]/.test(line))) await fail(`the steps are wrong: ${JSON.stringify(long)}`);
  await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight / 2; log.dispatchEvent(new Event('scroll')); })()");
  await until("!!document.querySelector('.jump')", "no jump button after scrolling up");
  await sound("long chat scrolled up");
  await shot("chat-long-scrolled");
  await evaluate("document.querySelector('.jump').click()");
  await until("!document.querySelector('.jump') && (() => { const log = document.querySelector('.log'); return log.scrollHeight - log.scrollTop - log.clientHeight < 2; })()", "Jump to latest did not go to the end");
  if (size[0] === 390) await steadySession();
  // Find (docs/web-client-chat.md "Find"): the header's icon; the first question is above the 60
  // rows shown, so the find shows every row. Case-insensitive, one match, scrolled into view; Esc closes.
  await evaluate("document.querySelector('.bar button[aria-label=\"Find in chat\"]').click()");
  await until("document.activeElement === document.querySelector('.find-field')", "the session's find bar did not open");
  await evaluate(`(() => { const field = document.querySelector('.find-field'); field.value = 'question 1:'; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await until("document.querySelector('.find-count').textContent === '1/1' && CSS.highlights.has('find-current')", "the session's find did not count 1/1");
  const sessionFind = await evaluate(`(() => { const range = [...CSS.highlights.get('find-current')][0]; const box = range.startContainer.parentElement.getBoundingClientRect();
    const log = document.querySelector('.log').getBoundingClientRect(); return { text: range.toString(), shown: box.top >= log.top && box.bottom <= log.bottom, earlier: !!document.querySelector('.log-earlier') }; })()`);
  if (sessionFind.text !== "Question 1:" || !sessionFind.shown || sessionFind.earlier) await fail(`the session's find reads ${JSON.stringify(sessionFind)}`);
  await key("Escape", 27);
  await until("!document.querySelector('.find') && !CSS.highlights.has('find')", "Esc did not close the session's find");
  // A disclosure lists each step with its state word; a failed call says so.
  await evaluate("[...document.querySelectorAll('details.steps')].forEach((node) => { node.open = true; })");
  if (!(await count(".step-state[data-tone=danger]")) || !(await count(".step-title"))) await fail("an opened steps line does not list its steps, or a failed call is not marked");

  // Blocked: the agent's own dialog stands where the composer was, with a button per
  // choice. Nothing is preselected or filled: an approval is a deliberate tap.
  for (const [role, capture, title, choices] of [
    ["blocked", "chat-question", "Which option should I take for the login redirect?", ["1Keep the session cookie", "2Use a bearer token", "3Ask the server on each request", "4Type something else"]],
    ["permission", "chat-permission", "Remove the build folder", ["1Yes", "2Yes, and don't ask again for rm commands in this project", "3No, and tell Claude what to do differently (esc)"]],
  ]) {
    await openSession(role);
    await until("!!document.querySelector('.question .question-option')", `the question of the ${role} session did not show`);
    // ^ The parsed options say what the dialog says: its raw rows fold under "What the terminal shows", closed. Open, they are measured as before.
    // ^ Chrome lays out a closed <details>' content (content-visibility: hidden), so its box has a size: read whether it shows.
    const fold = await evaluate(`(() => { const held = document.querySelector('.question details.held'); const raw = document.querySelector('.question .question-screen'); const shown = raw.checkVisibility();
      const label = held?.querySelector('summary').textContent.trim(); const closed = held && !held.open; held.open = true; return { label, closed, shown, inside: held.contains(raw) }; })()`);
    if (fold.label !== "What the terminal shows" || !fold.closed || fold.shown || !fold.inside) await fail(`the raw dialog of ${role} is not folded under its options: ${JSON.stringify(fold)}`);
    const asked = await evaluate(`(() => { const sheet = document.querySelector('.question'); const screen = sheet.querySelector('.question-screen');
      const options = [...sheet.querySelectorAll('.question-option')];
      return { title: sheet.querySelector('.question-title').textContent, choices: options.map((option) => option.textContent.trim().replace(/\\s+/g, ' ')),
        filled: document.querySelectorAll('.button-primary').length, focused: sheet.contains(document.activeElement) && document.activeElement !== screen,
        keys: [...sheet.querySelectorAll('.question-keycap')].map((key) => key.getAttribute('aria-label')).join(),
        actions: [...sheet.querySelectorAll('.question-keys .link-action')].map((node) => node.textContent).join(), terminal: sheet.querySelector('.question-keys a').getAttribute('href'),
        composer: !!document.querySelector('.composer, .attention'),
        screen: { rows: screen.textContent.split('\\n').length, wide: screen.scrollWidth > screen.clientWidth, cursor: screen.textContent.includes('❯ 1.') },
        state: [...document.querySelector('.bar-state').childNodes].find((node) => node.nodeType === 3).textContent }; })()`);
    if (asked.title !== title || asked.choices.join("|") !== choices.join("|") ||  asked.filled || asked.focused || asked.composer || asked.keys !== "Enter,Escape,Up,Down" || asked.actions !== "Type an answer,Open terminal" || !asked.terminal.endsWith("/terminal")) {
      await fail(`the question sheet of ${role} is wrong: ${JSON.stringify(asked)}`);
    }
    // The agent's rows keep their columns: the block scrolls inside itself, box drawing does not wrap.
    if (!asked.screen.cursor || (size[0] === 320 && !asked.screen.wide)) await fail(`the question's screen block is wrong: ${JSON.stringify(asked.screen)}`);
    if (asked.state !== "needs input") await fail(`the question sheet state is wrong: ${JSON.stringify(asked)}`);
    await sound(`question of ${role}`);
    await evaluate("document.querySelector('.question details.held').open = false");
    await shot(capture);
  }
  // The free-text field shows only on demand.
  if (await count(".question-text")) await fail("the answer field shows before it is asked for");
  await evaluate("[...document.querySelectorAll('.question-keys .link-action')].find((node) => node.textContent === 'Type an answer').click()");
  await until("document.activeElement?.matches('.question-text input')", "Type an answer did not open a focused field");
  await steadyOnFocus(".question-text input", "the answer field");
  await sound("question with the answer field");
  await shot("chat-permission-typing");

  // Empty: one sentence, and the composer ready.
  await openSession("idle");
  await until("!!document.querySelector('.composer-field')", "the idle chat did not show");
  if (size !== SIZES[2] || !(await count(".bubble"))) {
    await until("!!document.querySelector('.log .empty')", "the empty chat does not say so");
    if (!(await text(".log .empty")).join().startsWith("No messages yet")) await fail("the empty chat does not say so");
  }
  if ((await text(".composer .button-primary")).join() !== "Send") await fail("the send button of an idle agent does not read Send");
  await sound("empty chat");
  await shot("chat-empty", ".composer .button-primary");
  await steadyOnFocus(".composer-field", "the chat field");
  await send("Input.insertText", { text: "line one" });
  const value = () => evaluate("document.querySelector('.composer-field').value");
  if (phone()) {
    // A touch keyboard's Enter is a newline; nothing is sent.
    await key("Enter", 13, { text: "\r" });
    if ((await value()) !== "line one\n" || (await count(".bubble"))) await fail(`Enter on a touch device did not add a newline: ${JSON.stringify(await value())}`);
    await evaluate("(() => { const field = document.querySelector('.composer-field'); field.value = ''; field.dispatchEvent(new Event('input', { bubbles: true })); })()");
  } else {
    // A hardware keyboard: Shift+Enter is a newline, a key of an IME composition never sends, Enter sends.
    await key("Enter", 13, { text: "\r", modifiers: 8 });
    if ((await value()) !== "line one\n") await fail(`Shift+Enter did not add a newline: ${JSON.stringify(await value())}`);
    await key("Backspace", 8);
    await evaluate("document.querySelector('.composer-field').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', isComposing: true, bubbles: true, cancelable: true }))");
    await pause(200);
    if ((await value()) !== "line one" || (await count(".bubble"))) await fail("Enter during an IME composition sent the message");
    await key("Enter", 13, { text: "\r" });
    await until("[...document.querySelectorAll('.bubble[data-side=in] .markdown')].some((node) => node.textContent === 'echo: line one')", "Enter did not send, or the reply did not arrive");
    if ((await value()) !== "") await fail("the field kept its text after sending");
  }
}

// An agent's answer is markdown: built as nodes from the parser's tokens, never as HTML.
async function markdown() {
  await openSession("markdown");
  await until("!!document.querySelector('.markdown table') && !!document.querySelector('.code-block .tok-keyword')", "the markdown answer did not render");
  const seen = await evaluate(`(() => { const root = document.querySelector('.bubble[data-side=in] .markdown');
    const all = (selector) => [...root.querySelectorAll(selector)];
    const pre = root.querySelector('.code-block pre'); const wrap = root.querySelector('.table-wrap');
    return { h1: root.querySelector('h1').textContent,
      marks: ['strong', 'em', 's', 'blockquote', 'ol ul ol', 'hr'].map((selector) => all(selector).length),
      starts: all('ol').map((list) => list.start), tasks: all('li.task input').map((box) => [box.checked, box.disabled]),
      links: all('a').map((link) => [link.getAttribute('href'), link.target, link.rel]),
      live: all('img, b, script, iframe, [onerror], [style]').length, alt: all('.image-alt').map((node) => node.textContent),
      raw: root.innerText.includes('<b>Raw HTML stays text</b>') && root.innerText.includes('[script link](javascript:alert(1))') && root.innerText.includes('a local link stay'),
      code: { scrolls: pre.scrollWidth > pre.clientWidth, language: root.querySelector('.code-language').textContent,
        copy: all('.code-head button').map((button) => button.textContent).join() },
      table: { head: all('th').map((cell) => cell.textContent).join(), scrolls: wrap.scrollWidth > wrap.clientWidth + 1,
        fold: wrap.hasAttribute('data-fold') },
      user: document.querySelector('.bubble[data-side=out] .prose').textContent, plain: !document.querySelector('.bubble[data-side=out] .markdown'),
      remote: performance.getEntriesByType('resource').filter((entry) => !entry.name.startsWith(location.origin)).map((entry) => entry.name) }; })()`);
  if (seen.h1 !== "Release plan" || seen.marks.some((count) => !count)) await fail(`markdown headings or marks are wrong: ${JSON.stringify(seen)}`);
  if (seen.starts.join() !== "1,1,1" && seen.starts.join() !== "1,1") await fail(`ordered lists start at ${seen.starts}`);
  if (JSON.stringify(seen.tasks) !== "[[true,true],[false,true]]") await fail(`task marks are ${JSON.stringify(seen.tasks)}`);
  // Only http, https and mailto become links; a link opens in a new tab and tells the target nothing.
  if (seen.links.length !== 3 || !seen.links.every(([href, target, rel]) => /^https:\/\/example\.com\//.test(href) && target === "_blank" && rel === "noopener noreferrer")) await fail(`links are ${JSON.stringify(seen.links)}`);
  if (seen.live || !seen.raw || seen.alt.join() !== "A remote picture" || seen.remote.length) await fail(`a message produced live markup or a remote request: ${JSON.stringify(seen)}`);
  if (!seen.code.scrolls || seen.code.language !== "rust" || seen.code.copy !== "Copy,Copy") await fail(`the code block is wrong: ${JSON.stringify(seen.code)}`);
  if (seen.table.head !== "Part,Change,Files,Tests,Bytes,Status" || !seen.table.fold
    // ^ On a phone its six columns fold into two that fit.
    || (phone() && seen.table.scrolls)) await fail(`the table is wrong: ${JSON.stringify(seen.table)}`);
  if (seen.user !== "say markdown.md" || !seen.plain) await fail("the person's message is not plain text");
  // A table wider than its block scrolls sideways and still takes its full height.
  // ^ Widen the table, not narrow the block: a folded phone table wraps its words into 80 px.
  const narrow = await evaluate(`(() => { const wrap = document.querySelector('.bubble[data-side=in] .table-wrap'), table = wrap.querySelector('table');
    table.style.minWidth = (wrap.clientWidth * 2) + 'px'; wrap.scrollLeft = 40; const seen = { wide: wrap.scrollWidth - wrap.clientWidth, left: wrap.scrollLeft, tall: wrap.scrollHeight - wrap.clientHeight };
    wrap.scrollLeft = 0; table.removeAttribute('style'); return seen; })()`);
  if (narrow.wide < 1 || narrow.left < 1 || narrow.tall > 1) await fail(`a wide table does not scroll only sideways: ${JSON.stringify(narrow)}`);
  // The conversation scrolls to its end.
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  await until("!document.querySelector('.jump')", "the log did not reach its end");
  await sound("markdown answer at its end");
  await shot("chat-end");
  await evaluate("document.querySelector('.log').scrollTop = 0");
  await sound("markdown answer");
  await shot("chat-markdown");
  await evaluate("document.querySelector('.table-wrap').scrollIntoView({ block: 'center' })");
  await sound("markdown table");
  await shot("chat-markdown-table");
  // Copy says what happened. Headless Chrome may refuse the clipboard; both answers are words.
  await evaluate("document.querySelector('.code-head button').click()");
  await until("/^(Copied|Copy failed)$/.test(document.querySelector('.code-head button').textContent)", "Copy did not answer");
  await reader();
}

// A text file a message names opens in the reader over the chat, never as a page of its own
// (docs/web-client.md "Text reader"): markdown rendered, code colored; Back and × leave the chat
// where it was.
async function reader() {
  const link = (name) => `[...document.querySelectorAll('.bubble[data-side=in] .attachments a[data-text]')].find((node) => node.dataset.text === '${name}')`;
  await until(`!!${link("notes.md")} && !!${link("tool.rs")}`, "the answer's text files are not attachments");
  await evaluate(`${link("notes.md")}.scrollIntoView({ block: 'center' })`);
  const where = "JSON.stringify({ hash: location.hash, top: Math.round(document.querySelector('.log').scrollTop) })";
  const before = JSON.parse(await evaluate(where));
  await evaluate(`${link("notes.md")}.click()`);
  await until("document.querySelector('dialog.reader[open] .reader-markdown h1')?.textContent === 'Notes' && !!document.querySelector('dialog.reader .code-block .tok-keyword')", "the markdown file did not open rendered in the reader");
  if (await evaluate("location.hash") !== before.hash || await evaluate("history.state?.overlay") !== 1) await fail(`the reader left the chat: ${await evaluate("JSON.stringify({ hash: location.hash, state: history.state })")}`);
  await evaluate("[...document.querySelectorAll('dialog.reader .viewer-bar button')].find((node) => node.textContent === 'Source').click()");
  await until("document.querySelector('dialog.reader .code-block pre')?.textContent.startsWith('# Notes')", "Source did not show the markdown text");
  await sound("reader markdown");
  await shot("reader-markdown");
  // The phone's back gesture closes the reader alone.
  await evaluate("history.back()");
  await until(`!document.querySelector('dialog.reader') && ${where} === ${JSON.stringify(JSON.stringify(before))}`, async () => `Back did not return to the chat as it was: ${await evaluate(where)}, not ${JSON.stringify(before)}`);
  const started = Date.now();
  await evaluate(`${link("tool.rs")}.click()`);
  await until("document.querySelectorAll('dialog.reader[open] .code-block .tok-keyword').length > 1000 && document.querySelector('dialog.reader .code-language')?.textContent === 'rs'", "the source file did not open colored in the reader");
  console.log(`reader: a 290 KB Rust file colored in ${Date.now() - started} ms at ${size[0]} px`);
  if (await evaluate("document.querySelector('dialog.reader .reader-body').scrollWidth > document.querySelector('dialog.reader .reader-body').clientWidth + 1")) await fail("the reader's code scrolls sideways; it wraps");
  await sound("reader code");
  await shot("reader-code");
  await evaluate("document.querySelector('dialog.reader [aria-label=Close]').click()");
  await until(`!document.querySelector('dialog.reader') && ${where} === ${JSON.stringify(JSON.stringify(before))}`, async () => `× did not return to the chat as it was: ${await evaluate(where)}`);
}

// A compacted conversation: its summary is marked as a summary, closed to its label, and whole
// once opened, without Claude's fixed words around it.
async function summary(light = false) {
  await openSession("compacted");
  await until("!!document.querySelector('.summary .markdown h2') && document.querySelectorAll('.bubble').length === 2", "the compacted conversation did not render");
  const seen = await evaluate(`(() => { const body = document.querySelector('.summary-body'), closed = window.summaryOpened || (!document.querySelector('.summary').open && !body.checkVisibility()); window.summaryOpened = true;
    if (!document.querySelector('.summary').open) document.querySelector('.summary-label').click(); return { closed, first: document.querySelector('.log > :not(.note)').className, label: document.querySelector('.summary-label').textContent,
      heading: body.querySelector('h2').textContent, last: [...body.querySelectorAll('li')].at(-1)?.textContent, shown: body.checkVisibility(),
      buttons: document.querySelectorAll('.summary button').length, text: body.textContent }; })()`);
  if (!seen.closed || !seen.shown || seen.first !== "summary" || seen.label !== "Summary of the earlier conversation" || seen.heading !== "Goal"
    || seen.last !== "Step 12 of the fix is done." || seen.buttons || /continued from a previous|If you need specific/.test(seen.text)) {
    await fail(`the summary is not closed, then whole once opened: ${JSON.stringify(seen)}`);
  }
  await sound("compacted conversation");
  await shot(light ? "chat-summary-light" : "chat-summary");
}

// A mermaid block is drawn by the lazily loaded library and shown as an image; the page's
// CSP stays as it is, and a block that does not parse shows its source.
async function diagrams(light = false) {
  await openSession("diagrams");
  await until("document.querySelectorAll('.diagram img').length === 2 && !!document.querySelector('.diagram-failed .code-block')", "the diagrams did not draw");
  const seen = await evaluate(`(async () => { const images = [...document.querySelectorAll('.diagram img')];
    await Promise.all(images.map((image) => image.decode()));
    const cache = await caches.open((await caches.keys())[0]);
    return { sources: images.map((image) => image.src.slice(0, 5)), natural: images.map((image) => [image.naturalWidth, image.naturalHeight]),
      inline: document.querySelectorAll('.markdown svg, .markdown style, .markdown [style]').length,
      failed: document.querySelector('.diagram-failed').textContent.includes('Diagram could not be drawn'),
      source: document.querySelector('.diagram-failed pre').textContent, left: document.querySelectorAll('body > :not(#app):not(noscript):not(script)').length,
      sheets: document.adoptedStyleSheets.length, kept: !!(await cache.match(new URL('mermaid-11.17.2.js', document.querySelector('script[type=module]').src).href)),
      shell: (await cache.keys()).length }; })()`);
  if (seen.sources.join() !== "blob:,blob:" || seen.natural.some(([width, height]) => width < 200 || height < 100) || seen.inline) await fail(`a diagram is not a drawn image: ${JSON.stringify(seen)}`);
  if (!seen.failed || !seen.source.includes("A -->") || seen.left || seen.sheets) await fail(`the broken diagram or the page after drawing is wrong: ${JSON.stringify(seen)}`);
  if (!seen.kept) await fail("the service worker did not keep the diagram library after its first use");
  // The diagrams drew after the conversation showed at its end: it is still at its end
  // (docs/web-client-chat.md "Following the end").
  await pause(100);
  const end = await evaluate("(() => { const log = document.querySelector('.log'); return log.scrollHeight - log.scrollTop - log.clientHeight; })()");
  if (end > 2) await fail(`the conversation is ${end} px above its end after its diagrams drew`);
  await sound("diagrams");
  await evaluate("document.querySelector('.log').scrollTop = 0");
  await shot(light ? "chat-diagrams-light" : "chat-diagrams");
  await evaluate("document.querySelector('.diagram-failed').scrollIntoView({ block: 'end' })");
  await shot(light ? "chat-diagram-broken-light" : "chat-diagram-broken");
  if (light) return;
  // Full screen: opened by a tap, zoomed by a pinch (touch) or the buttons, closed by Escape.
  await evaluate("document.querySelector('.diagram-open').click()");
  await until("!!document.querySelector('dialog.viewer[open] img')", "the full-screen diagram did not open");
  const width = () => evaluate("document.querySelector('.viewer img').getBoundingClientRect().width");
  const fitted = await width();
  if (fitted > size[0] + 0.5) await fail(`the full-screen diagram does not fit at first: ${fitted}`);
  if (phone()) {
    const points = (gap) => [{ x: size[0] / 2 - gap, y: 300, id: 1 }, { x: size[0] / 2 + gap, y: 300, id: 2 }];
    await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: points(30) });
    await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: points(60) });
    await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: points(90) });
    await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  } else {
    await evaluate("document.querySelector('.viewer [aria-label=\"Zoom in\"]').click()");
  }
  await until(`document.querySelector('.viewer img').getBoundingClientRect().width > ${fitted * 1.4}`, "the full-screen diagram did not zoom");
  if ((await evaluate("visualViewport.scale")) !== 1) await fail("the page itself zoomed");
  await shot("chat-diagram-full");
  await key("Escape", 27);
  await until("!document.querySelector('dialog.viewer')", "Escape did not close the full-screen diagram");
  if (!(await evaluate("document.activeElement.classList.contains('diagram-open')"))) await fail("focus did not return to the diagram");
}

// A 200 KB answer on a slow phone: one parse, with the processor slowed four times.
// ^ The pass is a count, not a time: the first render creates many nodes, an unchanged render
// (the memo of Markdown) only its own; the times are printed.
async function largeAnswer() {
  await openSession("large");
  await until("document.querySelectorAll('.markdown .code-block').length > 100", "the large answer did not render");
  await send("Emulation.setCPUThrottlingRate", { rate: 4 });
  const cost = await evaluate(`(async () => {
    const { Markdown } = await import(new URL('markdown.js', document.querySelector('script[type=module]').src));
    const { render, html } = await import(new URL('lib.js', document.querySelector('script[type=module]').src));
    const { options } = await import(new URL('preact.js', document.querySelector('script[type=module]').src));
    const data = await (await fetch(new URL('api/chat/${ids.large}/timeline', document.baseURI))).json();
    const text = data.items.findLast((item) => item.kind === 'assistant').text;
    const host = document.createElement('div');
    host.className = 'message';
    document.querySelector('.log').append(host);
    let made = 0;
    const was = options.vnode;
    options.vnode = (vnode) => { made += 1; was?.(vnode); };
    let started = performance.now();
    render(html\`<\${Markdown} text=\${text} />\`, host);
    host.getBoundingClientRect();
    const first = performance.now() - started, firstMade = made;
    made = 0;
    started = performance.now();
    for (let turn = 0; turn < 3; turn++) render(html\`<\${Markdown} text=\${text} />\`, host);
    const again = (performance.now() - started) / 3;
    options.vnode = was;
    render(null, host);
    host.remove();
    return { bytes: new TextEncoder().encode(text).length, firstNodes: firstMade, againNodes: made, firstMs: Math.round(first), againMs: Math.round(again * 10) / 10 };
  })()`);
  await send("Emulation.setCPUThrottlingRate", { rate: 1 });
  if (cost.bytes < 200_000 || cost.firstNodes < 1000 || cost.againNodes > 10) await fail(`a large answer is wrong: ${JSON.stringify(cost)}`);
  console.log(`large answer at ${size[0]} px, processor slowed 4 times: ${JSON.stringify(cost)}`);
}

async function others() {
  await go("#/projects");
  await until("!!document.querySelector('.row-actions')", "the projects screen did not open");
  const project = await evaluate(`(() => { const row = document.querySelector('.row-actions').closest('.row');
    return { row: row.querySelector('.row-label').textContent, count: row.querySelector('.row-context').textContent, actions: [...row.querySelectorAll('.row-actions > *')].map((n) => n.matches('.new-session') ? n.getAttribute('aria-label') : n.textContent).join() }; })()`);
  if (project.row !== "design" || !/^\d+ sessions$/.test(project.count) || project.actions !== "Files,New session in design") await fail(`the projects screen is wrong: ${JSON.stringify(project)}`);
  await sound("projects");
  await shot("projects");
  // A project opens its worktrees and their sessions; a session opens from there, and
  // Back leads to the project, then to the list.
  const listed = await evaluate("location.hash");
  await evaluate("document.querySelector('.row-open').click()");
  await until("!!document.querySelector('.worktree')", "the project screen did not open");
  const tree = await evaluate(`[...document.querySelectorAll('.worktree')].map((section) => ({ name: section.querySelector('.group-name').textContent,
    rows: [...section.querySelectorAll('.row-work')].map((node) => node.textContent), start: section.querySelector('.group-head .new-session')?.getAttribute('aria-label') }))`);
  if (tree.length !== 2 || tree[0].name !== "main · main checkout" || tree[1].name !== "fix/login"
    || tree[1].rows.join() !== "refactor" || tree[0].rows.length < 10 || tree.map((worktree) => worktree.start).join() !== "New session in main,New session in fix/login") {
    await fail(`the project screen is wrong: ${JSON.stringify(tree)}`);
  }
  if ((await text(".bar-label")).join() !== "design") await fail("the project screen does not name its project");
  const projectHash = await evaluate("location.hash");
  await sound("project");
  // Each + names what it starts.
  // ^ With terminal_input the + starts a plain shell at once: one button, no menu.
  const plus = await evaluate(`[...document.querySelectorAll('.worktree .new-session')].map((button) => ({ title: button.title === button.getAttribute('aria-label') }))`);
  if (!plus.length || plus.some((button) => !button.title)) await fail(`a New session + is wrong: ${JSON.stringify(plus)}`);
  if (await count(".worktree .more-menu, .worktree .new-session[aria-haspopup]")) await fail("the New session + opens a menu instead of starting a shell");
  await shot("project");
  // A shell is marked as one and opens on the terminal, with no chat to switch to.
  const shellRow = await evaluate(`(() => { const link = document.querySelector('.worktree a[href^="#/s/${ids.shell}/"]'); const row = link?.closest('.row');
    return row && { href: link.getAttribute('href'), context: row.querySelector('.row-context')?.textContent, state: row.querySelector('.row-state').textContent.trim() }; })()`);
  if (shellRow?.href !== `#/s/${ids.shell}/terminal` || shellRow.context !== "shell" || shellRow.state !== "open") await fail(`the shell row is wrong: ${JSON.stringify(shellRow)}`);
  await evaluate(`document.querySelector('.worktree a[href^="#/s/${ids.shell}/"]').click()`);
  await until("!!document.querySelector('.terminal-mount')", "the shell did not open on its terminal");
  if (await count(".switch, .chat")) await fail("the shell offers a chat");
  await evaluate("document.querySelector('.bar a.icon-button').click()");
  await until(`location.hash === ${JSON.stringify(projectHash)} && !!document.querySelector('.worktree')`, "Back from the shell did not return to the project");
  await evaluate("[...document.querySelectorAll('.worktree')][1].querySelector('.row-link').click()");
  await until(`location.hash === '#/s/${ids.idle}/chat' && !!document.querySelector('.session .bar-label')`, "the session did not open from its project");
  if ((await evaluate("document.querySelector('.bar a.icon-button').getAttribute('aria-label')")) !== "Back to design") await fail("the session's back control does not lead to its project");
  // Chat and Terminal are views of one screen: switching adds no step to Back.
  await evaluate("document.querySelector('.switch a:not([aria-current])').click()");
  await until(`location.hash === '#/s/${ids.idle}/terminal' && !!document.querySelector('.terminal-mount')`, "the terminal view did not open");
  await evaluate("document.querySelector('.switch a:not([aria-current])').click()");
  await until(`location.hash === '#/s/${ids.idle}/chat' && !document.querySelector('.terminal-mount')`, "the chat view did not reopen");
  await evaluate("document.querySelector('.bar a.icon-button').click()");
  await until(`location.hash === ${JSON.stringify(projectHash)} && !!document.querySelector('.worktree')`, "Back after Chat and Terminal did not return to the project");
  await evaluate("document.querySelector('.bar a.icon-button').click()");
  await until(`location.hash === ${JSON.stringify(listed)} && !!document.querySelector('.row-open')`, "Back did not return to the projects");
  await evaluate("document.querySelector('.row-actions a').click()");
  await until("[...document.querySelectorAll('.files .row-label')].some((node) => node.textContent === 'README.md')", "the files screen did not list the project");
  await evaluate("[...document.querySelectorAll('.files .row-link')].find((node) => node.textContent.trim() === 'README.md').click()");
  // A markdown file opens rendered; Source shows the editor (docs/web-client.md "Files").
  await until("document.querySelector('.file-markdown h1')?.textContent === 'design' && !!document.querySelector('.file-source[hidden] textarea.code')", "the markdown file did not open rendered");
  await sound("rendered file");
  await shot("files-markdown");
  await evaluate("[...document.querySelectorAll('.files .bar button')].find((node) => node.textContent === 'Source').click()");
  await until("!document.querySelector('.file-markdown') && document.querySelector('textarea.code')?.offsetHeight > 0", "Source did not show the editor");
  await steadyOnFocus("textarea.code", "the file editor");
  await sound("files");
  await shot("files", ".files .button-primary");
  // ^ `#/p/<project>/files/<path>`, the address of a routine post's file link, opens that file.
  await evaluate("location.hash = location.hash.replace(/\\/files.*$/, '/files/README.md')");
  await until("/\\/files\\/README\\.md$/.test(location.hash) && document.querySelector('.file-markdown h1')?.textContent === 'design'", "a file link did not open the file");
  // Source code reads colored; Edit shows the editor (docs/web-client.md "Files").
  await evaluate("location.hash = location.hash.replace(/\\/files.*$/, '/files/src/main.rs')");
  await until("!!document.querySelector('.file-markdown .code-block .tok-keyword') && !!document.querySelector('.file-source[hidden] textarea.code')", "a source file did not open colored");
  await evaluate("[...document.querySelectorAll('.files .bar button')].find((node) => node.textContent === 'Edit').click()");
  await until("!document.querySelector('.file-markdown') && document.querySelector('textarea.code')?.value.startsWith('fn main()')", "Edit did not show the editor");
  // An HTML file opens as a page in a sandboxed frame (docs/web-client.md "Files"): its relative
  // image shows, and its script, which would paint the page red and call the API, never runs.
  await evaluate("location.hash = location.hash.replace(/\\/files.*$/, '/files/report/board.html')");
  await until("document.querySelector('iframe.file-page')?.getAttribute('sandbox') === 'allow-popups allow-popups-to-escape-sandbox' && /^view\\/[0-9a-f]{64}\\/board\\.html$/.test(document.querySelector('iframe.file-page').getAttribute('src'))", "the HTML file did not open as a sandboxed page");
  const frame = await evaluate("(({ x, y, width, height }) => ({ x, y, width, height }))(document.querySelector('iframe.file-page').getBoundingClientRect())");
  let seen;
  for (let attempt = 0; attempt < 50; attempt += 1) {
    seen = [await pixel(frame.x + 60, frame.y + 60), await pixel(frame.x + 60, frame.y + 180)];
    if (near(seen[0], [30, 140, 200]) && near(seen[1], [255, 255, 255])) break;
    await pause(100);
  }
  if (!near(seen[0], [30, 140, 200])) await fail(`the page's relative image did not show: ${seen[0]}`);
  if (!near(seen[1], [255, 255, 255])) await fail(`the page's script ran or its canvas is not white: ${seen[1]}`);
  await shot("files-page");
  await evaluate("[...document.querySelectorAll('.files .bar button')].find((node) => node.textContent === 'Source').click()");
  await until("!document.querySelector('iframe.file-page') && document.querySelector('textarea.code')?.value.startsWith('<!doctype html>')", "Source did not show the page's text");
  await go("#/settings/ui");
  await until("!!document.querySelector('input[name=scheme]')", "settings did not open");
  await sound("settings");
  await shot("settings");
}

// --- The tour.
await resize(SIZES[0]);
// ^ Only the browser's Badging API is stubbed: each count the page sets is recorded, 0 for a clear.
await send("Page.addScriptToEvaluateOnNewDocument", { source: `(() => {
  const calls = globalThis.BADGE_CALLS = [];
  navigator.setAppBadge = (count) => { calls.push(count); return Promise.resolve(); };
  navigator.clearAppBadge = () => { calls.push(0); return Promise.resolve(); };
})()` });
await pairForm(siteUrl, code);
// Two sessions ask for input (a question and a permission): the badge says 2.
await until("globalThis.BADGE_CALLS?.at(-1) === 2", "the app badge does not count the two blocked sessions");
// ^ The tour runs at the phone and the wide size: 320 px added only layout asserts (pixel widths).
for (const next of SIZES.slice(1)) {
  await resize(next);
  await inbox();
  await chats();
  await markdown();
  await summary();
  await diagrams();
  await others();
}
await resize(SIZES[1]);
await largeAnswer();
await go("#/settings/ui");
await until("!!document.querySelector('input[name=scheme]')", "settings did not reopen after the large answer");

// Once, at 390 px: the device's light choice, the dialog, reduced motion, the installed shell.
await resize(SIZES[1]);
await evaluate("document.querySelector('input[name=scheme][value=light]').click()");
if ((await evaluate("document.documentElement.dataset.scheme")) !== "light") await fail("choosing light did not change the scheme");
await sound("settings in the light scheme");
await shot("settings-light");
// --- The bottom bar and Settings > UI at 390 px, light and dark (docs/web-client.md "Screens", "Settings sections").
// ^ A tab hidden in Settings > UI leaves the bar and Settings cannot be hidden. The header at the bottom keeps the bar.
{
  const clickIt = (selector) => evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
  const barShape = () => evaluate(`(() => { const tabs = [...document.querySelectorAll('.tabbar a')];
    return { names: tabs.map((tab) => tab.querySelector('.tab-label').textContent), current: tabs.filter((tab) => tab.getAttribute('aria-current') === 'page').map((tab) => tab.querySelector('.tab-label').textContent) }; })()`);
  const scheme = (name) => evaluate(`document.documentElement.dataset.scheme = ${JSON.stringify(name)}`);
  await go("#/");
  await until("document.querySelectorAll('.tabbar a').length === 4", "the bottom bar lacks its four tabs");
  let shape = await barShape();
  if (shape.current.join() !== "Inbox") await fail(`the bottom bar is ${JSON.stringify(shape)}`);
  for (const name of ["light", "dark"]) { await scheme(name); await shot(`tabbar-${name}`); }
  await go("#/settings/ui");
  await until("document.querySelectorAll('.options input[name^=tab-]').length === 4", "Settings > UI does not list the four tabs");
  const switches = () => evaluate("Object.fromEntries([...document.querySelectorAll('.options input[name^=tab-]')].map((node) => [node.name, [node.checked, node.disabled]]))");
  if (JSON.stringify(await switches()) !== JSON.stringify({ "tab-home": [true, false], "tab-projects": [true, false], "tab-machine": [true, false], "tab-settings": [true, true] })
    || (await text(".subtabs a")).join() !== "General,UI" || (await text(".subtabs a[aria-current=page]")).join() !== "UI") await fail(`Settings > UI is ${JSON.stringify(await switches())}`);
  for (const name of ["light", "dark"]) { await scheme(name); await shot(`settings-ui-${name}`); }
  await clickIt("input[name=tab-projects]");
  await until("document.querySelectorAll('.tabbar a').length === 3", "hiding Projects left it in the bar");
  shape = await barShape();
  if (shape.names.join() !== "Inbox,Machine,Settings") await fail(`the bar with Projects hidden is ${JSON.stringify(shape)}`);
  await shot("tabbar-two");
  // ^ A stored list that names Settings is not obeyed.
  await evaluate("localStorage.setItem('wsx-tabs-hidden', JSON.stringify(['home', 'projects', 'machine', 'settings']))");
  await send("Page.reload");
  await until("!!document.querySelector('.tabbar a')", "the page did not come back after a reload");
  if ((await text(".tabbar a")).join() !== "Settings") await fail(`the bar with a stored list naming Settings is ${await text(".tabbar a")}`);
  await evaluate("localStorage.removeItem('wsx-tabs-hidden')");
  await send("Page.reload");
  await until("document.querySelectorAll('.tabbar a').length === 4", "the bar did not return with every tab shown");
  // The header at the bottom keeps the bar.
  await go("#/settings/ui");
  await clickIt("input[name=bar][value=bottom]");
  await go("#/");
  await until("document.querySelectorAll('.tabbar a').length === 4", "the bar is gone with the header at the bottom");
  shape = await barShape();
  if (shape.names.length !== 4) await fail(`the bar with the header at the bottom is ${JSON.stringify(shape)}`);
  await shot("tabbar-header-bottom");
  await go("#/settings/ui");
  await clickIt("input[name=bar][value=top]");
  await scheme("light");
}
// The changed views in the light scheme, at the phone size.
for (const next of [SIZES[1]]) {
  await resize(next);
  await go("#/");
  await until("document.querySelectorAll('.row').length >= 8", "the inbox did not open in the light scheme");
  await shot("inbox-light");
  await go("#/projects");
  await until("!!document.querySelector('.row-open')", "the projects did not open in the light scheme");
  await shot("projects-light");
  await evaluate("document.querySelector('.row-open').click()");
  await until("!!document.querySelector('.worktree')", "the project did not open in the light scheme");
  await shot("project-light");
  await openSession("markdown");
  await until("!!document.querySelector('.markdown table')", "the markdown answer did not render in the light scheme");
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  await until("!document.querySelector('.jump')", "the log did not reach its end in the light scheme");
  await shot("chat-end-light");
  await evaluate("document.querySelector('.table-wrap').scrollIntoView({ block: 'center' })");
  await shot("chat-markdown-table-light");
  await openSession("diagrams");
  await until("document.querySelectorAll('.diagram img').length === 2", "the diagrams did not draw in the light scheme");
  await shot("chat-diagrams-light");
  await summary(true);
  await openSession("long");
  await until("document.querySelectorAll('.bubble').length > 4 && !!document.querySelector('.composer-field:not([disabled])')", "the conversation or the composer is not ready in the light scheme");
  await typeInto("/");
  await until("document.querySelectorAll('.slash-option').length === 6", "the / list did not open in the light scheme");
  await shot("chat-commands-light");
  await typeInto("");
  if (next === SIZES[1]) {
    await openSession("idle");
    await until("!!document.querySelector('.composer-field:not([disabled])') && !!document.querySelector('.log .bubble, .log .empty')", "the idle composer is not ready in the light scheme");
    await shot("composer-light");
    await zoom("composer-light");
    await typeInto("Check the login redirect on Safari.\nThen the cookie settings.\nThen write the notes.");
    await shot("composer-text-light");
    await zoom("composer-text-light");
    await typeInto("");
  }
}
await resize(SIZES[1]);
// One answer, by its button: the sheet says Sent until the agent goes on, then the reply shows.
await openSession("blocked");
await until("document.querySelectorAll('.question .question-option').length === 4", "the question did not show before answering");
await evaluate("document.querySelectorAll('.question-option')[1].click()");
await until("document.querySelector('.question-keys .note')?.textContent === 'Sent'", "the sheet did not say Sent");
if (!(await evaluate("[...document.querySelectorAll('.question-option, .question-keycap')].every((button) => button.disabled)"))) await fail("an answered question still takes answers");
await sound("answered question");
await shot("chat-question-sent");
await until("!document.querySelector('.question') && [...document.querySelectorAll('.bubble[data-side=in] .markdown')].some((node) => node.textContent === 'You chose: Use a bearer token')", "the answer did not reach the agent, or the sheet stayed");
// The answered session no longer needs the owner: the badge drops to 1.
await until("globalThis.BADGE_CALLS.at(-1) === 1", "the app badge did not drop after the answer");
// ^ Claude ends the turn after the answer; the composer returns with that report.
await until("!!document.querySelector('.composer')", "the composer did not return after the answer");

// A drawn diagram follows the scheme, and markdown reads in both.
await diagrams(true);
await openSession("markdown");
await until("!!document.querySelector('.markdown table')", "the markdown answer did not render in the light scheme");
await evaluate("document.querySelector('.log').scrollTop = 0");
await shot("chat-markdown-light");
await go("#/settings/ui");
await until("!!document.querySelector('input[name=scheme]')", "settings did not reopen");
await evaluate("document.querySelector('input[name=scheme][value=dark]').click()");
if ((await evaluate("document.documentElement.dataset.scheme ?? \"dark\"")) !== "dark") await fail("choosing dark did not restore the dark scheme");
// The unpair confirmation: opened by keyboard, focus on Cancel, Escape closes it, focus returns.
await go("#/settings");
await until("!!document.querySelector('.button-danger')", "General did not open for the unpair button");
await evaluate("document.querySelector('.button-danger').focus()");
await key("Enter", 13, { text: "\r" });
await until("!!document.querySelector('dialog.sheet[open]')", "the dialog did not open");
if ((await evaluate("document.activeElement.textContent")) !== "Cancel") await fail("dialog focus is not on Cancel");
await shot("dialog");
await key("Escape", 27);
await until("!document.querySelector('dialog')", "Escape did not close the dialog");
if (!(await evaluate("document.activeElement.classList.contains('button-danger')"))) await fail("focus did not return to the opener");
if (!(await evaluate("fetch('api/session').then((r) => r.ok)"))) await fail("cancel unpaired the device");

// Pair a new device (docs/web-client.md "Pairing"): this paired device shows a code and a link; a
// browser with no cookie opens the link, the code fills the field, one tap pairs, no #pair is left.
if (size[0] !== 390) await fail("the pairing link check runs at 390 px");
await go("#/settings");
const showCode = "[...document.querySelectorAll('button')].find((button) => button.textContent === 'Show a pairing code')";
await until(`!!${showCode}`, "General has no Show a pairing code button");
await evaluate(`${showCode}.click()`);
await until("!!document.querySelector('.pair-code')", "the pairing code did not show");
const linkCode = await evaluate("document.querySelector('.pair-code').textContent");
if (!/^[0-9A-Z]{5}-[0-9A-Z]{5}$/.test(linkCode)) await fail(`the pairing code reads ${JSON.stringify(linkCode)}`);
if (!(await evaluate("[...document.querySelectorAll('button')].some((button) => button.textContent === 'Copy link')"))) await fail("no Copy link button");
await shot("settings-pair-code");
await send("Network.clearBrowserCookies");
await send("Page.navigate", { url: "about:blank" });
await send("Page.navigate", { url: `${siteUrl}#pair=${linkCode}` });
await until("!!document.querySelector('#pair-code')", "the pairing form did not render from the link");
// ^ Pair.js fills the field in an effect, after the first frame: wait for it, then read what is there.
await until(`document.querySelector('#pair-code').value === ${JSON.stringify(linkCode)}`, async () => `the link's code is not in the field: ${JSON.stringify(await evaluate("document.querySelector('#pair-code').value"))}`);
if (await evaluate("location.href.includes('pair=')")) await fail("the address still holds the pairing code");
await shot("pair-from-link");
await evaluate("document.querySelector('.pair-form button[type=submit]').click()");
await until("!!document.querySelector('.app')", "the app did not open after the link's code");
if (await evaluate("location.href.includes('pair=')")) await fail("the address holds the pairing code after pairing");
console.log("pairing: General shows a code and a link at 390 px; a fresh browser opening the link pairs with one tap and keeps no #pair");

// Slash commands: `/` opens the agent's list, typing filters it, the arrows move, Escape
// closes, Tab or a tap picks. One pick is sent, and the agent gets exactly "/compact".
// ^ The phone pass sends /compact, and the fixture compacts "long": later waits see the kept
// answer and the command, two messages.
for (const next of [SIZES[1], SIZES[2]]) {
  await resize(next);
  await openSession("long");
  await until("document.querySelectorAll('.bubble').length > 1 && !!document.querySelector('.composer-field:not([disabled])')", "the conversation or the composer is not ready for a command");
  await typeInto("/");
  await until("document.querySelectorAll('.slash-option').length === 6", "the / list did not open");
  const names = await text(".slash-name");
  for (const expected of ["/compact", "/clear", "/review-diff", "/deploy-notes", "/zebra", "/fixture:hello"]) {
    if (!names.includes(expected)) await fail(`the / list lacks ${expected}: ${names}`);
  }
  if (names[0] !== "/compact" || (await evaluate("document.querySelector('.slash-option[aria-selected=true] .slash-source').textContent")) !== "built-in") await fail(`the / list does not start with the built-ins: ${names}`);
  const field = () => evaluate("(() => { const node = document.querySelector('.composer-field'); return [node.getAttribute('aria-expanded'), node.getAttribute('aria-activedescendant'), node.value]; })()");
  await key("ArrowDown", 40);
  if ((await field()).slice(0, 2).join() !== "true,slash-1") await fail(`ArrowDown did not move in the list: ${await field()}`);
  await sound("command list");
  await shot("chat-commands");
  await key("Escape", 27);
  await until("!document.querySelector('.slash')", "Escape did not close the list");
  if ((await field())[2] !== "/") await fail("Escape changed the text");
  await typeInto("/com");
  await until("document.querySelectorAll('.slash-option').length === 1", "/com did not filter the list");
  if ((await text(".slash-name")).join() !== "/compact") await fail(`/com shows ${await text(".slash-name")}`);
  await shot("chat-commands-filtered");
  if (phone()) await evaluate("document.querySelector('.slash-option').click()");
  else await key("Tab", 9);
  await until("document.querySelector('.composer-field').value === '/compact ' && !document.querySelector('.slash')", "picking did not fill /compact");
  // The picked command is one token.
  const token = await evaluate("document.querySelector('.composer-token')?.textContent");
  if (token !== "/compact") await fail(`the picked command is not a token: ${JSON.stringify(token)}`);
  if (phone()) {
    await shot("chat-command-token");
    await evaluate("document.documentElement.dataset.scheme = 'light'");
    await shot("chat-command-token-light");
    await evaluate("delete document.documentElement.dataset.scheme");
  } else {
    // Backspace right after the token removes the whole command; the rest stays plain text.
    await typeInto("/compact keep the notes");
    await evaluate("document.querySelector('.composer-field').setSelectionRange(8, 8)");
    await key("Backspace", 8);
    const left = await evaluate("({ value: document.querySelector('.composer-field').value, token: !!document.querySelector('.composer-token') })");
    if (left.value !== " keep the notes" || left.token) await fail(`Backspace after the token left ${JSON.stringify(left)}`);
    await typeInto("/compactly");
    if (await count(".composer-token")) await fail("a word that only starts like a command became a token");
  }
  if (phone()) {
    await evaluate("document.querySelector('.composer .button-primary').click()");
    // The fixture compacts as Claude 2.1.300 does: the summary, then the command as typed.
    await until("[...document.querySelectorAll('.bubble[data-side=out]:not([data-pending]) .prose')].at(-1)?.textContent === '/compact'"
      + " && [...document.querySelectorAll('.summary-body')].some((node) => node.textContent.includes('Run the tests.'))", "the agent did not compact on /compact");
  } else {
    await typeInto("");
  }
}

// The `/` list with the keyboard up (the visual viewport shrinks, the layout viewport does not)
// and on a short screen: the composer stays at the bottom of what is visible and the page does not scroll.
async function commandsAbove(label, tag) {
  await openSession("long");
  await until("document.querySelectorAll('.bubble').length > 1 && !!document.querySelector('.composer-field:not([disabled])')", `${label}: the composer is not ready`);
  // The conversation with the keyboard up and nothing typed yet.
  await typeInto("");
  await shot(`chat-typing-${tag}`);
  // A note of the list is inside the list's own box.
  await typeInto("/zzz");
  await until("!!document.querySelector('.slash-note')", `${label}: no note for a filter without matches`);
  if (!(await evaluate("document.querySelector('.slash').contains(document.querySelector('.slash-note'))"))) await fail(`${label}: the list's note is not inside the list`);
  await typeInto("/");
  await until("document.querySelectorAll('.slash-option').length === 6", `${label}: the / list did not open`);
  const seen = await evaluate(`(() => { const box = (selector) => document.querySelector(selector).getBoundingClientRect();
    return { composer: Math.round(box('.composer').bottom + parseFloat(getComputedStyle(document.querySelector('.composer')).marginBottom)), visible: Math.round(visualViewport.offsetTop + visualViewport.height), scrolled: document.scrollingElement.scrollTop }; })()`);
  if (Math.abs(seen.composer - seen.visible) > 1 || seen.scrolled !== 0) {
    await fail(`${label}: the / list does not fit above the keyboard: ${JSON.stringify(seen)}`);
  }
  console.log(`/ list ${label}: ${JSON.stringify(seen)}`);
  // While the composer has the focus no other form field takes part in iOS's previous and
  // next arrows; after it, every field has its own tab order again.
  const others = "[...document.querySelectorAll('input, select, textarea')].filter((node) => node !== document.querySelector('.composer-field'))";
  if (!(await evaluate(`document.activeElement === document.querySelector('.composer-field') && ${others}.every((node) => node.tabIndex === -1)`))) {
    await fail(`${label}: another form field can take the focus from the composer`);
  }
  await evaluate("document.querySelector('.composer-field').blur()");
  if (await evaluate(`${others}.some((node) => node.hasAttribute('data-tab-index'))`)) await fail(`${label}: the other fields did not get their tab order back`);
  await evaluate("document.querySelector('.composer-field').focus()");
}
await resize(SIZES[1]);
await keyboard(420);
await commandsAbove("with the keyboard up at 390x844", "keyboard");
await shot("chat-commands-keyboard");
await evaluate("document.documentElement.dataset.scheme = 'light'");
await shot("chat-commands-keyboard-light");
await evaluate("delete document.documentElement.dataset.scheme");
await typeInto("");
// Pinned to the visual viewport only while a field takes typing. iOS may not report that the
// keyboard closed: the visual viewport still says 420 px, but the inbox has the full screen.
const bodyHeight = "Math.round(document.body.getBoundingClientRect().height)";
if ((await evaluate(bodyHeight)) !== 420) await fail(`the page is not on the keyboard while typing: ${await evaluate(bodyHeight)} px`);
await evaluate("document.activeElement.blur()");
await go("#/");
await until("document.querySelectorAll('.row').length > 0", "the inbox did not open after typing");
await pause(500);
const after = await evaluate(`({ body: ${bodyHeight}, screen: innerHeight, tabs: Math.round(document.querySelector('.tabbar').getBoundingClientRect().bottom), keyboard: document.body.hasAttribute('data-keyboard') })`);
if (after.body !== after.screen || after.tabs !== after.screen || after.keyboard) await fail(`the inbox keeps the keyboard's height: ${JSON.stringify(after)}`);
await shot("inbox-after-keyboard");
await keyboard(null);
await resize([390, 420, 2]);
await commandsAbove("on a 390x420 screen", "short");
await shot("chat-commands-short");
await evaluate("document.documentElement.dataset.scheme = 'light'");
await shot("chat-commands-short-light");
await evaluate("delete document.documentElement.dataset.scheme");
await typeInto("");
await resize(SIZES[1]);

// A turn that writes on a long conversation, on a slow phone: what the page pays for each
// change while the agent works (docs/web-client.md "Live updates").
await resize(SIZES[1]);
await openSession("large");
await until("document.querySelectorAll('.markdown .code-block').length > 100", "the large conversation did not render");
await send("Performance.enable");
const metric = async (name) => (await send("Performance.getMetrics")).metrics.find((item) => item.name === name).value;
await evaluate(`(async () => {
  const { events } = await import(new URL('store.js', document.querySelector('script[type=module]').src));
  window.__events = {};
  for (const type of ["history", "exchange", "workspace"]) events.addEventListener(type, () => { window.__events[type] = (window.__events[type] ?? 0) + 1; });
  performance.setResourceTimingBufferSize(10000);
  window.__streamStart = performance.now();
  window.__longTasks = 0;
  new PerformanceObserver((list) => { window.__longTasks += list.getEntries().length; }).observe({ type: "longtask" });
})()`);
await send("Emulation.setCPUThrottlingRate", { rate: 4 });
const busyBefore = await metric("TaskDuration");
const started = Date.now();
await evaluate(`fetch(new URL('api/chat/${ids.large}/send', document.baseURI), { method: 'POST', headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ text: 'stream 80' }) }).then((r) => r.status)`);
await until("[...document.querySelectorAll('.bubble .markdown')].some((node) => node.textContent === 'The stream is done.')", "the streamed turn did not finish on the page", 900);
const seconds = (Date.now() - started) / 1000;
const busy = (await metric("TaskDuration")) - busyBefore;
const stream = await evaluate(`(() => {
  const during = performance.getEntriesByType('resource').filter((entry) => entry.startTime > window.__streamStart);
  const loads = during.filter((entry) => entry.name.includes('/timeline'));
  const events = during.filter((entry) => entry.name.includes('/api/events')).length;
  const sum = (values) => values.reduce((total, value) => total + value, 0);
  return { loads: loads.length, bytes: Math.round(sum(loads.map((entry) => entry.encodedBodySize)) / Math.max(1, loads.length)),
    serverMs: Math.round(sum(loads.map((entry) => entry.responseStart - entry.requestStart)) / Math.max(1, loads.length)),
    longTasks: window.__longTasks, events: window.__events, streams: events };
})()`);
await send("Emulation.setCPUThrottlingRate", { rate: 1 });
Object.assign(stream, { seconds: Math.round(seconds), busyShare: Math.round((busy / seconds) * 100) / 100,
  busyPerLoadMs: Math.round((busy * 1000) / Math.max(1, stream.loads)) });
console.log(`streamed turn on a 200 KB conversation at 390 px, processor slowed 4 times: ${JSON.stringify(stream)}`);
if (stream.bytes > 65_536) await fail(`each change still fetches the whole timeline: ${JSON.stringify(stream)}`);

// A message the agent did not get says so where it was sent, with wsxd's reason, and
// can be sent again. The done agent holds an unsent line it cannot stash.
await openSession("done");
await until("!!document.querySelector('.composer-field:not([disabled])')", "the done session's composer is not ready");
// A waiting message that was not delivered: its reason in words, with Copy, Send again and Remove.
await until("!!document.querySelector('.queued[data-failed] .queued-reason')", "the failed waiting message does not show");
const stuck = await evaluate(`(() => { const row = document.querySelector('.queued[data-failed]'); const reason = row.querySelector('.queued-reason');
  return { reason: reason.textContent, actions: [...row.querySelectorAll('button')].map((button) => button.title).join() }; })()`);
// A delivered message of the conversation never reads as not delivered.
if (await evaluate("[...document.querySelectorAll('.log .bubble[data-side=out]:not([data-pending]) .note')].some((note) => note.textContent.includes('Not delivered'))")) await fail("a delivered message says it was not delivered");
if (stuck.reason !== "Not delivered to the agent: prompt was not sent because fresh empty input was not observed" || stuck.actions !== "Copy,Send again,Remove") await fail(`the failed waiting message is wrong: ${JSON.stringify(stuck)}`);
await shot("chat-queue-failed");
await evaluate("document.documentElement.dataset.scheme = 'light'");
await shot("chat-queue-failed-light");
await evaluate("delete document.documentElement.dataset.scheme");
await typeInto("Please check the notes");
await evaluate("document.querySelector('.composer .button-primary').click()");
// ^ Every message goes through the session's queue: one the agent cannot take waits there,
// with wsxd's reason (docs/web-client-chat.md "Queue and Stop").
const failedRow = "[...document.querySelectorAll('.queued[data-failed]')].find((row) => row.querySelector('.queued-text').textContent === 'Please check the notes')";
const notDelivered = `${failedRow}?.querySelector('.queued-reason')?.textContent ?? ''`;
await until(`(${notDelivered}).startsWith('Not delivered to the agent: prompt was not sent because fresh empty input was not observed')`, "a failed delivery did not say so");
await sound("message not delivered");
await shot("chat-not-delivered");
const round = () => evaluate(`fetch(new URL('api/chat/${ids.done}/timeline', document.baseURI)).then((r) => r.json()).then((data) => data.exchange.round)`);
const before = await round();
await evaluate(`[...${failedRow}.querySelectorAll('button')].find((button) => button.title === 'Send again').click()`);
await untilApi(`fetch(new URL('api/chat/${ids.done}/timeline', document.baseURI)).then((r) => r.json()).then((data) => data.exchange.round === ${before + 1})`, "Send again did not send the message again");
await until(`(${notDelivered}).startsWith('Not delivered')`, "the message sent again did not keep its reason");

// Files: each shows at once while it uploads and Send waits; a photo larger than 2000 px
// is made smaller before it leaves the phone; the draft is still there after a reload.
await send("Network.emulateNetworkConditions", { offline: false, latency: 100, downloadThroughput: 1_000_000, uploadThroughput: 40_000 });
await typeInto("kept after a reload");
const original = await evaluate(`(async () => {
  const canvas = Object.assign(document.createElement('canvas'), { width: 3000, height: 2000 });
  const context = canvas.getContext('2d');
  for (let x = 0; x < 3000; x += 50) for (let y = 0; y < 2000; y += 50) {
    context.fillStyle = 'hsl(' + ((x * 7 + y * 13) % 360) + ' 60% 50%)';
    context.fillRect(x, y, 50, 50);
  }
  const blob = await new Promise((done) => canvas.toBlob(done, 'image/png'));
  const input = document.querySelector('.composer input[type=file]');
  const files = new DataTransfer();
  files.items.add(new File([blob], 'IMG_0001.png', { type: 'image/png' }));
  input.files = files.files;
  input.dispatchEvent(new Event('change', { bubbles: true }));
  return blob.size;
})()`);
await until("!!document.querySelector('.chips [data-uploading]')", "the file did not show while it uploads");
if (!(await evaluate("document.querySelector('.composer .button-primary').disabled"))) await fail("Send is not disabled while a file uploads");
await shot("chat-uploading");
await until("!document.querySelector('.chips [data-uploading]') && document.querySelectorAll('.chips li').length === 1", "the upload did not finish", 600);
await send("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
const sent = await evaluate(`(async () => {
  const attachment = JSON.parse(localStorage.getItem('wsx-drafts'))['${ids.done}'].attachments[0];
  const picture = await createImageBitmap(await (await fetch(new URL(attachment.url, document.baseURI))).blob());
  return { name: attachment.name, size: attachment.size, edge: Math.max(picture.width, picture.height) };
})()`);
if (sent.edge !== 2000 || sent.size >= original || !/^IMG_0001\.(jpg|png)$/.test(sent.name)) await fail(`the photo was not made smaller: ${JSON.stringify({ original, ...sent })}`);
await send("Page.reload");
await until("!!document.querySelector('.composer-field:not([disabled])')", "the done session did not reopen after a reload");
await until(`(${notDelivered}).startsWith('Not delivered')`, "the message that was not delivered is gone after a reload");
const kept = await evaluate("({ text: document.querySelector('.composer-field').value, files: [...document.querySelectorAll('.chips li > :first-child')].map((node) => node.alt || node.textContent) })");
if (kept.text !== "kept after a reload" || kept.files.length !== 1 || !kept.files[0].startsWith(sent.name)) await fail(`the draft was lost in a reload: ${JSON.stringify(kept)}`);
// Leave no draft behind: removing the file and the text forgets it on this device too.
await evaluate("document.querySelector('.chips button').click()");
await typeInto("");
const left = await evaluate(`(JSON.parse(localStorage.getItem('wsx-drafts')) ?? {})['${ids.done}']`);
if (left?.text || left?.attachments.length) await fail(`an emptied draft was kept on the device: ${JSON.stringify(left)}`);
console.log(`photo of ${original} bytes and 3000 px sent as ${sent.size} bytes and ${sent.edge} px`);

// A pasted screenshot attaches as the attach button does, with a name of its own, and Send
// carries it. A text paste stays the browser's: a synthetic paste inserts nothing, so the
// check is that the page did not cancel it and added no file.
if (!(await pasteInto(".composer-field", "pasted words"))) await fail("a text paste was cancelled");
await pause(300);
if (await evaluate("document.querySelectorAll('.chips li').length")) await fail("a text paste added a file");
if (await pasteInto(".composer-field", "image")) await fail("a pasted image was left to the text box");
await until("document.querySelectorAll('.chips li').length === 1 && !document.querySelector('.chips [data-uploading]')", "the pasted image did not upload", 100);
const pasted = await evaluate(`JSON.parse(localStorage.getItem('wsx-drafts'))['${ids.done}'].attachments[0]`);
if (!/^pasted-\d{14}\.(png|jpg)$/.test(pasted.name)) await fail(`the pasted image is named ${pasted.name}`);
await evaluate(`(() => { window.sentBodies = []; const original = window.fetch;
  window.fetch = (url, init) => { if (String(url).includes('/send')) sentBodies.push(JSON.parse(init.body)); return original(url, init); }; })()`);
await typeInto("a pasted screenshot");
const beforePaste = await round();
await evaluate("document.querySelector('.composer .button-primary').click()");
await untilApi(`fetch(new URL('api/chat/${ids.done}/timeline', document.baseURI)).then((r) => r.json()).then((data) => data.exchange.round === ${beforePaste + 1})`, "the message with a pasted image was not sent");
const carried = await evaluate("window.sentBodies");
if (carried.length !== 1 || JSON.stringify(carried[0].attachments) !== JSON.stringify([pasted.hash])) await fail(`Send carried ${JSON.stringify(carried)}, not ${pasted.hash}`);
await until("!document.querySelector('.chips li')", "the sent pasted image stayed in the composer");

// A long text paste attaches as pasted-<time>.txt and the field stays empty; Send carries its hash,
// the stored file holds exactly the text, and "Paste as text" puts the text back in the field.
const longPaste = Array.from({ length: 60 }, (_, index) => `line ${index + 1} of a long pasted note, with words to fill it`).join("\n");
if (!(await pasteInto(".composer-field", "a short paste ".repeat(14)))) await fail("a 200 character paste was cancelled");
await pause(300);
if (await evaluate("document.querySelectorAll('.chips li').length")) await fail("a 200 character paste became a file");
await typeInto("");
if (await pasteInto(".composer-field", longPaste)) await fail("a 3,000 character paste was left to the text box");
await until("document.querySelectorAll('.chips li').length === 1 && !document.querySelector('.chips [data-uploading]')", "the long paste did not upload", 100);
const longChip = await evaluate(`({ field: document.querySelector('.composer-field').value, chip: document.querySelector('.chips [data-pasted]')?.textContent ?? '',
  saved: JSON.parse(localStorage.getItem('wsx-drafts'))['${ids.done}'].attachments[0] })`);
if (longChip.field || longChip.chip !== "Pasted text · 60 lines · line 1 of a long pasted note, with words to fill it" || !/^pasted-\d{14}\.txt$/.test(longChip.saved.name) || !longChip.saved.url.endsWith(".txt")) {
  await fail(`the pasted text chip reads ${JSON.stringify(longChip)}`);
}
if ((await evaluate(`fetch(new URL(${JSON.stringify(longChip.saved.url)}, document.baseURI)).then((response) => response.text())`)) !== longPaste) await fail("the stored file is not the pasted text");
await evaluate("document.querySelector('.chips .link-action').click()");
await until("!document.querySelector('.chips li') && document.querySelector('.composer-field').value.length > 0", "Paste as text did not put the text back");
if ((await evaluate("document.querySelector('.composer-field').value")) !== longPaste) await fail("Paste as text changed the text");
await typeInto("");

// A sent message shows from the send's own answer, before the chat is read again; a read that
// fails is tried again by itself, since no other change may come (docs/web-client-chat.md "Queue and Stop").
await send("Network.setBlockedURLs", { urls: ["*/timeline*"] });
await typeInto("shown before the next read");
await evaluate("document.querySelector('.composer .button-primary').click()");
await until("[...document.querySelectorAll('.chat .queued-text, .chat .bubble[data-side=out]')].some((row) => row.textContent.includes('shown before the next read'))",
  "the sent message did not show from its answer");
await until("!!document.querySelector('.chat-error')", "a failed read did not say so");
await send("Network.setBlockedURLs", { urls: [] });
await until("!document.querySelector('.chat-error')", "a failed read was not tried again", 60);

// A delivered message the conversation does not show yet (the timeline read is blocked): it offers Copy and Send again.
await openSession("idle");
await send("Network.setBlockedURLs", { urls: ["*/timeline*"] });
const sentActions = ".bubble[data-side=out][data-pending] .bubble-actions";
if (!(await count(`${sentActions} button + button`))) {
  // ^ The mounted-again chat has no data while the timeline is blocked, and a send's answer only adds to data it has:
  // read the chat once, then block the timeline and send.
  await send("Network.setBlockedURLs", { urls: [] });
  await until("!!document.querySelector('.chat .bubble, .chat .empty') && !document.querySelector('.chat-error')", "the idle session chat did not load again");
  await send("Network.setBlockedURLs", { urls: ["*/timeline*"] });
  await typeInto("sent and not shown yet");
  await evaluate("document.querySelector('.composer .button-primary').click()");
  // The agent still works on the earlier send: this one waits in the queue, then is delivered.
  await until(`!!document.querySelector('${sentActions} button + button')`, "the idle session did not show a sent message with Copy and Send again", 60);
}
await send("Network.setBlockedURLs", { urls: [] });

// Sub-path surfaces as the browser resolved them.
const facts = await evaluate(`(async () => {
  const registration = await navigator.serviceWorker.ready;
  return { scope: registration.scope, requests: performance.getEntriesByType('resource').map((entry) => new URL(entry.name).pathname) };
})()`);
const base = new URL(siteUrl).pathname;
if (facts.scope !== siteUrl) await fail(`service worker scope is ${facts.scope}`);
const stray = facts.requests.filter((request) => !request.startsWith(base));
if (stray.length) await fail(`requests left the base path: ${stray.join(", ")}`);
if (!facts.requests.includes(`${base}api/session`)) await fail("no API request under the base path");

// The first, unpaired load answers 401 by design; any other console error is a defect.
// ^ The fixture page's script is blocked by design: the frame has no allow-scripts.
const defects = problems.filter((problem) => !/status of 401/.test(problem)
  && !/(Blocked script execution|Refused to execute)[^]*\/view\/[0-9a-f]{64}\//.test(problem));
if (defects.length) await fail(`console errors: ${defects.join(" | ")}`);

// A site with no session: its project is still listed with the create action.
await pairForm(emptyUrl, emptyCode);
for (const next of SIZES) {
  await resize(next);
  await until("!!document.querySelector('.group-head .new-session')", "the empty inbox has no New session action");
  const empty = (await text(".group-name")).join();
  if (empty !== "bare" || await count(".empty")) await fail(`the empty inbox lists ${JSON.stringify(empty)}`);
  await sound("empty inbox");
  await shot("inbox-empty");
}

// Offline, last: the installed shell of the first site still loads and says what is wrong.
await resize(SIZES[1]);
await send("Page.navigate", { url: siteUrl });
await until("!!document.querySelector('.app')", "the first site did not reopen");
await evaluate("navigator.serviceWorker.ready.then(() => true)");
await send("Network.emulateNetworkConditions", { offline: true, latency: 0, downloadThroughput: 0, uploadThroughput: 0 });
await send("Page.reload");
await until("/Cannot reach the server/.test(document.querySelector('#app')?.textContent ?? '')", "offline shell did not render");
await shot("offline");

console.log("page at 320x568, 390x844 and 1280x800: inbox with a session in each state, working chat with a running tool and a waiting message, long chat with jump button, markdown answer with table and code, mermaid diagrams drawn as images and full screen, a 200 KB answer, question sheets for a permission dialog and a four-option question and one answer sent, empty chat and its Enter rules, projects, files, settings, light scheme, dialog, reduced motion, base-path requests only, offline shell, empty inbox; no sideways overflow, one scroll container, at most one filled accent control");
await linter.finish(fail);
await cleanup();
process.exit(0);
