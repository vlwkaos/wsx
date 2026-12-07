#!/usr/bin/env node
// Real-browser check of manager mode on the page (docs/web-client-tasks.md), driven over the
// Chrome DevTools Protocol. Called by `test-web-client.py --part tasks --browser`.
//   web-tasks-check.mjs <site-url> <code> <project-id> <capture-dir> <home order> <slop-audit.js|""> <plans-id> <restart-file> <plans-checkout> <long-name> <relay-file> <wsx-cli.json> <news-file>
// <home order> is the project names as home must list them, comma-separated. <plans-id> is a
// project whose #1 waits for the owner's answer, whose #2 is ready to land and writes <long-name>,
// and whose last deploy failed; <plans-checkout> is its main checkout.
// The project lands by hand and has: #1 and #4 waiting for a host, #2 ready with an item to
// check, #3 ready, #5 closed after a long report the manager heard of, #6 working (its prompt
// opens with "Owner asked:"), #7 and #8 landed with an item each to check, #7 with an image capture and #8 with a video (#7's summary has two
// sentences), and two pending approvals: a1 lands #3, a2 lands #4 (shown as
// "Approve land #3", "Approve land #4"). Writing <restart-file> asks the test to restart
// the server with another site name, so it serves another build; it writes <restart-file>.done.
// Each capture is saved with the slop audit and, on a phone, the mobile audit of
// /ui-view-standards beside it (scripts/mobile-audit.js, or the file WSX_MOBILE_AUDIT names).
// The project's plain git worktree `old-work`, which no task owns, has a done agent session
// ("old chat"); the project's task copies are on `wsx/t<n>`.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { designLint, fingerPath, jumps, launch, mobileAudit, pair, pause, requestRates, animationsEnded, shooter, soundCheck, watchFetch } from "./web-cdp.mjs";

// ^ One `phase <seconds> s <name>` line on stderr for each `// ---` part below, which the scenario prints: where the check's time goes.
let phaseAt = Date.now();
let phaseName = "setup";
const phase = (name) => {
  process.stderr.write(`phase ${((Date.now() - phaseAt) / 1000).toFixed(1)} s ${new Date().toISOString().slice(11, 19)} ${phaseName}\n`);
  phaseAt = Date.now();
  phaseName = name;
};

const [siteUrl, code, projectArg, captures, homeOrder, auditPath, plansArg, restartFile, plansCheckout, longName, relayFile, wsxCli, newsFile] = process.argv.slice(2);
const project = Number(projectArg);
const cdp = await launch({
  captures, prefix: "tasks-", timeoutSeconds: 840,
});
const { send, evaluate, until, untilApi, viewport, capture, fail, cleanup, problems, go, text, count, key, keyboard, watch, watched, setMotion, registrations } = cdp;
await watchFetch(cdp);
const auditSource = auditPath ? fs.readFileSync(auditPath, "utf8") : null;
const { file: mobilePath, source: mobileSource } = mobileAudit();
if (!mobileSource) await fail(`no mobile audit at ${mobilePath}; set WSX_MOBILE_AUDIT`);
// The main screens that get the design lint (scripts/design-lint.js), at 390x844 and 1280x800 only.
const linter = designLint({ evaluate, captures, file: "tasks" });
// ^ The server's bucket (`Paired`, burst 120, 240 a minute) lets 360 requests through in one minute from full;
// the page's own busiest 60 s stays under 300, so the check's reads and a refill still fit (before #482: 329).
const REQUESTS_PER_MINUTE = 300;
const LINTED = new Set(["new-chat", "new-chat-refused", "chats-home-approval", "chats-home", "chats-home-wide", "home-long-name", "chat-room", "chat-room-wide", "settings-usage", "settings-usage-tokens", "settings-usage-projects", "settings-usage-limit-tones", "tasks-check-queue-dark", "tasks-check-queue-light", "home", "home-chats-dark", "home-chats-light", "home-folders-dark", "home-folders-light", "home-folder-sheet", "home-folders-folded", "sessions", "project", "task-sheet", "task-sheet-take-over-1280", "task-sheet-open", "page", "events-dark", "events-light", "media-sheet", "media-sheet-wide"]);
let size = [390, 844, 2];
const phone = () => size[0] < 600;
const audits = [];

// ^ Across 900 px the app swaps its layout (main.js useWide) and an open task sheet mounts again
// and slides in anew; wait for that state, not a time, so the next audit sees the settled sheet.
async function resize(next) {
  const sheet = await evaluate("!!document.querySelector('dialog.task-sheet[open]')").catch(() => false);
  size = next;
  await viewport(...next);
  await pause(250);
  await until(`(!document.querySelector('.app') || !!document.querySelector('.app[data-wide]') === matchMedia('(min-width: 900px)').matches)
    && (${!sheet} || !!document.querySelector('dialog.task-sheet[open]'))`, `the layout did not follow the resize to ${next[0]}x${next[1]}`);
}
const click = (selector) => evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
// ^ A header tool: its icon, at every width.
const tool = (name) => click(`.bar-tools [aria-label=${JSON.stringify(name)}]`);
// Type into the focused-to-be field as an input event does, the caret at the end.
const typeInto = (selector, value) => evaluate(`(() => { const field = document.querySelector(${JSON.stringify(selector)}); field.focus();
  field.value = ${JSON.stringify(value)}; field.setSelectionRange(field.value.length, field.value.length);
  field.dispatchEvent(new Event('input', { bubbles: true })); field.dispatchEvent(new KeyboardEvent('keyup', { bubbles: true })); })()`);
// Paste into a text box: a ClipboardEvent that carries a DataTransfer, as a browser sends it.
// "image" is a PNG named "image.png", as iOS and Chrome name a pasted screenshot, and "image-2"
// another one: 640 x 400 with a border, a grid, a corner block and its name, so a capture of the
// image viewer shows its fit and edges. Any other value is plain text. It returns false when the page cancelled the paste.
const pasteInto = (selector, what) => evaluate(`(async () => {
  const data = new DataTransfer();
  if (${JSON.stringify(what)}.startsWith('image')) {
    const canvas = Object.assign(document.createElement('canvas'), { width: 640, height: 400 });
    const pen = canvas.getContext('2d');
    pen.fillStyle = '#e6e6e6'; pen.fillRect(0, 0, 640, 400);
    pen.fillStyle = '#282c34'; pen.fillRect(8, 8, 624, 384);
    pen.strokeStyle = '#5a5f69';
    for (let at = 40; at < 640; at += 40) { pen.beginPath(); pen.moveTo(at, 8); pen.lineTo(at, 392); pen.moveTo(8, at); pen.lineTo(632, at); pen.stroke(); }
    pen.fillStyle = '#468cdc'; pen.fillRect(8, 8, 112, 72);
    pen.fillStyle = '#fac83c'; pen.font = 'bold 64px sans-serif'; pen.fillText(${JSON.stringify(what)}, 120, 240);
    data.items.add(new File([await new Promise((done) => canvas.toBlob(done, 'image/png'))], 'image.png', { type: 'image/png' }));
  } else data.setData('text/plain', ${JSON.stringify(what)});
  const field = document.querySelector(${JSON.stringify(selector)});
  field.focus();
  return field.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
})()`);

// ^ A sheet that is still sliding in passes the edge.
const sound = soundCheck(cdp, () => size, { free: ".row-slide, .code-block pre, .table-wrap, .diagram, .since p", apart: ".rail, .reservoir, .slash, .task-sheet",
  settle: (label) => until("(document.querySelector('dialog.task-sheet')?.getAnimations().length ?? 0) === 0", `${label}: the sheet kept moving`) });
const shot = shooter(cdp, { captures, prefix: "tasks-", size: () => size, fileOf: (name) => `${size[0]}x${size[1]}-${name}`, linter, linted: LINTED, auditSource, mobileSource, before: sound,
  record: (file, mobile) => audits.push(mobile ? { capture: file, contentShare: mobile.contentShare, smallTargets: mobile.smallTargets.items.map((item) => `${item.label || item.el} ${item.size.join("x")}`),
    tinyText: mobile.tinyText.count, outsideGutter: mobile.outsideGutter.count } : { capture: file }) });

// A Home row's first line holds the tray icons and the time. `longName` sets the name to a long text first;
// the page is reloaded by the caller afterwards.
const homeHead = (row, longName = false) => evaluate(`(() => { const row = ${row}, head = row.querySelector('.row-head'), label = row.querySelector('.row-label');
  if (${longName}) label.textContent = 'a very long name that does not fit on one line of a phone row and so is cut';
  return { trays: !!head.querySelector('.trays'), time: !!head.querySelector('.time') }; })()`);

// The top of the task sheet as words: what changed, what to know next, and whether a step path is left.
const story = () => evaluate(`({ summary: document.querySelector('.story-summary .markdown')?.textContent.trim() ?? '',
  ask: document.querySelector('.story-ask')?.textContent.trim() ?? '', next: document.querySelector('.story-next')?.textContent.trim() ?? '', steps: document.querySelectorAll('.story-steps').length })`);
// The muted lines, folded runs opened first (a closed one is opened, an open one stays).
const statusLines = "(document.querySelectorAll('.log .fold-toggle[aria-expanded=\"false\"]').forEach((node) => node.click()), [...document.querySelectorAll('.status-line')])";
// The chat route's rows of a project (wsx-core `chat_rows`): what the page renders.
const chatRows = (of = project) => evaluate(`fetch('api/tasks/${of}/chat').then((r) => r.json()).then((data) => data.rows)`);
// A muted line that names task n as `word` ("#7 landed").
const statusSays = (n, word) => `${statusLines}.some((node) => node.textContent.includes('#${n} ${word}'))`;
// The sheet's action buttons, under its top.
const nextButtons = () => text(".task-sheet .task-next button");
const hasNext = (label) => `[...document.querySelectorAll('.task-sheet .task-next button')].some((node) => node.textContent === ${JSON.stringify(label)})`;
const clickNext = (label) => evaluate(`[...document.querySelectorAll('.task-sheet .task-next button')].find((node) => node.textContent === ${JSON.stringify(label)}).click()`);
// Button room (docs/web-client-tasks.md "Task sheet"): each button shows its words on every
// width (× and ✓ mean Fail and Pass in To check).
async function buttonRoom(where) {
  const buttons = await evaluate(`[...document.querySelectorAll('.task-sheet .task-next .button')].map((node) => ({
    name: node.getAttribute('aria-label') || node.textContent.trim(), words: node.textContent.trim() }))`);
  const wrong = buttons.filter((button) => !button.name || button.words.length < 3);
  if (!buttons.length || wrong.length) await fail(`${where}: the buttons do not show their words: ${JSON.stringify(buttons)}`);
}
// The sheet's open sections, by heading.
const openSections = () => evaluate("[...document.querySelectorAll('.task-sheet .scroll .task-section:not(.task-fold):not(.timeline) > .task-heading')].map((node) => node.textContent.trim())");
// The reservoir's rows: [number, title, context, actions], in the order shown.
// ^ A row's number is the "#n" after its title (a row without a task has an icon before it).
const NUMBER = "(row.querySelector('.task-number')?.textContent.trim() ?? '')";
const rows = () => evaluate(`[...document.querySelectorAll('.reservoir-list .need')].map((row) => [
  ${NUMBER}, row.querySelector('.row-label').textContent, row.querySelector('.row-context')?.textContent ?? '',
  [...row.querySelectorAll('.need-action')].map((node) => node.title).join('+')])`);
const rowOf = (label) => `[...document.querySelectorAll('.reservoir-list .need')].find((row) => (${NUMBER} + ' ' + row.querySelector('.row-label').textContent).trim().startsWith(${JSON.stringify(label)}))`;
// ^ A Running row's words, read again for 10 s; the failure says what the row, the page's store and the
// server's overview hold for the task, to tell a page that missed an event from a server that sent none.
async function rowReads(task, good, why) {
  const row = `(${rowOf(`#${task}`)}?.querySelector('.row-context').textContent ?? '')`;
  for (let waited = 0; !good(await evaluate(row)); waited += 200) {
    if (waited > 10_000) {
      const page = await evaluate(`(async () => { const { state } = await import(new URL('store.js', document.querySelector('script[type=module]').src));
        const entry = (overview) => ['working', 'tasks', 'needs'].map((list) => (overview?.[list] ?? []).filter((item) => (item.task ?? item.id) === ${task}).map((item) => [list, item.status?.label, item.flow?.phrase]));
        const served = await fetch('api/tasks/${plansArg}').then((reply) => reply.json());
        return { hash: location.hash, row: ${row}, rows: [...document.querySelectorAll('.reservoir-list .need')].map((node) => node.textContent.trim().slice(0, 80)), store: entry(state.tasks[${plansArg}]), served: entry(served) }; })()`);
      await fail(`${why}: ${JSON.stringify(page)}; wsx task show says ${JSON.stringify(show(task).status)}`);
    }
    await pause(200);
  }
}
// The sheet opens by `open` and shows.
async function sheetOpens(where, open) {
  await open();
  await until("!!document.querySelector('dialog.task-sheet[open]')", `${where}: the sheet did not open`);
}
// ^ A shot of a bubble or a row still fading in shows it dim.
const entered = () => animationsEnded(until);
// The manager's composer holds `value`, focused, the caret at its end and no `#` list open.
const composerHas = (value, what) => until(`(() => { const field = document.querySelector('.composer-field');
  return field.value === ${JSON.stringify(value)} && document.activeElement === field && field.selectionStart === field.value.length
    && field.selectionEnd === field.value.length && !document.querySelector('#slash-list'); })()`, what);
const closeSheet = async (what, hash) => {
  await key("Escape", 27);
  await until(`${hash ? `location.hash === ${JSON.stringify(hash)} && ` : ""}!document.querySelector('dialog.task-sheet')`, `Escape did not close ${what}`);
};
// A tap on an image link opens it full screen over the page (docs/web-client.md "Image viewer"):
// no navigation, the image fits the screen, a swipe (phone) or an arrow key (wide) goes to the
// set's other image and back, and Escape, Back and a tap beside the image close it with the page
// where it was. `links` selects the set's `many` links (one: the viewer shows no count and
// nowhere to go); the open viewer is captured as `name`.
// The download control's URL answers as an attachment named task-<n>-<id>.<ext> with the bytes
// of the inline capture; the capture's own URL stays inline.
async function savedCopy(what, href) {
  const got = await evaluate(`(async () => {
    const kept = await fetch(${JSON.stringify(href)}); const plain = await fetch(${JSON.stringify(href.replace("?download=1", ""))});
    const same = new Uint8Array(await kept.arrayBuffer()).join() === new Uint8Array(await plain.arrayBuffer()).join();
    return { status: kept.status, disposition: kept.headers.get("content-disposition"), inline: plain.headers.get("content-disposition"), same };
  })()`);
  if (got.status !== 200 || !/^attachment; filename="task-\d+-c\d+(-poster)?\.(png|jpeg|webp|mp4)"/.test(got.disposition ?? "") || got.inline !== null || !got.same) await fail(`${what}: the saved copy is wrong: ${JSON.stringify(got)}`);
}
async function viewImages(name, links, many = 2, saves = false) {
  const what = `${name} at ${size[0]} px`;
  const place = "JSON.stringify([location.pathname, location.search, location.hash, [...document.querySelectorAll('.scroll, .log')].map((node) => Math.round(node.scrollTop))])";
  // ^ The set's images are in and the log has followed them to its end before the page's place is read.
  await evaluate(`Promise.all([...document.querySelectorAll(${JSON.stringify(links)})].map((link) => link.querySelector('img').decode().catch(() => {})))`);
  // ^ Other rows still settle (images outside the set, a late row): the log follows its end until its place holds for a moment.
  for (let tries = 0; tries < 20; tries++) {
    const was = await evaluate(place);
    await pause(250);
    if (was === await evaluate(place)) break;
  }
  const sources = await evaluate(`[...document.querySelectorAll(${JSON.stringify(links)})].map((link) => link.href)`);
  if (sources.length !== many) await fail(`${what}: the set has ${sources.length} image links, not ${many}`);
  const shown = "document.querySelector('dialog.viewer[open] .viewer-stage img:not([data-loading])')";
  const press = async ([x, y]) => {
    for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  };
  // ^ A real click, as a person opens it: Chrome closes a dialog opened without a user action
  // together with the dialog under it on one Escape (the sheet over the To check list).
  // ^ The first image is scrolled into view and the click point and the page's place are read in one step, while nothing
  // (a toast, a menu on its way out, a reply that moves the log) lies over the image's middle; the click follows at once.
  let before;
  const open = async () => {
    const aim = `(() => { const link = document.querySelector(${JSON.stringify(links)}); link.scrollIntoView({ block: 'nearest' }); const box = link.getBoundingClientRect();
      const at = [box.left + box.width / 2, box.top + box.height / 2], hit = document.elementFromPoint(...at);
      return { covered: link.contains(hit) ? '' : hit ? hit.tagName + '.' + hit.className : 'nothing', at, place: ${place} }; })()`;
    await until(`(globalThis.wsxAim = ${aim}).covered === ''`, async () => `${what}: the first image is covered by ${(await evaluate("globalThis.wsxAim")).covered}`);
    const aimed = await evaluate("globalThis.wsxAim");
    before = aimed.place;
    await press(aimed.at.map(Math.round));
    await until(`!!${shown} && history.state?.overlay === 1`, `${what}: the image did not open full screen`);
  };
  const closed = async (how) => {
    await until(`!document.querySelector('dialog.viewer') && !history.state?.overlay`, `${what}: ${how} did not close the viewer`);
    const after = await evaluate(place);
    if (after !== before) await fail(`${what}: after ${how} the page is not where it was: ${after}, was ${before}`);
  };
  const state = () => evaluate(`(() => { const stage = document.querySelector('.viewer-stage').getBoundingClientRect(); const box = ${shown}?.getBoundingClientRect();
    return box && { src: ${shown}.src, place: ${place}, count: [...document.querySelectorAll('.viewer-bar .time')].find((node) => / of /.test(node.textContent))?.textContent ?? '', next: !!document.querySelector('.viewer-bar [aria-label="Next image"]'),
      beside: box.left - stage.left > 20 ? [stage.left + 10, stage.top + stage.height / 2] : [stage.left + stage.width / 2, stage.bottom - 10] }; })()`);
  const at = async (index) => {
    await until(`${shown}?.src === ${JSON.stringify(sources[index])}`, `${what}: the viewer did not go to image ${index + 1}`);
    const now = await state();
    if (now.count !== (many > 1 ? `${index + 1} of ${many}` : "") || now.next !== (many > 1)) await fail(`${what}: image ${index + 1} is not shown with its count: ${JSON.stringify(now)}`);
    return now;
  };
  const swipe = (from, to) => touch({ x: from, y: Math.round(size[1] / 2) }, to - from);
  await open();
  const first = await at(0);
  if (first.place !== before) await fail(`${what}: opening the image navigated: ${first.place}, was ${before}`);
  await until("document.querySelector('dialog.viewer').getAnimations({ subtree: true }).length === 0", `${what}: the viewer kept moving`);
  await shot(`viewer-${name}`);
  // ^ The link is Share on touch and Download wide.
  const readBar = () => evaluate(`(() => { const node = document.querySelector('.viewer-bar'); const stage = document.querySelector('.viewer-stage').getBoundingClientRect();
    const link = node.querySelector('a[download]'); return { stageTop: Math.round(stage.top), height: innerHeight, buttonsEnd: Math.round(Math.max(...[...node.children].map((child) => child.getBoundingClientRect().bottom - parseFloat(getComputedStyle(child).borderBottomWidth)))),
      download: link?.getAttribute('href') ?? null, label: link?.getAttribute('aria-label') ?? null, title: link?.title ?? null }; })()`);
  const bar = await readBar();
  if (saves !== (bar.download !== null)) await fail(`${what}: the viewer ${saves ? "has no" : "has a"} download control`);
  if (saves) await savedCopy(what, bar.download);
  if (saves && (bar.label !== (phone() ? "Share" : "Download") || bar.title !== bar.label)) await fail(`${what}: the viewer bar reads ${JSON.stringify(bar)}`);
  if (phone()) {
    // ^ A notched phone: the stage starts under the top inset and the bar's buttons end above the bottom inset.
    await send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 47, bottom: 34 } });
    await pause(250);
    const notch = await readBar();
    await send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 0, bottom: 0 } });
    if (notch.stageTop !== 47 || notch.buttonsEnd > notch.height - 34) await fail(`${what}: the viewer ignores the safe area: ${JSON.stringify(notch)}`);
  }
  if (many > 1) {
    if (phone()) await swipe(size[0] - 60, 60);
    else await key("ArrowRight", 39);
    await at(1);
    if (phone()) await swipe(60, size[0] - 60);
    else await key("ArrowLeft", 37);
    await at(0);
  }
  if (await count(".viewer-zoom .time")) {
    // ^ The page never zooms, but a pinch (or ctrl+wheel, the stage's own wheel listener) zooms the image.
    const middle = await evaluate("(() => { const box = document.querySelector('.viewer-stage').getBoundingClientRect(); return { x: Math.round(box.left + box.width / 2), y: Math.round(box.top + box.height / 2) }; })()");
    if (phone()) await pinch(middle);
    else await send("Input.dispatchMouseEvent", { type: "mouseWheel", ...middle, deltaX: 0, deltaY: -100, modifiers: 2 });
    await until("parseInt(document.querySelector('.viewer-zoom .time').textContent) > 100", `${what}: a ${phone() ? "pinch" : "ctrl+wheel"} did not zoom the image`);
    if (await evaluate("visualViewport.scale") !== 1) await fail(`${what}: a zoom in the viewer zoomed the page`);
  }
  await key("Escape", 27);
  await closed("Escape");
  await open();
  await evaluate("history.back()");
  await closed("Back");
  await open();
  const [x, y] = (await state()).beside.map(Math.round);
  if (phone()) await touch({ x, y }, 0);
  else await press([x, y]);
  await closed("a tap beside the image");
}
// The list of one pill: "you" (Needs you and To check, merged), "tasks" or "routines" (the pills in the composer row).
const LISTS = { you: "For you", tasks: "Tasks", routines: "Routines" };
async function openReservoir(kind = "you") {
  // ^ A pill shows when its list has something: the task a manager creates comes after a moment.
  await until(`!!document.querySelector('.pill[data-kind=${kind}]')`, `there is no ${LISTS[kind]} pill`, 300);
  if (!(await evaluate(`document.querySelector('.pill[data-kind=${kind}]')?.getAttribute('aria-pressed') === 'true'`))) await click(`.pill[data-kind=${kind}]`);
  await until(`!!document.querySelector('.reservoir-list[aria-label="${LISTS[kind]}"]')`, `the ${LISTS[kind]} list did not open`);
  // ^ The list is open when its reveal and its rows have stopped moving (a dot's pulse never does); at once under reduced motion.
  await until("[...document.querySelector('.reservoir').getAnimations({ subtree: true })].every((animation) => animation.playState !== 'running' || animation.effect.getComputedTiming().iterations === Infinity)", `the ${LISTS[kind]} list kept moving`);
}
// The focus after a row cleared: [number, label] of the row whose action has it, or the open pill.
const focused = () => evaluate(`(() => { const node = document.activeElement; const row = node?.closest('.reservoir .need');
  if (row) return [${NUMBER}, row.querySelector('.row-label').textContent, node.title || node.textContent.trim()];
  if (node?.classList.contains('pill')) return ['pill'];
  return node?.matches('.chat .composer-field') ? ['composer'] : [node?.tagName ?? 'none']; })()`);
// One action in a row, then that row leaves and the focus is on the next row's action (on the
// composer after the last row). The
// row is known by its item (`blocked-1`): the same task may come back as another item (#1
// under Running, then `land-1`). `attempts` are of 100 ms, as in `until`.
async function clearRow(label, action, attempts = 300, toComposer = false) {
  const key = await evaluate(`${rowOf(label)}.dataset.key`);
  if (!key) await fail(`the row ${label} has no item key`);
  // ^ As a pointer or a key press does, the button takes the focus before it acts.
  await evaluate(`(() => { const button = [...${rowOf(label)}.querySelectorAll('.need-action')].find((node) => node.title === ${JSON.stringify(action)});
    button.focus(); button.click(); })()`);
  await until(`!document.querySelector('.reservoir .need[data-key=${JSON.stringify(key)}]')`, `${action} did not clear the row ${label} (${key})`, attempts);
  // ^ After the last row the list closes; no text field takes the focus (a phone's keyboard would open).
  const inList = toComposer ? "document.activeElement === document.querySelector('.composer-field')"
    : "!!document.activeElement?.closest('.reservoir .need .need-action, .reservoir .need .row-open, .pill[aria-pressed=true]') || (!document.querySelector('.reservoir') && !document.activeElement?.matches('textarea, input'))";
  for (let attempt = 0; attempt < 100 && !(await evaluate(inList)); attempt++) await pause(100);
  if (!(await evaluate(inList))) await fail(`after ${action} on ${label} the focus is on ${JSON.stringify(await focused())}, not on the next row`);
  const now = await focused();
  if (await evaluate("document.activeElement?.closest('.need')?.dataset.key ?? ''") === key) await fail(`after ${action} the focus stayed on ${label}`);
  return now;
}
// Each list has a header: its name and one button that closes it (the same as the pill); the rows
// scroll under it. A tap closes with no text field focused (`click()` focuses nothing, as a tap on
// iOS does, so the list's close left the focus on the body), and Escape closes it too.
const textFocus = "!!document.activeElement?.matches('textarea, input')";
async function listHeaders() {
  for (const kind of Object.keys(LISTS)) {
    const label = LISTS[kind];
    await openReservoir(kind);
    const head = await evaluate(`(() => { const head = document.querySelector('.reservoir-head'), shut = head.querySelector('button');
      return { title: head.querySelector('.reservoir-title').textContent, name: shut.getAttribute('aria-label'), buttons: head.querySelectorAll('button').length }; })()`);
    if (head.title !== label || head.name !== `Close ${label}` || head.buttons !== 1) await fail(`the ${label} header is ${JSON.stringify(head)}`);
    // ^ The header stays while the rows scroll.
    const kept = await evaluate(`(() => { const scroll = document.querySelector('.reservoir-scroll'), head = document.querySelector('.reservoir-head'), before = head.getBoundingClientRect().top; scroll.scrollTop = 9999; return head.getBoundingClientRect().top === before; })()`);
    if (!kept) await fail(`the ${label} header moved with the rows`);
    await shot(`pills-${kind}-header`, ".composer-send");
    // ^ An earlier step may have left the composer focused; a tap on iOS leaves the body focused.
    await evaluate("document.activeElement?.blur()");
    await click(`.pill[data-kind=${kind}]`);
    await until("!document.querySelector('.reservoir')", `a tap on the open ${label} pill did not close its list`);
    if (await evaluate(textFocus)) await fail(`closing ${label} by its pill focused ${await evaluate("document.activeElement.className")}`);
    await openReservoir(kind);
    await evaluate("document.activeElement?.blur()");
    await click(`.reservoir-head button[aria-label="Close ${label}"]`);
    await until("!document.querySelector('.reservoir')", `the close button of ${label} did not close the list`);
    if ((await pressed()) !== "" || await evaluate(textFocus)) await fail(`closing ${label} by its button leaves ${await pressed()} pressed, a text field focused: ${await evaluate(textFocus)}`);
    // ^ Escape from inside the list: the focus goes to the pill that opened it.
    await openReservoir(kind);
    await evaluate(`document.querySelector('.reservoir-head button').focus()`);
    await key("Escape", 27);
    await until("!document.querySelector('.reservoir')", `Escape did not close the ${label} list`);
    if (!(await evaluate(`document.activeElement === document.querySelector('.pill[data-kind=${kind}]')`))) await fail(`after Escape the focus is on ${JSON.stringify(await focused())}, not the ${label} pill`);
    // ^ Escape with the focus on the page (a tap on iOS leaves it there) closes it too.
    await openReservoir(kind);
    await evaluate("document.activeElement?.blur()");
    await key("Escape", 27);
    await until("!document.querySelector('.reservoir')", `Escape on the page did not close the ${label} list`);
    if (await evaluate(textFocus)) await fail(`Escape on the page focused a text field after ${label}`);
  }
}
// ^ A task's buttons are in its thread (`task-<n>`), where For you leads (docs/web-client-tasks.md "Project screen").
async function landInThread(chatHash, task) {
  await go(`${chatHash}/thread/task-${task}`);
  const button = "[...document.querySelectorAll('dialog.task-sheet[open] .ask-options button')].find((node) => node.textContent.trim() === 'Land')";
  await until(`!!${button}`, `the thread of #${task} has no Land`, 600);
  await evaluate(`${button}.click()`);
  await until(`!${button}`, `Land stayed in the thread of #${task}`, 600);
  await closeSheet(`the thread of #${task}`, chatHash);
}
async function closeReservoir() {
  if (await evaluate("!!document.querySelector('.pill[aria-pressed=true]')")) await click(".pill[aria-pressed=true]");
}
// ^ An open task's word is at the top of the sheet; a finished task's stage is in its top row.
const sheetState = () => evaluate("document.querySelector('.task-sheet :is(.progress-health, .bar-state)')?.textContent ?? ''");
const atEnd = "(() => { const log = document.querySelector('.log'); return log.scrollHeight - log.scrollTop - log.clientHeight < 2; })()";
// ^ The log's own numbers for a failure message: `short` is its distance from the end, `jump` the button's words (null: none).
const endState = () => evaluate(`(() => { const log = document.querySelector('.log'); return JSON.stringify({ top: Math.round(log.scrollTop), height: log.scrollHeight, client: log.clientHeight,
  short: Math.round(log.scrollHeight - log.scrollTop - log.clientHeight), jump: document.querySelector('.jump')?.textContent.trim() ?? null, rows: log.children.length, earlier: !!log.querySelector('.log-earlier') }); })()`);
const bubbles = () => evaluate(`[...document.querySelectorAll('.log .bubble')].map((node) => ({ side: node.dataset.side, first: node.hasAttribute('data-first'),
  last: node.hasAttribute('data-last'), author: node.querySelector('.bubble-author')?.textContent ?? '', tag: node.querySelector('.bubble-tag')?.textContent ?? '', text: node.querySelector('.bubble-box').textContent.trim().replace(/\\s+/g, ' ') }))`);

await resize([390, 844, 2]);
await pair(cdp, siteUrl, code);
const homeOf = (id) => evaluate(`fetch('api/tasks/${id}').then((r) => r.json()).then((view) => view.main_chat)`);
// ^ A project's chat is at #/c/<main chat> and its sheets at the end of that route; its sessions and files stay under #/p/<id> (docs/web-client-tasks.md "Routes"). The older #/p/<id>/<sheet> links open too.
const repoBase = `#/p/${project}`;
const chat = `#/c/${await homeOf(project)}`;
const page = (n) => `${chat}/task/${n}`;

// The tabs: each one link in the bar, inside the first screen. Home lists the projects.
const TABS = "Home,Sessions,Settings";
async function tabsInView() {
  const bar = phone() ? ".tabbar a" : ".rail-tabs a";
  if ((await text(bar)).join() !== TABS) await fail(`the tabs at ${size[0]}x${size[1]} are ${await text(bar)}`);
  const out = await evaluate(`[...document.querySelectorAll(${JSON.stringify(bar)})].filter((node) => { const r = node.getBoundingClientRect();
    return !(r.width > 0 && r.height > 0 && r.top >= 0 && r.bottom <= innerHeight + 0.5 && r.left >= 0 && r.right <= innerWidth + 0.5); }).map((node) => node.textContent)`);
  if (out.length) await fail(`at ${size[0]}x${size[1]} these tabs are not in the first screen: ${out}`);
}
// The plain worktree `old-work` on a project's worktree list: its heading and session, and no
// Adopted list (docs/web-client-tasks.md "Project screen").
async function plainWorktree(where) {
  const section = "[...document.querySelectorAll('.worktree')].find((node) => node.getAttribute('aria-label') === 'old-work')";
  await until(`!!${section}`, `${where} has no old-work worktree`);
  const listed = await evaluate(`${section}.innerText`);
  if (!/old chat/.test(listed)) await fail(`${where}: old-work reads ${JSON.stringify(listed)}`);
  if (await count(".adopted")) await fail(`${where} still has the Adopted list`);
}

// Home's order (docs/web-client-tasks.md "Home"): newest first by the last or unread message; a need
// does not move a row up; a message arriving while its chat is open leaves it read. The page's own store is driven through its modules.
// The page's repeating timers up to 30 s, by delay, from here on: the ones a component has
// started and not cleared. A timer made before this call is not counted.
const trackTimers = () => evaluate(`(() => {
  if (window.__timers) return;
  const timers = (window.__timers = new Map()), start = window.setInterval.bind(window), stop = window.clearInterval.bind(window);
  window.setInterval = (callback, delay, ...rest) => { const id = start(callback, delay, ...rest); if (delay <= 30000) timers.set(id, delay); return id; };
  window.clearInterval = (id) => { timers.delete(id); return stop(id); };
})()`);
const timers = (delay) => evaluate(`[...window.__timers.values()].filter((delay) => delay === ${delay}).length`);

// Home ticks each second only while a row shows a live age (a working task): with only ready
// tasks it has no such timer. ^ Home mounts again so its timer is the tracked one.
async function homeTimers() {
  await trackTimers();
  const pageModule = (name) => `import(new URL(${JSON.stringify(name)}, [...document.scripts].find((script) => script.type === 'module').src))`;
  const mounted = async (stage) => {
    await go(chat);
    await until("!!document.querySelector('.composer-field')", "the chat did not open for the home timers");
    await go("#/");
    await until("!!document.querySelector('.home-row') && !document.querySelector('.composer-field')", "home did not replace the chat for the home timers");
    return evaluate(`(async () => {
      const { state, update } = await ${pageModule("store.js")};
      const kept = { tasks: state.tasks, sessions: state.sessions };
      update(${stage});
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const ticking = [...window.__timers.values()].filter((delay) => delay === 1000).length;
      update(kept);
      return ticking;
    })()`);
  };
  const working = await mounted("{ tasks: Object.fromEntries(Object.entries(state.tasks).map(([id, tasks]) => [id, { ...tasks, working: 1 }])) }");
  const ready = await mounted("{ sessions: [], tasks: Object.fromEntries(Object.entries(state.tasks).map(([id, tasks]) => [id, { ...tasks, working: 0 }])) }");
  if (working < 1 || ready >= working) await fail(`Home ticks each second ${working} times with working tasks and ${ready} times with only ready ones`);
  await go("#/");
}

async function homeUnread() {
  const pageModule = (name) => `import(new URL(${JSON.stringify(name)}, [...document.scripts].find((script) => script.type === 'module').src))`;
  const result = await evaluate(`(async () => {
    const { state, update } = await ${pageModule("store.js")};
    const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const by = (name) => state.projects.find((project) => project.name === name);
    const [calm, gone, quiet] = ['calm', 'gone', 'quiet'].map(by);
    const kept = { tasks: state.tasks, read: localStorage.getItem('wsx-read') };
    const T = Date.now() + 2e7;
    // ^ calm has a message nobody read here; gone and quiet are read, gone the newest, quiet the oldest with a need.
    localStorage.setItem('wsx-read', JSON.stringify(Object.fromEntries([calm, gone, quiet].map((project) => ['project-' + project.id, { read: T - 1000, place: null }]))));
    // ^ Home reads each chat's own row: news and the newest time are staged on the main chat's row.
    const overview = (project, extra) => ({ ...state.tasks[project.id], chats: state.tasks[project.id].chats.map((chat) => chat.main ? { ...chat, ...extra } : chat) });
    const names = () => [...document.querySelectorAll('.home-rows > .row:has(.home-row)')].map((row) => row.querySelector('.row-label').textContent).filter((name) => ['calm', 'gone', 'quiet'].includes(name));
    const marked = (project) => document.querySelector('.home-rows > .row:has(.home-row)[data-key="' + project.id + '"]').hasAttribute('data-news');
    update({ tasks: { ...state.tasks,
      [calm.id]: overview(calm, { news: { unix_ms: T, text: 'new' }, last_unix_ms: T - 9e6 }),
      [gone.id]: overview(gone, { news: null, last_unix_ms: T + 9e6 }),
      [quiet.id]: overview(quiet, { news: null, last_unix_ms: T - 5e6, first: { kind: 'waiting', rank: 0, task: 1, unix_ms: T - 5e6, status: { label: 'Waiting for your answer' } }, counts: { ...state.tasks[quiet.id].chats.find((chat) => chat.main).counts, needs: 1 } }) } });
    dispatchEvent(new Event('wsx-read'));
    await frames();
    const unread = { order: names(), calm: marked(calm) };
    // ^ quiet's chat is open: its newer message is read at once and does not move it up.
    location.hash = '#/p/' + quiet.id;
    await frames();
    update({ tasks: { ...state.tasks, [quiet.id]: overview(quiet, { news: { unix_ms: T + 1000, text: 'arrived' } }) } });
    await frames();
    const open = { order: names(), quiet: marked(quiet) };
    update({ tasks: kept.tasks });
    if (kept.read == null) localStorage.removeItem('wsx-read'); else localStorage.setItem('wsx-read', kept.read);
    location.hash = '#/';
    return { unread, open };
  })()`);
  if (result.unread.order.join() !== "gone,calm,quiet" || !result.unread.calm) await fail(`Home is not newest first, or a need moved a row up: ${JSON.stringify(result.unread)}`);
  if (result.open.order.join() !== "gone,calm,quiet" || result.open.quiet) await fail(`a message in an open chat marks it unread or moves it: ${JSON.stringify(result.open)}`);
}

phase("Home: one row per project, newest first; the bottom bar is H");
// --- Home: one row per project, newest first; the bottom bar is Home, Sessions and Settings.
await go("#/");
await until("document.querySelectorAll('.home-row').length >= 3", "home does not list the projects");
// ^ The task summaries load after the projects; the order settles when they are in.
// ^ A row's name is its label's first text: an asking row's label adds a hidden ", Asks you".
await until(`[...document.querySelectorAll('.home-row .row-label')].map((node) => node.firstChild.textContent).join() === ${JSON.stringify(homeOrder)}`, "home did not settle in the expected order", 30);
const homeRows = await evaluate(`[...document.querySelectorAll('.home-row')].map((row) => ({ name: row.querySelector('.row-label').firstChild.textContent,
  count: row.querySelector('.tray[data-kind=you] .tray-count')?.textContent ?? '', trays: [...row.querySelectorAll('.tray')].map((tray) => tray.dataset.kind + ':' + tray.querySelector('.tray-count').textContent + ':' + !!tray.querySelector('svg.icon')).join(),
  status: row.querySelector('.row-context').textContent, state: row.querySelector('.time')?.textContent ?? '' }))`);
const uiRow = homeRows.find((row) => row.name === "ui");
// ^ The tray icons are the pills' (trays.js): the For you tray reads needs plus to check, and a row with nothing to count shows none.
if (!uiRow.trays.split(",").includes("you:7:true") || homeRows.find((row) => row.name === "calm").trays) await fail(`the Home trays read ${JSON.stringify(homeRows.map((row) => [row.name, row.trays]))}`);
if (uiRow.count !== "7" || uiRow.status !== "#1 Waiting for your answer" || !/ago|now/.test(uiRow.state)) await fail(`the ui row reads ${JSON.stringify(uiRow)}`);
const calmRow = homeRows.find((row) => row.name === "calm");
// ^ A chat with no message shows when it was made (the age of its chat.json).
if (!calmRow || calmRow.count || calmRow.status !== "No tasks yet" || !/ago|now/.test(calmRow.state)) await fail(`the calm row reads ${JSON.stringify(calmRow)}`);
const plansRow = homeRows.find((row) => row.name === "plans");
// ^ #1 waits for an answer; #2 is ready to land. The For you tray counts them with the project's open questions and its items to check, as the pill does.
const plansView = await evaluate(`fetch('api/tasks/${plansArg}').then((r) => r.json()).then((view) => ({ needs: view.needs.length, asks: view.asks.length, check: view.to_check }))`);
if (plansRow?.status !== "#1 Waiting for your answer" || plansView.needs !== 2 || plansRow.count !== String(plansView.needs + plansView.asks + plansView.check)) await fail(`the plans row reads ${JSON.stringify([plansRow, plansView])}`);
// Projects with agent sessions and no task: the row says only what the project has, never what
// its agent sessions do (a session left in an error would pin its words on the row for good).
// `busy` (working), `quiet` (done) and `gone` (exited, and one in an error) have no task and no count; each chat shows its age.
// ^ The repo service posts a session that ended to its chat, so gone's row says the newer of its two lines (one session exited, one ended in an error); the two others have nothing to say. ^ A repo service that left with its chat host (20 s idle, a loaded machine) posted nothing: gone then reads "No tasks yet".
for (const [name, status] of [["busy", "No tasks yet"], ["quiet", "No tasks yet"], ["gone", /^(No tasks yet|.*(exited|ended in an error))$/]]) {
  const row = homeRows.find((item) => item.name === name);
  if (!(status instanceof RegExp ? status.test(row?.status) : row?.status === status) || row.count || !/ago|now/.test(row.state)) await fail(`the ${name} row reads ${JSON.stringify(row)}, not ${JSON.stringify(status)} with its age`);
}
await tabsInView();
// ^ The server runs this page's build: no new-version pill.
if (await count(".build-pill")) await fail("the new-version pill shows on the same build");
await shot("home");
// ^ Home beside the chat: the rail lists the rows at this width.
await resize([1280, 800, 1]);
await homeUnread();
await resize([390, 844, 2]);
await go("#/");
await homeTimers();
// Sessions, one tap from home: the session inbox, without task workers and the manager, with
// the plain worktree's session.
await click(".tabbar a[href='#/sessions']");
await until("location.hash === '#/sessions' && document.querySelector('h1.title')?.textContent === 'Sessions'", "the Sessions tab did not open the inbox");
// ^ The list keeps every state the fixture's agent sessions report: working, done, exited and an error.
const sessionLine = "[...document.querySelectorAll('.rows .row')].map((row) => (row.querySelector('.row-project')?.textContent ?? '') + ' ' + (row.querySelector('.row-state span')?.textContent ?? ''))";
for (const want of [/^busy working/, /^quiet done/, /^gone exited/, /^gone error/]) await until(`${sessionLine}.some((line) => ${want}.test(line))`, `the Sessions list lacks ${want}`);
const listedSessions = await text(".rows .row-context");
if (listedSessions.some((line) => /\btask-(\d+|manager)\b|\b(task|manager)$/.test(line))) await fail(`the session list shows task sessions: ${JSON.stringify(listedSessions)}`);
if (!listedSessions.includes("old chat · claude")) await fail(`the session list misses the plain worktree's session: ${JSON.stringify(listedSessions)}`);
if ((await text(".tabbar a[aria-current=page]")).join() !== "Sessions") await fail("the Sessions tab is not marked current");
// ^ A working session's mark is `data-running`; no other mark is (docs/web-client-tasks.md "Home").
const inboxMarks = () => evaluate(`[...document.querySelectorAll('.rows .row .row-link > .mark')].map((mark) => { const row = mark.closest('.row');
  return { running: mark.hasAttribute('data-running'), working: row.querySelector('.row-state')?.dataset.tone === 'working' }; })`);
const moving = await inboxMarks();
if (moving.filter((mark) => mark.working).length < 2 || moving.some((mark) => mark.running !== mark.working)) await fail(`only working inbox marks are running: ${JSON.stringify(moving)}`);
await shot("sessions");
// A project's worktrees are in its chat's ⋯ menu; the plain worktree is listed like any
// other, with no Adopted list.
await click(".tabbar a[href='#/']");
await until("location.hash === '#/' && !!document.querySelector('.home-row')", "the Home tab did not return home");
await go(chat);
await click(".more-button");
await evaluate("[...document.querySelectorAll('.more-menu a')].find((node) => node.textContent === 'Sessions').click()");
await until(`location.hash === '#/p/${project}/sessions' && !!document.querySelector('.worktree')`, "the ⋯ menu did not open the worktrees");
await plainWorktree("the worktree list");
await shot("project-worktrees");
await evaluate("document.querySelector('.bar a.icon-button').click()");
await until(`location.hash === ${JSON.stringify(chat)}`, "Back from the worktrees did not return to the chat");
// A row opens the project's chat.
await go("#/");
await until("!!document.querySelector('.home-row')", "home did not come back");
await evaluate(`[...document.querySelectorAll('.home-row')].find((row) => row.querySelector('.row-label').firstChild.textContent === 'ui').click()`);
await until(`location.hash === ${JSON.stringify(chat)} && !!document.querySelector('.composer-field') && !!document.querySelector('.pill') && !!document.querySelector('.log .bubble')`, "a home row did not open the chat");
if (await count(".tabbar")) await fail("the chat shows the bottom bar");
// No Adopted list on the chat.
if (await count(".adopted")) await fail("the project chat shows the Adopted list");

// "Since you left": this device left the project two hours ago; the line names what happened.
// It sits in one compact line and goes by itself once the newest reply is on screen or the owner
// sends. The log is scrolled to its top first, so no reply is on screen when the line appears.
// ^ The line watches the newest bubble not the owner's (`SinceLine` in tasks.js): it must be out of
// view, twice 300 ms apart, before the device comes back, or the line goes as it appears. The
// chat may still follow its end after a sheet closes or a reply arrives, so the top is set again
// on each try.
const newestOutOfView = `(() => { const log = document.querySelector('.log'); log.scrollTop = 0;
  const last = [...log.querySelectorAll('.bubble[data-side="in"]')].at(-1); if (!last) return false;
  const box = log.getBoundingClientRect(), at = last.getBoundingClientRect(); return at.top >= box.bottom || at.bottom <= box.top; })()`;
const sinceState = `(() => { const log = document.querySelector('.log'), last = [...log.querySelectorAll('.bubble[data-side="in"]')].at(-1), box = log.getBoundingClientRect(), at = last?.getBoundingClientRect();
  return JSON.stringify({ since: document.querySelector('.since')?.textContent ?? null, top: log.scrollTop, height: log.scrollHeight, client: log.clientHeight, newestTop: at && Math.round(at.top - box.top), newestAt: last?.dataset.at ?? null }); })()`;
async function comeBack() {
  await until("!document.querySelector('.since')", "an old since line is still shown");
  // ^ A reply or a closing sheet can make the chat follow its end after the check and drop the
  // line as it appears: the whole come-back is tried again, up to three times.
  const shown = "/Landed .*Ready .*Started .*repl(y|ies)/.test(document.querySelector('.since')?.textContent ?? '')";
  for (let round = 0; round < 3 && !(await evaluate(shown)); round++) {
    let still = false;
    for (let attempt = 0; attempt < 40 && !still; attempt++) {
      still = (await evaluate(newestOutOfView)) && (await pause(300), await evaluate(newestOutOfView));
    }
    if (!still) await fail(`the newest reply does not stay out of view at the top of the chat: ${await evaluate(sinceState)}`);
    await evaluate(`localStorage.setItem('wsx-project-left', JSON.stringify({ ${project}: Date.now() - 2 * 3600 * 1000 })); document.dispatchEvent(new Event('visibilitychange'))`);
    // ^ A task that is ready is listed like the digest lists it (`view::REPORTED_STATES`).
    for (let attempt = 0; attempt < 100 && !(await evaluate(shown)); attempt++) await pause(100);
  }
  if (!(await evaluate(shown))) await fail(`no since-you-left line: ${await evaluate(sinceState)}`);
}
await go("#/");
// ^ The chat notes the time it closes at: set the earlier time after home replaced it.
await until("!!document.querySelector('.home-row') && !document.querySelector('.composer-field')", "home did not replace the chat");
await evaluate(`localStorage.setItem('wsx-project-left', JSON.stringify({ ${project}: Date.now() - 2 * 3600 * 1000 }))`);
await go(chat);
await until("!!document.querySelector('.log .bubble')", "the chat shows no bubble");
await comeBack();
// ^ The line has no "Since you left" opening of its own (`SinceLine`).
const sinceFit = "({ text: document.querySelector('.since p').textContent })";
const sinceBox = await evaluate(sinceFit);
if (/^Since you left/.test(sinceBox.text)) await fail(`the since line opens with its own title: ${JSON.stringify(sinceBox)}`);
await shot("since");
// ^ The end is asked for again each turn: a scroll a late re-pin moved back (the chat scroll jump, #515) is not what this step tests.
for (let attempt = 0; attempt < 100 && (await count(".since")); attempt++) {
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  await pause(100);
}
if (await count(".since")) {
  await fail(`the since line stayed after the newest reply was on screen: ${await evaluate(`(() => { const log = document.querySelector('.log'), list = [...log.querySelectorAll('.bubble[data-side=in]')], last = list.at(-1), box = log.getBoundingClientRect(), at = last?.getBoundingClientRect();
    return JSON.stringify({ top: log.scrollTop, height: log.scrollHeight, client: log.clientHeight, at: last?.dataset.at ?? null, bubbleTop: at && Math.round(at.top - box.top), bubbleBottom: at && Math.round(at.bottom - box.top), bubbles: list.length, attrs: list.map((n) => n.dataset.at ?? '-').join() }); })()`)}`);
}
await comeBack();
await evaluate("[...document.querySelectorAll('.since button')].find((node) => node.title === 'Dismiss').click()");
await until("!document.querySelector('.since')", "Dismiss did not close the line");
// A long list at 390 px: six landed tasks, ready, blocked, started and replies. Every group word is
// shown, and the ids that do not fit become "+N more".
// ^ The answer is rewritten, as a log with that many events would give it (the fixture has two landed).
{
  await evaluate(`(() => { const real = window.fetch; window.__sinceFetch = real; window.fetch = async (url, ...rest) => String(url).includes('/since')
    ? new Response(JSON.stringify({ after: 0, replies: 3, tasks: { landed: [322, 324, 325, 326, 327, 329], ready: [330], blocked: [331, 332], started: [333, 334, 335, 336, 337, 338, 339, 340] } }), { headers: { 'content-type': 'application/json' } })
    : real(url, ...rest); })()`);
  await evaluate(`localStorage.setItem('wsx-project-left', JSON.stringify({ ${project}: Date.now() - 2 * 3600 * 1000 })); document.dispatchEvent(new Event('visibilitychange'))`);
  await until("!!document.querySelector('.since')", "no since line for the long list");
  const long = async () => {
    await until(`(() => { const p = document.querySelector('.since p'); return !!p && p.textContent.includes('Landed') && p.textContent.includes('replies'); })()`, 'no long since line at 390 px');
    await pause(300);
    return evaluate(sinceFit);
  };
  const phone = await long();
  const words = ["Landed", "Ready", "Blocked", "Started", "3 replies"];
  if (words.some((word) => !phone.text.includes(word)) || !/\+\d+ more/.test(phone.text)) await fail(`the long since line at 390 px: ${JSON.stringify(phone)}`);
  await shot("since-long");
  await evaluate("window.fetch = window.__sinceFetch");
  await evaluate("document.querySelector('.since button[title=Dismiss]').click()");
  await until("!document.querySelector('.since')", "Dismiss did not close the long line");
}
// ^ The chat opens where it was left: at its end again for what follows.
// ^ A chat reopened at its saved place keeps that place until the first scroll event: a row change
// in the task of this move would put the log back at the top, and the chat would be left there.
for (let attempt = 0; attempt < 10; attempt++) {
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  await pause(300);
  if (await evaluate(atEnd)) break;
}
await go("#/");
await until("!!document.querySelector('.home-row') && !document.querySelector('.composer-field')", "home did not replace the chat");
await go(chat);
await until("!!document.querySelector('.log .bubble') && !!document.querySelector('.pill')", "the chat did not come back");
// ^ The reader's own scroll wins over the saved place: a chat left in the middle and reopened holds that
// place until the first scroll, and a scroll after the reader's wheel in the task of a row change (the
// observer settles before the scroll event, lib.js `readerMoved`) must not be taken back to it. Read at
// once and again after two frames: the scroll event comes with the next frame.
{
  await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = (log.scrollHeight - log.clientHeight) / 2; log.dispatchEvent(new Event('scroll')); })()");
  await until("!!document.querySelector('.jump')", "no jump button after the chat scrolled to its middle");
  await go("#/");
  await until("!!document.querySelector('.home-row') && !document.querySelector('.composer-field')", "home did not replace the chat");
  await go(chat);
  await until("!!document.querySelector('.log .bubble') && !!document.querySelector('.pill')", "the chat did not come back at its saved place");
  const moved = await evaluate(`(async () => {
    const log = document.querySelector('.log'), saved = log.scrollTop;
    log.dispatchEvent(new WheelEvent('wheel', { deltaY: saved >= 150 ? -120 : 120 }));
    log.scrollTop = saved >= 150 ? saved - 120 : saved + 120; const reader = log.scrollTop;
    const row = document.createElement('div');
    log.append(row);
    await Promise.resolve();
    const now = log.scrollTop;
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    const later = log.scrollTop;
    row.remove();
    return { saved, reader, now, later };
  })()`);
  if (Math.abs(moved.reader - moved.saved) < 100 || Math.abs(moved.now - moved.reader) > 1 || Math.abs(moved.later - moved.reader) > 1) {
    await fail(`the reader's scroll was taken back to the saved place by a row change in its task: ${JSON.stringify(moved)}`);
  }
  await evaluate("document.querySelector('.jump')?.click()");
  await until(atEnd, "Jump to latest did not return to the end after the reader's scroll check");
}

phase("Mentions in the composer (docs/web-client-tasks.md Project s");
// --- Mentions in the composer (docs/web-client-tasks.md "Project screen"): `/` lists the owner's
// skills and inserts a request to use one (the manager takes no slash command), `@` lists the
// other projects; no row of the first read slid in.
// ^ The failure names the rows. A status line has no key or time in the page: the chat route's row of its entry has them.
const slid = await evaluate(`(async () => {
  const fresh = [...document.querySelectorAll('.log [data-fresh]')];
  if (!fresh.length) return [];
  const route = (await (await fetch('api/tasks/${project}/chat')).json()).rows;
  return fresh.map((node) => {
    const entry = node.dataset.key ? null : route.find((row) => String(row.id) === node.dataset.id);
    return { key: node.dataset.key ?? entry?.key ?? null, kind: node.className, at: node.dataset.at ?? entry?.unix_ms ?? null, text: node.textContent.trim().replace(/\\s+/g, ' ').slice(0, 120) };
  });
})()`);
if (slid.length) await fail(`rows of the first read play the entry: ${JSON.stringify(slid)}`);
const optionNamed = (name) => `[...document.querySelectorAll('.slash-option')].find((node) => node.querySelector('.slash-name')?.textContent === ${JSON.stringify(name)})`;
// ^ The page in a scheme once its marks have faded to the scheme's colors (app.css transitions).
const inScheme = async (scheme) => { await evaluate(scheme === "light" ? "document.documentElement.dataset.scheme = 'light'" : "delete document.documentElement.dataset.scheme"); await pause(1000); };
// Every row of an open `@` or `#` list at 390 px: two lines in 60 px (a control and a space-4), the key a
// pick types whole on one line under the name (docs/web-client-tasks.md "Project screen"). Captured in both schemes.
async function twoLineList(name) {
  const rows = await evaluate(`[...document.querySelectorAll('.slash-option')].map((row) => {
    const part = (selector) => { const node = row.querySelector(selector), box = node?.getBoundingClientRect();
      return node && { text: node.textContent, top: box.top, bottom: box.bottom, lines: Math.round(box.height / parseFloat(getComputedStyle(node).lineHeight)), cut: node.scrollWidth > node.clientWidth }; };
    return { height: Math.round(row.getBoundingClientRect().height), name: part('.slash-name'), state: part('.slash-state'), key: part('.slash-key'), second: part('.slash-description') };
  })`);
  const wrong = rows.filter(({ height, name, state, key, second }) => height !== 60 || [name, state, key, second].some((part) => !part || part.lines !== 1) || key.cut || !/^[@#]./.test(key.text) || key.top < name.bottom - 1);
  if (size[0] !== 390 || !rows.length || wrong.length) await fail(`${name}: at ${size[0]} px these rows are not two lines with a whole key: ${JSON.stringify(wrong)}`);
  for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`${name}-${scheme}`, ".composer-send"); }
  await inScheme("dark");
}
// A failed read shows the server's error and a Retry in the list, not "Loading…".
await evaluate(`(() => { const real = window.fetch; globalThis.realFetch = real;
  window.fetch = (url, init) => String(url).includes('/mentions') ? Promise.resolve(new Response(JSON.stringify({ error: { code: 'unavailable', message: 'The host is busy.' } }), { status: 503 })) : real(url, init); })()`);
await typeInto(".composer-field", "/");
await until("document.querySelector('.slash-failed')?.textContent === 'The host is busy.' && [...document.querySelectorAll('.slash-note button')].some((node) => node.textContent === 'Retry')",
  "a failed / list does not show its error and Retry", 30);
if (await count(".slash-option")) await fail("a failed / list shows options");
await shot("mentions-failed", ".composer-send");
await evaluate("window.fetch = globalThis.realFetch; [...document.querySelectorAll('.slash-note button')].find((node) => node.textContent === 'Retry').click()");
// ^ Retry reads again: `/` alone lists the first 50 of the owner's 73 linked skills.
if ((await evaluate("document.activeElement?.className")) !== "composer-field") await fail("Retry took the focus from the field");
await until("document.querySelectorAll('.slash-option').length === 50", "the / list does not show the first 50 skills", 30);
await shot("mentions-all-skills", ".composer-send");
await typeInto(".composer-field", "/fixture");
await until(`!!${optionNamed("/fixture-skill")}`, "the / list does not show the fixture skill", 30);
const skillOption = await evaluate(`(() => { const node = ${optionNamed("/fixture-skill")}; return { description: node.querySelector('.slash-description').textContent, source: node.querySelector('.slash-source').textContent,
  label: document.querySelector('.slash-list').getAttribute('aria-label') }; })()`);
if (skillOption.description !== "Fixture skill for the manager" || skillOption.source !== "skill" || skillOption.label !== "Skills") await fail(`the skill option reads ${JSON.stringify(skillOption)}`);
await shot("mentions-skills", ".composer-send");
await evaluate(`${optionNamed("/fixture-skill")}.click()`);
if ((await evaluate("document.querySelector('.composer-field').value")) !== "/fixture-skill ") await fail(`a picked skill reads ${await evaluate("document.querySelector('.composer-field').value")}`);
// ^ `/` opens the list at the start of any word, and a pick after other words reads as part of the sentence.
await typeInto(".composer-field", "Then /fixture");
await until(`!!${optionNamed("/fixture-skill")}`, "the / list does not open after other words", 30);
await shot("mentions-skills-mid-text", ".composer-send");
await evaluate(`${optionNamed("/fixture-skill")}.click()`);
if ((await evaluate("document.querySelector('.composer-field').value")) !== "Then /fixture-skill ") await fail(`a skill picked after other words reads ${await evaluate("document.querySelector('.composer-field').value")}`);
await typeInto(".composer-field", "see src/fix");
await pause(300);
if (await count(".slash")) await fail("a / inside a word opens the skill list");
await typeInto(".composer-field", "Ask @pla");
await until(`!!${optionNamed("plans")}`, "the @ list does not show the other project's chat", 30);
if ((await evaluate("document.querySelector('#slash-list').getAttribute('aria-label')")) !== "Chats") await fail("the @ list is not labelled Chats");
await typeInto(".composer-field", "Ask @");
await until(`!!${optionNamed("plans")}`, "the @ list does not show every chat");
await twoLineList("mentions-chats");
await evaluate(`${optionNamed("plans")}.click()`);
if ((await evaluate("document.querySelector('.composer-field').value")) !== "Ask @plans ") await fail(`a picked chat reads ${await evaluate("document.querySelector('.composer-field').value")}`);
await typeInto(".composer-field", "");
await until("!document.querySelector('.slash')", "the list stayed over an empty field");

phase("The chat reads like a messaging app: no cards, no tray, no s");
// --- The chat reads like a messaging app: no cards, no tray, no strip, no Explain; the
// header names the manager only when it matters.
for (const gone of [".need-card", ".tray", ".brief", ".events"]) {
  if (await count(gone)) await fail(`the chat still has ${gone}`);
}
if (await evaluate("/Explain/.test(document.querySelector('#app').innerText)")) await fail("the chat still offers Explain");
if (await evaluate("document.querySelector('.manager .bar-state')?.textContent ?? ''")) await fail(`an idle manager is named in the header: ${await evaluate("document.querySelector('.manager .bar-state').textContent")}`);
// The owner's message on the right, the manager's reply on the left with its author. A worker's
// result is a muted line, never a bubble: its report is in the task sheet.
let shown = await bubbles();
const ownerAsk = shown.find((bubble) => bubble.side === "out" && bubble.text.startsWith("RUN wsx task land 3"));
// ^ ui's manager is named "Atlas" (tasks.lead.name); plans' reads "plans", its project.
const managerReply = shown.find((bubble) => bubble.side === "in" && bubble.author === "Atlas");
if (!ownerAsk || ownerAsk.author || !managerReply) await fail(`the bubbles are ${JSON.stringify(shown)}`);
if (await evaluate("/line 30 of the report/.test(document.querySelector('.log').textContent) || [...document.querySelectorAll('.bubble-author')].some((node) => / worker$/.test(node.textContent))")) await fail("a worker's report is in the chat");
// ^ The manager's agent in use sits by its name, from the chat's `manager.agent` (docs/web-client-tasks.md "Agent").
const managerAgent = await evaluate(`fetch('api/tasks/${project}/chat').then((r) => r.json()).then((view) => view.manager.agent)`);
// ^ ui's main chat has no goal: it is the lead, on the chats' model as it sets none (docs/tasks.md "Lead").
if (managerAgent?.adapter !== "claude" || managerAgent.model !== "fake-manager" || "fallback" in managerAgent) await fail(`the manager's agent field is ${JSON.stringify(managerAgent)}`);
if ((await text(".bar-title .bar-model"))[0] !== `${managerAgent.model} ${managerAgent.effort}`) await fail("the manager chat's top row does not name the model and effort");
await shot("project", ".composer-send");
// The chat opens at its newest message; scrolled up, it shows Jump to latest.
for (let attempt = 0; attempt < 100 && !(await evaluate(atEnd)); attempt++) await pause(100);
if (!(await evaluate(atEnd))) await fail(`the manager chat did not open at its end: ${await evaluate(`JSON.stringify({ top: document.querySelector('.log').scrollTop,
  height: document.querySelector('.log').scrollHeight, client: document.querySelector('.log').clientHeight, read: localStorage.getItem('wsx-read'), visible: document.visibilityState })`)}`);
await evaluate("document.querySelector('.log').scrollTop = 0");
await until("!!document.querySelector('.jump')", "no jump button after scrolling the manager chat up");
await click(".jump");
await until(`!document.querySelector('.jump') && ${atEnd}`, "Jump to latest did not go to the end of the manager chat");
// A landed task with things to check is its needs-you row, not a muted "#7 landed" line.
await until("[7, 8].every((n) => document.querySelector(`.log .need-line[data-key=task-${n}]`))", "the landed tasks with things to check have no row");
// ^ A task's lines are one, its newest (docs/tasks.md, threads): #5 was ready, then closed, and shows
// "#5 closed" alone, never also "#5 ready" or its resolution "#5 was closed and discarded".
await until(statusSays(5, "closed"), "#5's close left no muted line");
const fiveLines = `${statusLines}.map((node) => node.textContent.trim()).filter((words) => /^#5 /.test(words))`;
// ^ Read until it settles: a second line that stays still fails (the run that showed two had passed on the same commit before).
await until(`${fiveLines}.length === 1 && ${fiveLines}[0].startsWith('#5 closed')`, async () => `#5 shows as ${await evaluate(`JSON.stringify(${fiveLines})`)}`, 30);
// ^ The manager's reply to a turn of only events (the fake says "noted events") is a muted line
// under the manager's name, never a bubble and never joined to an event.
await until("[...document.querySelectorAll('.reply-line .reply-text')].some((node) => node.textContent.includes('noted events'))", "a reply to events is not a muted line", 60);
// ^ On a failure it names what drew the reply: the node's classes, data-key and text. It failed when a poll after an id hung the
// pending approvals a1 and a2 on this reply (`chat::page` now tags only their carrier).
const eventReplyNodes = await evaluate("JSON.stringify([...document.querySelectorAll('.bubble, .status-line')].filter((node) => node.textContent.includes('noted events')).map((node) => ({ class: node.className, key: node.dataset.key ?? null, kind: node.dataset.kind ?? null, text: node.textContent.trim().slice(0, 160) })))");
if (eventReplyNodes !== "[]") await fail(`a reply to events is a bubble or joined to an event: ${eventReplyNodes}`);
if (await evaluate("document.querySelector('.reply-line')?.firstElementChild?.textContent !== 'Atlas'")) await fail("the first reply to events is not under the manager's name");
// ^ Each event its own line: at most one chip, only at its start; a task number
// inside a sentence, also in a reply to events, is plain text.
// ^ A task with To check items says how many wait at the end of its one row ("#2 · 1 to check", group_checks).
const eventLines = await evaluate(`[...document.querySelectorAll('.status-line')].filter((node) => / · /.test(node.textContent.replace(/ · (\\d+ to check|all checked)$/, ''))
  || node.querySelectorAll('.task-chip').length > (node.firstChild?.matches?.('.task-chip, .token') ? 1 : 0)).map((node) => node.textContent)
  .concat([...document.querySelectorAll('.reply-text .task-chip')].map((node) => 'reply chip ' + node.textContent))`);
if (eventLines.length) await fail(`the event lines read ${JSON.stringify(eventLines)}`);
// ^ A long reply shows its first sentence whole and More; More shows the rest.
const longReply = "[...document.querySelectorAll('.reply-text')].find((node) => node.querySelector('button'))";
const longShown = `${longReply}?.firstChild?.textContent === 'noted events.'`;
// ^ A row after it (an event line) folds it with the run above (bubbles.js `folded`): the folds open.
const lastRows = "[...document.querySelectorAll('.log > *')].slice(-8).map((node) => `${node.className}: ${node.textContent.trim().slice(0, 60)}`)";
let foldedRows = null;
for (let attempt = 0; attempt < 60 && !(await evaluate(longShown)); attempt++) {
  if (attempt === 30 && await count(".log .fold-toggle[aria-expanded=false]")) {
    foldedRows = await evaluate(lastRows);
    await evaluate("document.querySelectorAll('.log .fold-toggle[aria-expanded=false]').forEach((node) => node.click())");
  }
  await pause(100);
}
if (foldedRows) fs.appendFileSync(path.join(captures, "follow-end.txt"), `the long reply to events was in a closed fold: ${JSON.stringify(foldedRows)}\n`);
if (!(await evaluate(longShown))) await fail(`a long reply to events does not show its first sentence and More; the chat's last rows are ${JSON.stringify(await evaluate(lastRows))}`);
for (const scheme of ["dark", "light"]) {
  await inScheme(scheme);
  await evaluate(`${longReply}.scrollIntoView({ block: 'center' })`);
  await shot(`events-${scheme}`);
}
// ^ Back to the dark scheme's colors before a later check reads them.
await inScheme("dark");
await evaluate(`${longReply}.querySelector('button').click()`);
await until("[...document.querySelectorAll('.reply-text')].some((node) => /^noted events\\. #\\d+ landed, so its change is on main and nothing else waits for you\\.$/.test(node.textContent))", "More did not show the whole reply");
// ^ The reader's scroll into the last 80 px is not pulled on to the end (lib.js `settle`, task 515): the reader goes to the end.
await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
await until(atEnd, async () => `the chat did not go back to its end: ${JSON.stringify(await evaluate("(() => { const log = document.querySelector('.log'); return { height: log.scrollHeight, top: log.scrollTop, view: log.clientHeight, last: [...log.children].slice(-3).map((node) => node.className + ':' + node.offsetHeight) }; })()"))}`);

phase("The pills: the composer row holds one pill for each of For y");
// --- The pills: the composer row holds one pill for each of For you (Needs you and To check), Tasks and Routines,
// between the attach button and Send, each an icon and its count (the label from 900 px, the wide layout) and
// none for a count of 0. A tap opens that pill's list over the composer; one list at a time. No
// deploy facts here. Opening a list keeps the chat at its end.
const pillWords = () => evaluate("[...document.querySelectorAll('.pill:not([data-kind=threads])')].map((node) => node.getAttribute('aria-label')).join(' | ')");
const pressed = () => evaluate("[...document.querySelectorAll('.pill[aria-pressed=true]')].map((node) => node.dataset.kind).join()");
// ^ Routines is the third pill: nightly and idle are on (weekly is off), and its list is read after the chat.
const PILLS = "7 for you | 5 tasks | 2 routines";
const expectPills = async (who) => {
  for (let attempt = 0; attempt < 100 && (await pillWords()) !== PILLS; attempt++) await pause(100);
  if ((await pillWords()) !== PILLS) await fail(`${who} read ${await pillWords()}`);
};
await expectPills("the pills");
if (!/^\d+ threads?$/.test(await evaluate("document.querySelector('.pill[data-kind=threads]')?.getAttribute('aria-label') ?? ''"))) await fail("the chat has no Threads pill with its count");
const pillLook = await evaluate(`[...document.querySelectorAll('.pill:not([data-kind=threads])')].map((node) => ({ kind: node.dataset.kind, count: node.querySelector('.pill-count').textContent.trim(), icon: !!node.querySelector('svg.icon'),
  label: getComputedStyle(node.querySelector('.pill-label')).display, pressed: node.getAttribute('aria-pressed') }))`);
if (pillLook.map((pill) => `${pill.kind}:${pill.count}`).join() !== "you:7,tasks:5,routines:2" || pillLook.some((pill) => !pill.icon || pill.label !== "none" || pill.pressed !== "false")) {
  await fail(`the pills are not an icon and a count at 390 px: ${JSON.stringify(pillLook)}`);
}
if (await count(".reservoir-list") || await count(".reservoir")) await fail("a list is open before a tap");
const inStore = (body) => evaluate(`(async () => { const { state, update } = await import(new URL('store.js', document.querySelector('script[type=module]').src)); ${body} })()`);
await shot("pills-rest", ".composer-send");
// A device without task_act (a view-only grant: its session lists no such capability) has no
// composer, and still has the pills and their lists, with no action on any row.
const withCapabilities = (list) => inStore(`update({ site: { ...state.site, capabilities: ${JSON.stringify(list)} } })`);
const capabilities = await inStore("return [...state.site.capabilities]");
await withCapabilities(capabilities.filter((name) => name !== "task_act"));
await until("!document.querySelector('.composer-field') && document.querySelectorAll('.pill:not([data-kind=threads])').length === 3", "a device without task_act lost its pills");
if (!(await evaluate("!!document.querySelector('.pills.pill-bar') && !document.querySelector('.composer-send') && !document.querySelector('.composer-row .pill')"))) await fail("the pills of a device without task_act are not in a bar of their own");
await expectPills("the pills of a device without task_act");
await openReservoir();
if ((await rows()).length !== 6 || (await rows()).some((row) => row[3] !== "")) await fail(`a device without task_act has actions in the For you list: ${JSON.stringify(await rows())}`);
await shot("pills-view-only", ".pill-bar");
await openReservoir("tasks");
// ^ The tasks that wait for the owner are the For you list's: the Tasks list has the row "N wait for you", then #6.
if ((await rows()).map((row) => row[0]).join() !== ",#6") await fail(`a device without task_act sees the Tasks rows ${JSON.stringify(await rows())}`);
await click(".pill[aria-pressed=true]");
await until("!document.querySelector('.reservoir')", "a tap on the open pill did not close the list of a device without task_act");
await withCapabilities(capabilities);
await until("!!document.querySelector('.composer-row .pill') && !document.querySelector('.pill-bar')", "the pills did not go back into the composer row");

// Counts change as events change them (docs/web-client-tasks.md "Motion"). A pill with a count of 0 is gone. The store is changed in
// the page, as an event would, with the server's `counts` the pills read.
const original = await inStore(`return JSON.parse(JSON.stringify(state.tasks[${project}]))`);
const runners = () => inStore(`const ov = state.tasks[${project}], base = ov.tasks.find((task) => task.stage === 'working');
  update({ tasks: { ...state.tasks, [${project}]: { ...ov, tasks: [...ov.tasks, { ...base, id: 91, title: 'second runner' }, { ...base, id: 92, title: 'third runner' }], counts: { ...ov.counts, open: ov.counts.open + 2 } } } })`);
const restored = () => inStore(`update({ tasks: { ...state.tasks, [${project}]: ${JSON.stringify(original)} } })`);
await runners();
const runningIs = (label, where) => until(`document.querySelector('.pill[data-kind=tasks]')?.getAttribute('aria-label') === '${label}'`, where);
const openNow = original.counts.open;
await runningIs(`${openNow + 2} tasks`, "the Tasks pill did not count two more tasks");
await restored();
await runningIs(`${openNow} tasks`, "the Tasks pill did not go back to its count");
// ^ Nothing waits and nothing is left to check: only Tasks stays; with nothing, no pill at all.
await inStore(`const ov = state.tasks[${project}]; update({ tasks: { ...state.tasks, [${project}]: { ...ov, needs: [], asks: [], to_check: 0, check_items: [], counts: { ...ov.counts, needs: 0, check: 0 } } } })`);
await until(`(document.querySelector('.pills')?.textContent ?? '').includes('${openNow}') && !document.querySelector('.pill[data-kind=you]')`, "a pill with a count of 0 is still shown");
if ((await pillWords()) !== `${openNow} tasks | 2 routines`) await fail(`with nothing to answer or check the pills read ${await pillWords()}`);
await inStore(`const ov = state.tasks[${project}]; update({ tasks: { ...state.tasks, [${project}]: { ...ov, tasks: [], counts: { ...ov.counts, open: 0 } } } })`);
await until("document.querySelectorAll('.pill:not([data-kind=threads])').length === 1 && !!document.querySelector('.pill[data-kind=routines]')", "with the three counts at 0 a pill other than Routines is still shown");
await restored();
await until("document.querySelectorAll('.pill:not([data-kind=threads])').length === 3", "the pills did not come back");
await go("#/");
await go(chat);
await until("!!document.querySelector('.pill')", "the chat did not come back");

// Open, a list's first row shows whole in the list, and the pill is pressed.
async function firstRowInside(where) {
  const seen = await evaluate(`(() => { const body = document.querySelector('.reservoir-scroll'), box = body.getBoundingClientRect(), row = body.querySelector('.need').getBoundingClientRect();
    return { inside: row.top >= box.top && row.bottom <= box.bottom && row.left >= box.left && row.right <= box.right + 0.5 && body.scrollTop === 0,
      box: [box.top, box.bottom, box.left, box.right].map(Math.round), row: [row.top, row.bottom, row.left, row.right].map(Math.round) }; })()`);
  if (!seen.inside) await fail(`${where}: the open list's first row is off: ${JSON.stringify(seen)}`);
}
await openReservoir();
await firstRowInside("with items that need the owner");
if ((await pressed()) !== "you" || (await count(".reservoir-list")) !== 1) await fail(`after a tap on For you ${await pressed()} is pressed`);
if (!(await evaluate("document.querySelector('.pill[data-kind=you]').getAttribute('aria-controls') === 'reservoir-list' && !!document.getElementById('reservoir-list')"))) await fail("the open pill does not name its list");
await shot("pills-you-open", ".composer-send");
if (!(await evaluate(atEnd))) await fail(`opening a list took the chat off its end: ${JSON.stringify(await evaluate("(() => { const log = document.querySelector('.log'); return { top: log.scrollTop, height: log.scrollHeight, client: log.clientHeight, jump: !!document.querySelector('.jump') }; })()"))}`);
const listedRows = await rows();
const rowWords = listedRows.map((row) => `${row[0]} ${row[3]}`);
// ^ Done tasks (#7, #8) are not in it. A task without --title is named by its worker summary's
// first sentence ("did: WORK b.txt").
// ^ The For you list: one row for each task that waits (what to do, then its title; no button, its
// thread has them), the most urgent first, then the approvals with theirs (#3, #4: that row alone).
const asks = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.task_asks.map((ask) => ['#' + ask.task, ask.line.replace(/^#\\d+: /, ''), ask.lands ? ask.lands + ' · ' + ask.title : ask.title, '', ask.kind]))`);
if (asks.map((ask) => `${ask[0]} ${ask[4]}`).slice(0, 2).join("|") !== "#1 waiting|#2 land" || asks.slice(2).some((ask) => ask[4] !== "check")) await fail(`the tasks that wait are ${JSON.stringify(asks)}`);
const expectedRows = [...asks.map((ask) => `${ask[0]} `), " Deny+Approve", " Deny+Approve"];
if (rowWords.join("|") !== expectedRows.join("|")) await fail(`the For you rows are ${JSON.stringify(listedRows)}`);
if (JSON.stringify(listedRows.slice(0, asks.length)) !== JSON.stringify(asks.map((ask) => ask.slice(0, 4)))) await fail(`the task rows are ${JSON.stringify(listedRows)}, not ${JSON.stringify(asks)}`);
const approvalsAt = asks.length;
if (listedRows[approvalsAt][1] !== "Approve land #3" || listedRows[approvalsAt + 1][1] !== "Approve land #4" || listedRows[approvalsAt][2] !== "did: WORK b.txt") await fail(`the Needs you rows read ${JSON.stringify(listedRows)}`);
// ^ One list at a time: a tap on another pill switches, a tap on the open pill closes.
await click(".pill[data-kind=tasks]");
await until("!!document.querySelector('.reservoir-list[aria-label=Tasks]') && !document.querySelector('.reservoir-list[aria-label=\"For you\"]')", "a tap on Tasks did not switch the list");
if ((await pressed()) !== "tasks" || (await count(".reservoir-list")) !== 1) await fail(`after a tap on Tasks ${await pressed()} is pressed`);
// ^ The Tasks list has no For you band: the tasks that wait for the owner are the For you list's, and one muted row
// "N wait for you" (the pill's count) opens it. The task that moves stays under Moving (owner 5237, 5281).
const taskRows = await rows();
const pillYou = Number(await evaluate("document.querySelector('.pill[data-kind=you]').getAttribute('aria-label').match(/\\d+/)[0]"));
if (taskRows.map((row) => row[0]).join() !== ",#6" || taskRows[0][1] !== `${pillYou} wait for you` || !/^keep a worker busy WAIT /.test(taskRows[1][1])) await fail(`the Tasks rows are ${JSON.stringify(taskRows)}`);
if ((await evaluate("[...document.querySelectorAll('.reservoir-band')].map((band) => band.dataset.band).join()")) !== "moving") await fail("the Tasks bands are not only Moving: a For you band is back");
await evaluate("document.querySelector('.reservoir-list .need[data-key=wait-for-you] .row-open').click()");
await until("!!document.querySelector('.reservoir-list[aria-label=\"For you\"]') && !document.querySelector('.reservoir-list[aria-label=Tasks]')", "the row \"N wait for you\" did not open the For you list");
await click(".pill[data-kind=tasks]");
await until("!!document.querySelector('.reservoir-list[aria-label=Tasks]')", "a tap on Tasks did not switch back");
await click(".pill[data-kind=you]");
await until("!!document.querySelector('.reservoir-list[aria-label=\"For you\"]') && !document.querySelector('.reservoir-list[aria-label=Tasks]')", "a tap on For you did not switch the list");
await shot("pills-check-open", ".composer-send");
await click(".pill[data-kind=you]");
await until("!document.querySelector('.reservoir')", "a tap on the open pill did not close its list");
if ((await pressed()) !== "") await fail(`a closed list leaves ${await pressed()} pressed`);
await shot("pills", ".composer-send");
await listHeaders();
await openReservoir();
// ^ The three lists use one row type: a task's number follows its title (docs/web-client-tasks.md "Project screen").
const listLook = async (kind) => {
  await openReservoir(kind);
  await until(`!!document.querySelector('.reservoir-list[aria-label="${LISTS[kind]}"] .need:not([data-key=wait-for-you]) .row-title > *')`, `the first row of ${LISTS[kind]} has no title`);
  // ^ The row of the list just opened, not of the one that was open before.
  return evaluate(`(() => { const row = document.querySelector('.reservoir-list[aria-label="${LISTS[kind]}"] .need:not([data-key=wait-for-you])');
    // ^ The Tasks list's first task row is the moving one (#6): the For you tasks are in the For you list.
    return { number: ${NUMBER}, after: (() => { const number = row.querySelector('.task-number'); return !number || number.previousElementSibling.className === 'row-label'; })() }; })()`);
};
const looks = { tasks: await listLook("tasks"), you: await listLook("you") };
if (!/^#\d+$/.test(looks.tasks.number) || !looks.tasks.after || !looks.you.after) await fail(`a row's number does not follow its title: ${JSON.stringify(looks)}`);
await openReservoir();
// ^ A task's row opens its thread with the ask in the frame it opens, with no loading step, on a
// phone and a wide screen.
for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
  await resize([width, height, scale]);
  await openReservoir();
  // ^ The read ahead of every item's task (`readTaskAhead`) leaves no mark the page shows: wait for the page's requests to end.
  await until("globalThis.wsxFetching === 0", "the read ahead of the tasks did not end");
  const atOnce = await evaluate(`new Promise((done) => { ${rowOf("#2")}.querySelector('.row-open').click();
    requestAnimationFrame(() => requestAnimationFrame(() => done({ open: !!document.querySelector('dialog.task-sheet'),
      loading: !!document.querySelector('dialog.task-sheet .loading'), ask: !!document.querySelector('dialog.task-sheet .ask-bubble') }))); })`);
  if (!atOnce.open || atOnce.loading || !atOnce.ask) await fail(`a need's sheet did not show its content at once at ${width} px: ${JSON.stringify(atOnce)}`);
  await shot(`need-open-${width}`, ".composer-send");
  await closeSheet("a need's sheet", chat);
  for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`list-you-${width}-${scheme}`, ".composer-send"); }
  await inScheme("dark");
  // ^ #3's land is a pending approval: its sheet offers Approve and Deny, not a Land beside them (`owner_actions`).
  await openReservoir();
  await evaluate(`${rowOf("Approve land #3")}.querySelector('.row-open').click()`);
  await until("!!document.querySelector('dialog.task-sheet .task-next button[aria-label=\"Approve land #3\"]')", `#3's sheet shows no Approve at ${width} px`);
  if ((await nextButtons()).join() !== "Deny,Approve,Take over") await fail(`#3 with a pending land approval offers ${await nextButtons()} at ${width} px`);
  if ((await evaluate(`fetch('api/tasks/${project}/t/3').then((r) => r.json()).then((task) => task.actions)`)).includes("land")) await fail("the API offers Land beside a pending land approval");
  await closeSheet("#3's sheet", chat);
  await openReservoir("tasks");
  for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`list-tasks-${width}-${scheme}`, ".composer-send"); }
  await inScheme("dark");
  await openReservoir();
}
// ^ In the wide layout (900 px) the three pills carry their words after the count.
await resize([1280, 800, 1]);
await until("document.querySelectorAll('.pill:not([data-kind=threads])').length === 3", "the pills are not in the wide chat");
const wide = await evaluate(`(() => ({ labels: [...document.querySelectorAll('.pill:not([data-kind=threads])')].map((node) => getComputedStyle(node.querySelector('.pill-label')).display === 'none' ? '' : node.querySelector('.pill-label').textContent.trim()).join('|'),
  names: [...document.querySelectorAll('.pill:not([data-kind=threads])')].map((node) => node.getAttribute('aria-label')).join('|') }))()`);
if (wide.labels !== "For you|Tasks|Routines" || wide.names !== "7 for you|5 tasks|2 routines") await fail(`the wide pills read ${JSON.stringify(wide)}`);
await shot("pills-wide", ".composer-send");
await resize([390, 844, 2]);
await openReservoir();
// ^ The manager's reply that asked for both approvals holds one tag each, no Approve or Deny: the
// tag opens Needs you at that approval's row, the one place to approve (docs/web-client-tasks.md "Project screen").
const tagsOf = () => evaluate("[...document.querySelectorAll('.bubble[data-side=in] .bubble-need')].map((node) => node.textContent.trim())");
const inBubble = await tagsOf();
if (inBubble.join("|") !== "Needs you: Approve land #3|Needs you: Approve land #4" || await count(".bubble .bubble-approval, .bubble .need-action")) await fail(`the reply bubble's approvals are ${JSON.stringify(inBubble)}`);
await evaluate("document.querySelector('.bubble .bubble-need').scrollIntoView({ block: 'center' })");
await shot("reply-approvals");
await closeReservoir();
// ^ The mark lasts 2 s, so an observer records it; the row's place is read once the list has settled.
await evaluate(`window.marked = new Set(); new MutationObserver((list) => { for (const change of list) if (change.target.hasAttribute('data-found') && change.target.dataset.key) window.marked.add(change.target.dataset.key); })
  .observe(document.body, { subtree: true, attributes: true, attributeFilter: ['data-found'] })`);
for (const [at, label] of [[1, "Approve land #4"], [0, "Approve land #3"]]) {
  await evaluate(`document.querySelectorAll('.bubble .bubble-need')[${at}].click()`);
  await until(`!!document.querySelector('.reservoir-list[aria-label="For you"]') && ${rowOf(label)} && window.marked.has(${rowOf(label)}.dataset.key)`, `the tag of ${label} did not open its row marked in Needs you`);
  await until(`(() => { const box = document.querySelector('.reservoir-scroll').getBoundingClientRect(), at = ${rowOf(label)}.getBoundingClientRect(); return at.top >= box.top - 1 && at.bottom <= box.bottom + 1; })()`, `the row of ${label} is not in view in Needs you`);
  await shot(`reply-approval-row-${at}`, ".composer-send");
  await closeReservoir();
}
await openReservoir();
await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
await until(atEnd, "the chat did not go back to its end", 100);
// ^ A task row's number follows its title (docs/web-client-tasks.md "Project screen").
const chipFirstOk = async (where) => {
  const chips = await evaluate(`[...document.querySelectorAll('.reservoir-list .need')].map((row) => row.querySelector('.task-number')).filter(Boolean).map((num) => num.previousElementSibling.className === 'row-label')`);
  if (!chips.length || chips.includes(false)) await fail(`${where}: a row's number does not follow its title: ${JSON.stringify(chips)}`);
};
await chipFirstOk("For you");
await openReservoir("tasks");
await chipFirstOk("Tasks");
// ^ A working task's line has the play glyph in the working color; a waiting one has the pause glyph.
if (!(await evaluate(`!!${rowOf("#6")}.querySelector('.row-glyph[data-tone=working]')`))) await fail("the working task's line has no working glyph");
const agentField = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((view) => view.tasks.find((task) => task.id === 6).agent)`);
if (agentField?.adapter !== "claude" || !agentField.model || "fallback" in agentField) await fail(`#6's agent field is ${JSON.stringify(agentField)}`);
const runningContext = await evaluate(`${rowOf("#6")}.querySelector('.row-context').textContent`);
if (!agentField.effort || !runningContext.endsWith(`${agentField.model} ${agentField.effort}`)) await fail(`a working row's context reads ${runningContext}`);
if (await count(".reservoir .facts-line")) await fail("the reservoir still shows the deploy facts");
await shot("reservoir-open", ".composer-send");
await openReservoir();
await resize([390, 420, 2]);
await shot("reservoir-short", ".composer-send");
await resize([320, 568, 2]);
await shot("reservoir-narrow", ".composer-send");
// ^ A short window: the list scrolls inside itself and the composer stays on screen.
for (const [width, height, scale] of [[390, 560, 2], [1280, 520, 1]]) {
  await resize([width, height, scale]);
  await openReservoir();
  const scrolled = await evaluate(`(async () => { const list = document.querySelector('.reservoir-scroll');
    list.scrollTop = list.scrollHeight; await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    return { scrolls: list.scrollHeight > list.clientHeight + 1, moved: list.scrollTop > 0, composer: document.querySelector('.composer').getBoundingClientRect().bottom <= innerHeight + 0.5 }; })()`);
  if (!scrolled.scrolls || !scrolled.moved || !scrolled.composer) await fail(`the list does not scroll inside itself at ${width} px: ${JSON.stringify(scrolled)}`);
  await shot(`reservoir-scrolled-${width}`, ".composer-send");
  await evaluate("document.querySelector('.reservoir-scroll').scrollTop = 0");
}
// ^ With many running tasks and a To check count, the open list shows its tasks.
const beforeRunners = await inStore(`return JSON.parse(JSON.stringify(state.tasks[${project}]))`);
await inStore(`const ov = state.tasks[${project}], base = ov.tasks.find((task) => task.stage === 'working');
  update({ tasks: { ...state.tasks, [${project}]: { ...ov, needs: [], to_check: 16, check_items: Array.from({ length: 16 }, (_, n) => ({ id: 'c' + (90 + n), task: 7, check: 'check ' + n + ' with words long enough to be cut at the end of its line', pass_if: 'it passes' })), tasks: [base, { ...base, id: 91, title: 'a second running task' }], counts: { running: 2 + ov.waiting.length, open: 2 + ov.waiting.length, needs: ov.asks.length, check: 16 } } } })`);
await resize([390, 844, 2]);
await openReservoir("tasks");
await until("document.querySelectorAll('.reservoir-list[aria-label=Tasks] .need:not([data-key=wait-for-you])').length === 2", "the Tasks list does not show two tasks");
await shot("reservoir-two-running", ".composer-send");
await openReservoir("you");
await inStore(`update({ tasks: { ...state.tasks, [${project}]: ${JSON.stringify(beforeRunners)} } })`);
await inStore(`const ov = state.tasks[${project}], base = ov.tasks.find((task) => task.stage === 'working');
  update({ tasks: { ...state.tasks, [${project}]: { ...ov, tasks: [...ov.tasks, ...[1, 2, 3, 4, 5, 6].map((n) => ({ ...base, id: 90 + n, title: 'runner ' + n + ' with a title long enough to be cut at the end' }))], counts: { ...ov.counts, open: ov.counts.open + 6 } } } })`);
for (const [width, height, scale] of [[390, 844, 2], [390, 560, 2], [900, 700, 1]]) {
  await resize([width, height, scale]);
  await openReservoir("tasks");
  // ^ The list holds every open task (`flow.place`): the project's own and the six runners.
  const waitsForYou = new Set(beforeRunners.needs.map((item) => item.task));
  const shownTasks = beforeRunners.tasks.filter((task) => task.flow?.place && !waitsForYou.has(task.id)).length + 6;
  // ^ A task that waits for the owner is in the For you list, not here.
  await until(`document.querySelectorAll('.reservoir-list[aria-label=Tasks] .need[data-key^="run-"]').length === ${shownTasks}`, `the Tasks list does not show ${shownTasks} tasks at ${width} px`);
  await shot(`reservoir-many-running-${width}x${height}`, ".composer-send");
}
await inStore(`update({ tasks: { ...state.tasks, [${project}]: ${JSON.stringify(beforeRunners)} } })`);
// ^ The reply menu is fixed to the viewport: it opens at the press point, kept on screen. An
// ancestor with layout containment (container-type: size on the chat) would make the chat its
// containing block and move it by the chat's offset.
for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
  await resize([width, height, scale]);
  await until("!!document.querySelector('.log > [data-quote]')", `no message to press at ${width} px`);
  let at = null;
  // ^ Any scroll closes the menu by design (reply.js): a late settle of the log can come between the press and the read, so the press is repeated.
  let placed = null;
  for (let attempt = 0; attempt < 5 && !placed; attempt++) {
    at = await evaluate(`(() => { const node = document.querySelector('.log > [data-quote]:not([data-quote=""]) .bubble-body p') ?? document.querySelector('.log > [data-quote]:not([data-quote=""])');
      node.scrollIntoView({ block: 'center' }); const rect = node.getBoundingClientRect(); return { x: Math.round(rect.left + 12), y: Math.round(rect.top + 8) }; })()`);
    await doubleTap(at);
    await until("!!document.querySelector('.reply-menu')", `a press on a manager message opened no reply menu at ${width}x${height}`);
    await pause(100);
    placed = await evaluate(`(() => { const box = document.querySelector('.reply-menu')?.getBoundingClientRect(); return box && { left: box.left, top: box.top, width: box.width, height: box.height }; })()`);
  }
  if (!placed) await fail(`the reply menu closed again and again at ${width}x${height}`);
  const want = { left: Math.min(at.x, width - placed.width), top: Math.min(at.y, height - placed.height) };
  if (Math.abs(placed.left - want.left) > 1 || Math.abs(placed.top - want.top) > 1) await fail(`the reply menu is at ${Math.round(placed.left)},${Math.round(placed.top)} not ${want.left},${want.top} at ${width}x${height}`);
  // ^ The double tap is the menu's, not a zoom of the page (touch-action: pan-x pan-y), and selects no word.
  const after = await evaluate("({ selected: getSelection().toString(), scale: visualViewport.scale })");
  if (after.selected || after.scale !== 1) await fail(`a double ${width < 600 ? "tap" : "click"} on a manager message left ${JSON.stringify(after)} at ${width} px`);
  await shot(`reply-menu-manager-${width}`);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))");
  await until("!document.querySelector('.reply-menu')", `Escape did not close the reply menu at ${width} px`);
}
// ^ 1280 px is the wide layout: its page tree is another, so the list comes back closed.
await resize([390, 844, 2]);
await openReservoir();
// The owner answers #1 in the chat, and the manager relays with `wsx task add` (docs/web-client-tasks.md "Project screen").
const answerKey = await evaluate(`${rowOf("#1")}.dataset.key`);
// Clear in place, one row after another: the manager's add resumes #1; Approve land #3 lands
// it; #1, ready, lands. The chat stays at its end, and the settled items become muted lines
// that join when close together.
await typeInto(".composer-field", `#1 go on\nRUN wsx task add 1 "WORK answered.txt" -p ui --json`);
await click(".composer-send");
await until(`!document.querySelector('.reservoir .need[data-key=${JSON.stringify(answerKey)}]')`, "the answer did not clear the row of #1", 300);
// ^ The chat says the answer as a status line, once the manager's turn has run the add: the row clears before that, and on a loaded machine the turn takes more than a few seconds.
await until(`${statusLines}.some((node) => /#1 got an answer/.test(node.textContent))`, "the answer in the reservoir left no status line", 600);
// ^ A line keeps its element while newer lines arrive: a row made again would play its entry
// again and take the scroll anchor with it. A message after the line ends its run, so no fold
// takes it in.
await typeInto(".composer-field", "STATUS after the answer");
await click(".composer-send");
// ^ An `open:` reply after the owner's last message; a reply to the events of the steps before may come after it (CI run 43697878989: "noted events" was the last bubble).
const answeredOpen = "(() => { const bubbles = [...document.querySelectorAll('.log .bubble')]; return bubbles.slice(bubbles.findLastIndex((node) => node.dataset.side === 'out') + 1).some((node) => node.dataset.side === 'in' && node.textContent.includes('open:')) && !document.querySelector('.log .typing'); })()";
await until(answeredOpen, "no reply after the answer", 300);
// ^ A reply that ends with a question carries "Asks you", and the overview's
// `asks` lists it, until an owner message answers it (docs/web-client-tasks.md "Project screen").
const asking = "[...document.querySelectorAll('.log .bubble[data-side=in]')].find((node) => node.textContent.includes('Should I land it now?'))";
const askTags = "[...document.querySelectorAll('.log .bubble[data-asks]')]";
const overviewAsks = () => evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((view) => view.asks)`);
await typeInto(".composer-field", "ASK");
await click(".composer-send");
await until(`!!${asking} && !document.querySelector('.log .typing')`, "no reply to the question", 300);
const askBubble = await evaluate(`({ tags: ${askTags}.length, own: ${asking}.dataset.asks, label: ${asking}.getAttribute('aria-label') })`);
if (askBubble.tags !== 1 || askBubble.own !== "" || !/Asks you/.test(askBubble.label)) await fail(`a reply that asks reads ${JSON.stringify(askBubble)}`);
if ((await overviewAsks())?.length !== 1) await fail("the overview does not say the manager asks");
const askRow = async () => (await chatRows()).findLast((row) => row.text.includes("Should I land it now?"));
{
  const row = await askRow();
  if (row?.kind !== "message" || row.author !== "manager" || row.asks !== true || row.post) await fail(`the asking reply's row is ${JSON.stringify(row)}`);
}
await entered();
await shot("asks-you", ".composer-send");
// ^ A later report does not drop the mark: plans' manager asks ui's, whose answer is a reply that
// is not quiet and asks nothing. The chat keeps its tag and the Home row, from the real overview,
// shows the same on that row only (docs/web-client-tasks.md "Home").
await evaluate(`fetch('api/tasks/${plansArg}/say', { method: 'POST', headers: { 'content-type': 'application/json' }, body: ${JSON.stringify(JSON.stringify({ text: 'RUN wsx chat say -p ui --from-chat "How is ui now?" --json' }))} })`);
// ^ In ui's chat the question is a `Talked to` row; ui's report on it is a muted line after it, not a bubble.
// ^ A read of the route a second apart: `until` asks every 100 ms, and each ask spends the device's request budget (429 in the console).
const reported = async () => {
  const rows = await chatRows();
  const asked = rows.findIndex((row) => row.kind === "talk" && row.said.some((one) => one.text.includes("How is ui now?")));
  return asked >= 0 && rows.slice(asked + 1).some((row) => (row.kind === "quiet" || row.kind === "message") && row.author !== "owner") && !(await count(".log .typing"));
};
for (let waited = 0; !(await reported()); waited++) {
  if (waited >= 120) await fail("no report after the question");
  await pause(1000);
}
if ((await evaluate(`${askTags}.length`)) !== 1) await fail("a later report dropped the chat's Asks you");
if ((await overviewAsks())?.length !== 1) await fail("a later report dropped the overview's asks");
const askingChat = await evaluate("location.hash");
const homeAskRows = "[...document.querySelectorAll('.home-rows > .row:has(.home-row)')].filter((row) => row.querySelector('.row-label[data-tone=accent]') && /Asks you/.test(row.querySelector('.row-label').textContent) && !row.querySelector('.row-asks, .row-label .icon')).map((row) => row.dataset.key).sort().join()";
// ^ plans may still hold an open question of its log (test-web-client.py): the rows that ask are
// the projects whose overview lists one, ui among them.
const askingNow = async () => (await evaluate(`Promise.all([${project}, ${plansArg}].map((id) => fetch('api/tasks/' + id).then((r) => r.json()).then((view) => view.asks.length ? String(id) : '')))`)).filter(Boolean).sort().join();
const askingKeys = await askingNow();
if (!askingKeys.split(",").includes(String(project))) await fail(`the asking project is not in the overviews' asks: ${askingKeys}`);
await go("#/");
await until(`${homeAskRows} === ${JSON.stringify(askingKeys)}`, "Asks you is not on the rows of the projects whose manager asks", 100);
await entered();
await shot("home-asks");
await go(askingChat);
await until(`!!${asking}`, "the chat did not come back after Home", 100);
await typeInto(".composer-field", "STATUS after the question");
await click(".composer-send");
await until(`${askTags}.length === 0`, "the owner's message did not clear Asks you", 30);
// ^ The approvals' events of the steps before may reach the chat after the owner's message; its reply is the last bubble then, so the answer is any bubble after the message.
const answeredAfterQuestion = `(() => { const all = [...document.querySelectorAll('.log .bubble')], asked = all.findLastIndex((node) => node.dataset.side === 'out' && node.textContent.includes('STATUS after the question'));
  return asked >= 0 && all.slice(asked + 1).some((node) => node.dataset.side === 'in' && node.textContent.includes('open:')) && !document.querySelector('.log .typing'); })()`;
await until(answeredAfterQuestion, async () => `no reply after the question: ${await evaluate("JSON.stringify({ typing: !!document.querySelector('.log .typing'), last: [...document.querySelectorAll('.log .bubble')].slice(-4).map((node) => node.dataset.side + ': ' + node.textContent.slice(0, 80)) })")}`, 900);
// ^ The manager answers after the events of the steps before; the label says what the page held when it did not.
if ((await overviewAsks())?.length !== 0) await fail("the overview still says the manager asks");
if ((await askRow())?.asks) await fail("the asking reply's row still asks after the owner wrote");
await entered();
await shot("asks-you-answered", ".composer-send");
await go("#/");
const askingLeft = await askingNow();
// ^ ui's question is answered; plans' older questions (test-web-client.py) are not, so only plans may still ask.
if (askingLeft.split(",").includes(String(project))) await fail(`ui still asks after the owner wrote: ${askingLeft}`);
await until(`!!document.querySelector('.home-rows > .row:has(.home-row)') && ${homeAskRows} === ${JSON.stringify(askingLeft)}`, "Asks you stayed on the Home row after the owner wrote", 100);
await go(askingChat);
await until(`!!${asking}`, "the chat did not come back after Home", 100);
await openReservoir();
await evaluate(`window.answerLine = ${statusLines}.find((node) => /#1 got an answer/.test(node.textContent))`);
let moved = await clearRow("Approve land #3", "Approve");
if (await evaluate("[...document.querySelectorAll('.notice')].some((node) => /Approved land #3/.test(node.textContent))")) await fail("a notice repeats the status line of Approve");
await until(`!${rowOf("Approve land #3")} && !${rowOf("#3")}`, "the reservoir kept the approved landing", 300);
// ^ The approval and the landing are muted lines.
await until(`${statusLines}.some((node) => /Approved land #3/.test(node.textContent))`, "the approval left no muted line", 300);
await until(statusSays(3, "landed"), "the landing of #3 left no muted line", 300);
// ^ The rows carry the short form the host wrote with each event, and its task: the page reads no event text.
{
  const lines = (await chatRows()).filter((row) => row.kind === "line");
  const landed = lines.findLast((row) => row.task === 3);
  const approved = lines.findLast((row) => row.text === "Approved land #3");
  if (landed?.text !== "#3 done" || !approved || approved.task != null) await fail(`the event rows of #3 are ${JSON.stringify({ landed, approved })}`);
}
await landInThread(chat, 1);
// ^ A bubble that arrives with the landing sticks the chat to its end one frame later: on a
// loaded machine that frame comes late, so the check waits for it. A chat the action moved
// stays moved and shows the jump button.
await until(`(${atEnd}) && !document.querySelector('.jump')`, "acting in the reservoir moved the chat", 30);
if (await count(".need-card, .tray")) await fail("an action brought back a card or the tray");
if (!(await evaluate("window.answerLine.isConnected"))) await fail("a status line was made again when newer resolutions arrived");
await shot("reservoir-acted", ".composer-send");
await closeReservoir();

phase("Routines: the third pill and its list over the composer (doc");
// --- Routines: the third pill and its list over the composer (docs/web-client-tasks.md "Routines"). The fixture has
// `nightly` (on, succeeded, printed nothing, so no message), `weekly` (off, found something: it exits 1, a findings code,
// and its end is a message in the chat) and `idle` (on, never run). The pill counts the enabled ones, tints for a failed
// (danger) or found-something (attention) last run, and its rows have the shared list row with Turn on or off and Run now.
{
  const served = (id) => evaluate(`fetch('api/tasks/${id}/routines').then(async (r) => ({ status: r.status, body: await r.json().catch(() => null) }))`);
  const post = (path) => evaluate(`fetch(${JSON.stringify(path)}, { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' }).then((r) => r.status)`);
  const unknown = await served(999999);
  if (unknown.status !== 404) await fail(`the routines of a project outside the grant answered ${unknown.status}`);
  const acted = await post("api/tasks/999999/routines/nightly/run");
  if (acted !== 404) await fail(`an action on the routines of a project outside the grant answered ${acted}`);
  const refused = await post(`api/tasks/${project}/routines/nightly/explode`);
  if (refused !== 400) await fail(`an unknown routine action answered ${refused}`);
  // ^ The end of weekly's run comes as an events message once the manager has flushed it: the row has its id.
  let answer;
  for (let attempt = 0; attempt < 600; attempt++) {
    answer = await served(project);
    if (answer.body?.routines?.find((row) => row.name === "weekly")?.last?.message != null) break;
    await pause(100);
  }
  const byName = Object.fromEntries((answer.body?.routines ?? []).map((row) => [row.name, row]));
  if (answer.status !== 200 || !byName.nightly || !byName.weekly || !byName.idle || byName.nightly.enabled !== true || byName.weekly.enabled !== false
    || byName.nightly.trigger !== "0 6 * * *" || byName.weekly.trigger !== "0 6 * * 1" || byName.weekly.last?.exit !== 1
    || byName.nightly.post !== true || byName.weekly.post !== false
    || byName.weekly.last?.status !== "findings" || byName.weekly.findings_exit?.join() !== "1" || byName.nightly.findings_exit
    || byName.nightly.last?.status !== "succeeded" || !(byName.nightly.last.finished_unix_ms > 0) || !(byName.nightly.next_run_unix_ms > Date.now())
    || byName.nightly.command.join(" ") !== "/bin/sh -c exit 0" || !Number.isInteger(byName.weekly.last.message)
    || byName.nightly.last.message !== null || byName.idle.last !== null) await fail(`the routines route answered ${JSON.stringify(answer)}`);
  const message = byName.weekly.last.message;
  await go(chat);
  await until("!!document.querySelector('.pill[data-kind=routines]')", "the project with routines has no Routines pill", 100);
  // ^ The tone of a row without a task is on the icon before its title (`.row-icon`), where a dot was.
  const rowsOf = () => evaluate(`[...document.querySelectorAll('.reservoir .need')].map((row) => ({ name: row.querySelector('.row-label').textContent,
    context: [...row.querySelectorAll('.row-context')].map((node) => node.textContent), main: row.querySelector('.row-main').tagName, mark: row.querySelector('.row-icon')?.dataset.tone ?? null,
    actions: [...row.querySelectorAll('.need-action')].map((node) => node.title) }))`);
  const pill = () => evaluate(`(() => { const node = document.querySelector('.pill[data-kind=routines]'); return node && { label: node.getAttribute('aria-label'), count: node.querySelector('.pill-count').textContent.trim(), tone: node.dataset.tone ?? null, icon: !!node.querySelector('svg.icon') }; })()`);
  // ^ The list is read as the answer to a fetch of the page: a run's state is set in the answer (the scheduler has no failed run to stage).
  await evaluate(`(() => { window.realFetch ??= window.fetch; window.tweak = null;
    window.fetch = async (input, init) => { const response = await window.realFetch(input, init);
      if (!window.tweak || (init?.method ?? 'GET') !== 'GET' || !/\\/routines$/.test(String(input?.url ?? input))) return response;
      const body = await response.clone().json(); window.tweak(body); return new Response(JSON.stringify(body), { status: response.status, headers: response.headers }); }; })()`);
  const again = async () => { await go("#/"); await go(chat); await until("!!document.querySelector('.pill[data-kind=routines]')", "the Routines pill did not come back"); };
  try {
    let look = await pill();
    if (look.label !== "2 routines" || look.count !== "2" || look.tone || !look.icon) await fail(`the Routines pill with nightly and idle on is ${JSON.stringify(look)}`);
    // ^ Home shows the same icons, counts and tones beside the project's name (docs/web-client-tasks.md "Home").
    const trayOf = (selector, count) => `[...document.querySelectorAll('${selector}')].map((node) => [node.dataset.kind, node.querySelector('${count}').textContent.trim(), node.getAttribute('aria-label'), node.dataset.tone ?? '', node.querySelector('svg.icon path').getAttribute('d')].join('|')).join()`;
    // ^ The Threads pill is a chat page's alone (trays.js): Home has no thread counts.
    const pills = (await evaluate(trayOf(".pill", ".pill-count"))).split(",").filter((pill) => !pill.startsWith("threads|")).join(",");
    await go("#/");
    const homeTrays = `.home-rows > .row[data-key="${project}"] .tray`;
    await until(`document.querySelectorAll('${homeTrays}').length === 3`, "Home shows no three trays on the project's row", 50);
    const trays = await evaluate(trayOf(homeTrays, ".tray-count"));
    if (trays !== pills || pills.split(",").length !== 3) await fail(`Home's trays are ${trays}, the pills ${pills}`);
    const lines = await evaluate(`(() => { const row = document.querySelector('.home-rows > .row[data-key="${project}"] .row-link'), head = row.querySelector('.row-head'), main = row.querySelector('.row-main');
      return { children: [...main.children].map((node) => node.className), time: !!head.querySelector('.time') }; })()`);
    if (lines.children.join() !== "row-head,row-context" || !lines.time) await fail(`the project's row is not two lines: ${JSON.stringify(lines)}`);
    const projectRow = `document.querySelector('.home-rows > .row[data-key="${project}"] .row-link')`;
    for (const longName of [false, true]) {
      const look = await homeHead(projectRow, longName);
      if (!look.trays || !look.time) await fail(`the project's row lacks its icons or its time${longName ? " under a long name" : ""}: ${JSON.stringify(look)}`);
      if (longName) await shot("home-long-name");
    }
    await go("#/");
    await again();
    // The list: the shared row; run now and on/off in the row's actions.
    await openReservoir("routines");
    const rows = await rowsOf();
    const by = Object.fromEntries(rows.map((row) => [row.name, row]));
    if (rows.length !== 3 || by.nightly?.context[0] !== "daily 06:00 · On" || !/^succeeded( now|\b.* ago)$/.test(by.nightly.context[1])
      || by.weekly?.context[0] !== "Mondays 06:00, no chat post · Off" || !/^found something \(exit 1\)( now|.* ago)$/.test(by.weekly.context[1])
      || by.idle?.context.join("|") !== "daily 07:00 · On|never run"
      || by.nightly.main !== "SPAN" || by.idle.main !== "SPAN" || by.weekly.main !== "BUTTON"
      || by.nightly.actions.join() !== "Turn off,Run now" || by.weekly.actions.join() !== "Turn on,Run now" || by.idle.actions.join() !== "Turn off,Run now"
      || by.weekly.mark !== null || by.nightly.mark !== "accent" || by.idle.mark !== "accent") await fail(`the routine rows are ${JSON.stringify(rows)}`);
    for (const size of [[375, 812, 2], [1280, 800, 1]]) {
      await resize(size);
      await openReservoir("routines");
      await shot(`routines-list-${size[0]}`, ".composer-send");
    }
    await resize([390, 844, 2]);
    // A tap on the routine with a message takes the chat to it, marked; the routine without one is not a button.
    await openReservoir("routines");
    const shown = `(() => { const node = document.querySelector('[data-id="${message}"]'), log = document.querySelector('.log').getBoundingClientRect(); if (!node) return null;
      const box = node.getBoundingClientRect(); return { found: node.hasAttribute('data-found'), inside: box.top >= log.top - 1 && box.bottom <= log.bottom + 1, text: node.textContent }; })()`;
    for (const size of [[390, 844, 2], [375, 812, 2], [1280, 800, 1]]) {
      await resize(size);
      await openReservoir("routines");
      await evaluate("document.querySelector('.log').scrollTop = 0");
      await click(`.reservoir .need[data-key="routine-weekly"] .row-open`);
      await until(`${shown}?.found === true`, `a tap on a routine with a message did not take the chat to its message at ${size[0]} px`);
      const there = await evaluate(shown);
      if (!there.inside || !/^routine weekly found something \(exit 1\)/.test(there.text) || !(await count(".reservoir"))) await fail(`the message of the routine's last run is ${JSON.stringify(there)}`);
      await shot(`routines-message-${size[0]}`, ".composer-send");
    }
    await resize([390, 844, 2]);
    // A tap on the routine with no message does nothing.
    await pause(2200);
    await openReservoir("routines");
    await click(`.reservoir .need[data-key="routine-nightly"] .row-main`);
    await pause(300);
    if (await count("[data-found]")) await fail("a tap on a routine with no message marked something");
    await shot("routines-no-message", ".composer-send");

    // Turn on, then off: weekly (found something) joins the pill, tinted attention, and the answer is the new list.
    const action = (name, title) => `.reservoir .need[data-key="routine-${name}"] .need-action[title="${title}"]`;
    await click(action("weekly", "Turn on"));
    await until("document.querySelector('.pill[data-kind=routines]')?.getAttribute('aria-label') === '3 routines, 1 found something' && document.querySelector('.pill[data-kind=routines]').dataset.tone === 'attention'", "Turn on did not count weekly in the pill with the attention tone");
    if ((await rowsOf()).find((row) => row.name === "weekly").actions.join() !== "Turn off,Run now") await fail("the row of a routine turned on still offers Turn on");
    await shot("routines-found-pill", ".composer-send");
    await click(action("weekly", "Turn off"));
    await until("document.querySelector('.pill[data-kind=routines]')?.getAttribute('aria-label') === '2 routines'", "Turn off did not take weekly out of the pill");
    // Run now: nightly runs (it exits 0 and prints nothing); its last run reads "succeeded now".
    await click(action("nightly", "Run now"));
    await until("/^succeeded now$/.test([...document.querySelectorAll('.reservoir .need[data-key=\"routine-nightly\"] .row-context')].at(-1)?.textContent ?? '')", "Run now did not show nightly's new run", 300);
    await closeReservoir();

    // A failed last run marks the pill with the danger tone. The pill reads the server's `counts`, so the tweak sets them with the row.
    await evaluate("window.tweak = (body) => { const row = body.routines.find((each) => each.name === 'nightly'); row.last = { ...row.last, status: 'failed', exit: 3 }; body.counts = { ...body.counts, failed: 1 }; }");
    await again();
    // ^ The pill first shows the overview's counts; the list's (the tweaked answer) follows.
    await until("document.querySelector('.pill[data-kind=routines]')?.dataset.tone === 'danger'", "the Routines pill did not take the failed tone", 100);
    look = await pill();
    if (look.label !== "2 routines, 1 failed" || look.tone !== "danger") await fail(`the Routines pill with a failed last run is ${JSON.stringify(look)}`);
    await shot("routines-failed-pill", ".composer-send");
    await openReservoir("routines");
    const failed = (await rowsOf()).find((row) => row.name === "nightly");
    if (failed.mark !== "danger" || !/^failed \(exit 3\)/.test(failed.context[1])) await fail(`the row of a failed last run is ${JSON.stringify(failed)}`);
    await shot("routines-failed-list", ".composer-send");
    await closeReservoir();
    await evaluate("window.tweak = null");

    // A device that cannot act sees the rows with no action.
    await again();
    const capabilitiesNow = await inStore("return [...state.site.capabilities]");
    await withCapabilities(capabilitiesNow.filter((name) => name !== "task_act"));
    await until("!document.querySelector('.composer-field') && !!document.querySelector('.pill-bar .pill[data-kind=routines]')", "a device without task_act lost the Routines pill");
    await openReservoir("routines");
    if ((await rowsOf()).some((row) => row.actions.length)) await fail(`a device without task_act has routine actions: ${JSON.stringify(await rowsOf())}`);
    await click(".pill[aria-pressed=true]");
    await withCapabilities(capabilitiesNow);
    await until("!!document.querySelector('.composer-row .pill[data-kind=routines]')", "the Routines pill did not go back into the composer row");
    // The phone composer shows its three pills, down to 320 px.
    for (const width of [375, 320]) {
      await resize([width, 740, 2]);
      await until("!!document.querySelector('.composer-row .pill[data-kind=routines]')", `the pills are missing at ${width} px`);
      if ((await count(".composer-row .pill:not([data-kind=threads])")) !== 3) await fail(`the composer row at ${width} px does not hold three pills`);
      await shot(`pills-three-${width}`, ".composer-send");
    }
    await resize([390, 844, 2]);
  } finally {
    await evaluate("window.tweak = null");
    for (const [name, on] of [["nightly", true], ["idle", true], ["weekly", false]]) {
      const row = (await served(project)).body.routines.find((each) => each.name === name);
      if (row && row.enabled !== on) await post(`api/tasks/${project}/routines/${name}/${on ? "enable" : "disable"}`);
    }
  }
}

phase("The Overview button in the chat header (icon only), and Sett");
// --- The Overview button in the chat header (icon only), and Settings' "Header: top | bottom" (docs/web-client.md "Header position").
{
  try {
    await go(chat);
    await until(`location.hash === '${chat}' && !!document.querySelector('.manager .bar-tools .more-button')`, "the chat header has no ⋯");
    // Overview: one tap on its icon (wide) or its item of ⋯ (phone) opens the project overview.
    await tool("Overview");
    await until(`location.hash === '${chat}/page' && !!document.querySelector('dialog.task-sheet[open] .project-overview h1')`, "a tap on the Overview button did not open the overview");
    await closeSheet("the overview sheet", chat);
  } finally {
  }

  // The header at the bottom: the choice survives a reload, and the screens still have their bar.
  await go("#/settings/ui");
  await until("!!document.querySelector('input[name=bar]')", "Settings has no header setting");
  if (await evaluate("document.querySelector('input[name=bar]:checked').value") !== "top") await fail("the header setting does not default to top");
  await click("input[name=bar][value=bottom]");
  await until("document.documentElement.dataset.bar === 'bottom'", "the header setting did not take effect");
  const reload = async (ready) => { await send("Page.reload"); await until(ready, "the page did not come back after a reload"); };
  await reload("document.documentElement.dataset.bar === 'bottom' && !!document.querySelector('input[name=bar]')");
  if (await evaluate("document.querySelector('input[name=bar]:checked').value") !== "bottom") await fail("the header setting did not survive a reload");
  for (const wide of [false, true]) {
    await resize(wide ? [1280, 800, 1] : [390, 844, 2]);
    await go(chat);
    await until(`!!document.querySelector('.manager .chat > .bar') && !!document.querySelector('.composer')`, "the chat has no bottom bar");
    await click(".more-button");
    const opens = await evaluate("(() => { const menu = document.querySelector('.more-menu').getBoundingClientRect(); return menu.top >= 0 && menu.bottom <= innerHeight; })()");
    if (!opens) await fail("the ⋯ menu does not open inside the screen from the bottom bar");
    await click(".more-button");
    await shot(wide ? "header-bottom-wide" : "header-bottom");
    if (!wide) {
      // ^ The keyboard up (as iOS: only the visual viewport shrinks): the composer stays above the keyboard's top edge; `end` counts the card's foot gap.
      await typeInto(".composer-field", "");
      await keyboard(420);
      await pause(300);
      const up = await evaluate(`(() => { const box = (selector) => document.querySelector(selector).getBoundingClientRect();
        return { end: Math.round(box('.composer').bottom + parseFloat(getComputedStyle(document.querySelector('.composer')).marginBottom)),
          visible: Math.round(visualViewport.offsetTop + visualViewport.height), keyboard: document.body.hasAttribute('data-keyboard') }; })()`);
      if (!up.keyboard || Math.abs(up.end - up.visible) > 1) await fail(`the composer is not above the keyboard: ${JSON.stringify(up)}`);
      await shot("header-bottom-keyboard", ".composer-send");
      await evaluate("document.activeElement.blur()");
      await keyboard(null);
      await pause(400);
    }
    await go("#/p/" + project + "/files");
    await until("!!document.querySelector('.page.files > .bar')", "Files did not open");
    await go(chat);
    await until("!!document.querySelector('.manager .chat > .bar')", "the chat did not return");
    await go(`#/p/${project}/usage`);
    await until("!!document.querySelector('dialog.task-sheet[open] .task-page > .bar')", "Usage did not open");
    await closeSheet("the usage sheet", chat);
  }
  await resize([390, 844, 2]);
  await go("#/settings/ui");
  await until("!!document.querySelector('input[name=bar]')", "Settings did not return");
  await click("input[name=bar][value=top]");
  await until("!document.documentElement.dataset.bar", "the header setting did not go back to top");
  await go(chat);
  await until("!!document.querySelector('.manager > .bar') && !!document.querySelector('.log .bubble')", "the chat's bar is not back on top");
}

phase("A turn of the manager: two messages group on the right; whil");
// --- A turn of the manager: two messages group on the right; while it runs a typing bubble
// ends the chat and the header says "typing"; the reply edits the page (with a link to it),
// has short chips (the same task twice as two plain chips) and a table that scrolls inside it.
// ^ #1's landing (Land above) ends when its checks pass. Its event must reach the chat before the
// two sends, else it goes between them and they do not group.
await until(`${statusSays(1, "landed")} && !document.querySelector('.log .typing')`, "the landing of #1 left no muted line", 300);
await comeBack();
await typeInto(".composer-field", "SLOW TABLE");
await click(".composer-send");
await until("!document.querySelector('.since')", "the since line stayed after the owner sent a message");
// ^ A send in flight ignores another tap: the field clears when the server has the message.
await until("document.querySelector('.composer-field').value === ''", "the first message was not sent");
await typeInto(".composer-field", "PAGE Goal Ship the chat");
await click(".composer-send");
await until("document.querySelector('.composer-field').value === ''", "the second message was not sent");
await until("!!document.querySelector('.log .typing') && document.querySelector('.manager .bar-state')?.textContent === 'typing'", "no typing bubble while the manager's turn runs", 30);
const typing = await evaluate("({ author: document.querySelector('.log .typing').closest('.bubble').querySelector('.bubble-author').textContent, said: document.querySelector('.log .typing .visually-hidden').textContent })");
if (typing.author !== "Atlas" || typing.said !== "Atlas is typing") await fail(`the typing bubble reads ${JSON.stringify(typing)}`);
if (await evaluate("document.querySelector('.log .bubble:last-child .typing') === null")) await fail("the typing bubble is not the last message");
await shot("typing", ".composer-send");
const sentPair = (await bubbles()).filter((bubble) => bubble.side === "out").slice(-2);
if (sentPair.length !== 2 || sentPair[0].last || sentPair[1].first || !sentPair[1].last) await fail(`two owner messages did not group: ${JSON.stringify(sentPair)}`);
await until("[...document.querySelectorAll('.log .bubble[data-side=in]')].some((node) => !!node.querySelector('.table-wrap'))", "the reply with a table did not arrive", 60);
const tableReply = "[...document.querySelectorAll('.log .bubble[data-side=in]')].find((node) => !!node.querySelector('.table-wrap'))";
const replyChips = await evaluate(`[...${tableReply}.querySelectorAll('.task-chip')].map((chip) => chip.textContent.trim())`);
if (replyChips.filter((chip) => chip === "#4").length !== 2 || replyChips.some((chip) => !/^#\d+$/.test(chip))) await fail(`the reply's chips read ${JSON.stringify(replyChips)}`);
await until("!document.querySelector('.log .typing')", "the typing bubble stayed after the reply", 30);
if (await evaluate("document.querySelector('.manager .bar-state')?.textContent ?? ''")) await fail("the header still names the manager after its turn");
await shot("project-reply", ".composer-send");
// The second message's reply links "project overview"; the overview has the manager's edit.
await until("document.querySelectorAll('.log .page-link').length > 0", "the reply about the page has no link", 60);
await evaluate("[...document.querySelectorAll('.log .page-link')].at(-1).click()");
await until("/Ship the chat/.test(document.querySelector('.project-overview')?.textContent ?? '')", "the page does not show the manager's edit", 30);
await closeSheet("the page");

phase("A new conversation (BIG passes the manager's rotateTokens) s");
// --- A new conversation (BIG passes the manager's rotateTokens) shows once: it has no id, so
// the reads after it return it again until the next message.
const newConversations = "[...document.querySelectorAll('.log .note')].filter((node) => node.textContent.startsWith('New conversation')).length";
const shownBefore = await evaluate(newConversations);
await typeInto(".composer-field", "BIG");
await click(".composer-send");
await until(`${newConversations} > ${shownBefore}`, "the new conversation after BIG does not show", 60);
await typeInto(".composer-field", "STATUS after the rotation");
await click(".composer-send");
await until("[...document.querySelectorAll('.log .bubble[data-side=out]')].some((node) => node.textContent.includes('STATUS after the rotation')) && !document.querySelector('.log .typing')", "the message after the rotation got no answer", 60);
await pause(1500);
if (await evaluate(newConversations) !== shownBefore + 1) await fail(`the new conversation shows ${(await evaluate(newConversations)) - shownBefore} times`);

phase("A turn that ends while the page is offline, or hidden and of");
// --- A turn that ends while the page is offline, or hidden and offline as iOS keeps a PWA in
// the background: the stream misses the reply and the end of the turn. Back online and
// visible, the page reads the chat again, so the typing dots go and the reply shows without
// a reload (docs/web-client.md "Event stream"). ^ Not Page.setWebLifecycleState: a page
// frozen and made active again in headless Chrome no longer renders, so no scroll event fires.
const network = (offline) => send("Network.emulateNetworkConditions", { offline, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
const visibility = (state) => evaluate(`Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => '${state}' });
  document.dispatchEvent(new Event('visibilitychange'))`);
const replies = "document.querySelectorAll('.log .bubble[data-side=in]').length";
const offlineFrom = problems.length;
for (const away of ["offline", "hidden"]) {
  const before = await evaluate(replies);
  await typeInto(".composer-field", `SLOW STATUS while ${away}`);
  await click(".composer-send");
  await until("!!document.querySelector('.log .typing') && !!document.querySelector('.manager .bar-state .typing-dot')", `no typing dots before the page went ${away}`, 30);
  if (away === "hidden") await visibility("hidden");
  await network(true);
  // ^ The fake manager's SLOW turn takes about 3 s.
  await pause(7000);
  await network(false);
  if (away === "hidden") await visibility("visible");
  await until(`!document.querySelector('.log .typing') && !document.querySelector('.manager .bar-state') && ${replies} > ${before}`,
    `the typing dots stayed or the reply did not show after the page was ${away}`, 50);
}
await evaluate("delete document.visibilityState");
// ^ The network between the page and the server goes silent without an error, as a phone's
// does after a network change or a sleep (`Relay` in test-web-client.py): the stream looks
// open and says nothing. A page back from the background opens its stream again at once; a
// visible page opens it again when its pings stop. A chat read that never answers gives up,
// so the next one runs (docs/web-client.md "Event stream").
const relay = async (word) => {
  fs.writeFileSync(relayFile, word);
  for (let waited = 0; !fs.existsSync(`${relayFile}.done`); waited += 100) {
    if (waited > 10_000) await fail(`the relay did not take ${word}`);
    await pause(100);
  }
  fs.unlinkSync(`${relayFile}.done`);
};
for (const [away, within] of [["silent and back", 8], ["silent", 40], ["a read that never answers", 40]]) {
  const before = await evaluate(replies);
  await typeInto(".composer-field", `SLOW STATUS while ${away}`);
  await click(".composer-send");
  await until("!!document.querySelector('.log .typing')", `no typing dots before ${away}`, 30);
  await relay(away === "a read that never answers" ? "chat" : "events");
  if (away === "a read that never answers") {
    // ^ The next chat read (the event of the reply) hangs; a message during it reads again.
    await pause(5000);
    await typeInto(".composer-field", `STATUS after ${away}`);
    await click(".composer-send");
  }
  if (away === "silent and back") { await visibility("hidden"); await visibility("visible"); }
  const sent = Date.now();
  await until(`!document.querySelector('.log .typing') && ${replies} > ${before}`, `the typing dots stayed or the reply did not show: ${away}`, (within + 10) * 10);
  if ((Date.now() - sent) / 1000 > within) await fail(`the reply took ${Math.round((Date.now() - sent) / 1000)} s to show: ${away}`);
}
await evaluate("delete document.visibilityState");
// ^ The stream opens again (its "Connection lost" notice goes) and reads once more.
await until("!document.querySelector('.notice[data-offline]')", "the stream did not open again after the page was offline", 150);
// ^ The reads the page tried while offline failed, as they should.
problems.splice(offlineFrom, problems.length - offlineFrom, ...problems.slice(offlineFrom).filter((problem) => !/ERR_INTERNET_DISCONNECTED/.test(problem)));

phase("The typing bubble shows its three dots");
// --- The typing bubble shows its three dots (docs/web-client-tasks.md "Project screen").
const beforeLong = await evaluate(replies);
await typeInto(".composer-field", "LONG STATUS");
await click(".composer-send");
await until("!!document.querySelector('.log .typing')", "no typing bubble for a long turn", 50);
for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
  await resize([width, height, scale]);
  await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
  await pause(400);
  const dots = await count(".log .typing .typing-dot");
  if (dots !== 3) await fail(`the typing bubble has ${dots} dots at ${width} px`);
  // ^ In both schemes: the top row shows the dots beside the lead's name while the bubble shows them too.
  for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`typing-bubble-${width}-${scheme}`, ".composer-send"); }
  await inScheme("dark");
}
await resize([390, 844, 2]);
// The dots loop after a step back in history and after a return from the back-forward cache,
// also when the engine left them standing as WebKit can after an iOS swipe back: each
// animation runs and the dot moves (docs/web-client.md "Motion").
const dotRuns = (selector) => evaluate(`new Promise((done) => { const dot = document.querySelector(${JSON.stringify(selector)});
  if (!dot) { done({ found: false }); return; }
  const states = dot.getAnimations().map((animation) => animation.playState), tops = [];
  const timer = setInterval(() => { tops.push(dot.getBoundingClientRect().top);
    if (tops.length === 15) { clearInterval(timer); done({ found: true, states, moved: Math.max(...tops) - Math.min(...tops) }); } }, 100); })`);
const stand = () => evaluate("document.getAnimations().forEach((animation) => animation.pause())");
const runs = async (where, selector) => {
  const seen = await dotRuns(selector);
  if (!seen.found || !seen.states.length || seen.states.some((state) => state !== "running") || seen.moved < 0.5) await fail(`the typing dots stand still ${where}: ${JSON.stringify(seen)}`);
};
await go(page(2));
await until("!!document.querySelector('dialog.task-sheet[open]')", "the task sheet did not open over the long turn");
await stand();
await evaluate("history.back()");
await until(`location.hash === '${chat}' && !document.querySelector('dialog.task-sheet')`, "history.back() did not close the sheet");
await runs("after history.back()", ".log .typing .typing-dot");
await stand();
await evaluate("dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }))");
await runs("after a pageshow from the back-forward cache", ".log .typing .typing-dot");
// ^ The reply is a row of its own after the dots go: the next check reads the chat once it is in (it follows the end).
await until(`!document.querySelector('.log .typing') && ${replies} > ${beforeLong}`, "the long turn did not end with its reply", 400);
// ^ A reply in a thread is counted with its bar: wait until the chat stops growing, so the sheet check below sees only what the sheet does.
for (let last = -1, same = 0; same < 4;) { const height = await evaluate("document.querySelector('.log').scrollHeight"); same = height === last ? same + 1 : 0; last = height; await pause(150); }

phase("The task sheet: a chip or a reservoir row opens it over the ");
// --- The task sheet: a chip or a reservoir row opens it over the chat, and the chat does not
// scroll; Escape, Back and a swipe down close it, the composer keeps its draft and gets the
// focus back.
const logTop = () => evaluate("document.querySelector('.log').scrollTop");
await evaluate("document.querySelector('.log').scrollTop = 40");
await pause(200);
const top0 = await logTop();
await openReservoir();
await evaluate(`${rowOf("#2")}.querySelector('.row-open').click()`);
await until(`location.hash === '${chat}/task/2' && !!document.querySelector('dialog.task-sheet[open] .story')`, "a reservoir row did not open the task sheet");
// ^ The sheet's agent: the detail's `agent` field and its words beside the health.
const sheetAgent = await evaluate(`fetch('api/tasks/${project}/t/2').then((r) => r.json()).then((view) => view.agent)`);
if (!sheetAgent?.model || "fallback" in sheetAgent) await fail(`the task detail's agent is ${JSON.stringify(sheetAgent)}`);
if (!sheetAgent.effort || (await text(".task-sheet .progress-model"))[0] !== `${sheetAgent.model} ${sheetAgent.effort}`) await fail("the open sheet does not show the model and effort");
// ^ The task's usage line (docs/web-client-tasks.md "Task sheet").
const usageLine = (await text(".task-sheet .task-usage"))[0] ?? "";
if (!/^Usage: \$\d+\.\d\d · in \d+k? · cache \S+ read \/ \S+ write · out \S+ · \d+ turns?$/.test(usageLine)) await fail(`the task's usage line reads ${usageLine}`);
if (await logTop() !== top0) await fail(`a row moved the chat from ${top0} to ${await logTop()}`);
await closeSheet("the sheet a row opened", chat);
await closeReservoir();
if (await logTop() !== top0) await fail(`closing the sheet moved the chat from ${top0} to ${await logTop()}`);
await evaluate("[...document.querySelectorAll('.log .task-chip')].find((chip) => chip.textContent.trim() === '#2').click()");
await until(`location.hash === '${chat}/task/2' && !!document.querySelector('dialog.task-sheet[open] .story')`, "a chip did not open the task sheet");
if (await logTop() !== top0) await fail(`a chip moved the chat from ${top0} to ${await logTop()}`);
await closeSheet("the sheet a chip opened");
await click(".jump");
await until(atEnd, "Jump to latest did not return to the end");
await typeInto(".composer-field", "a draft that stays");
await evaluate("[...document.querySelectorAll('.log .task-chip')].find((chip) => chip.textContent.trim() === '#2').click()");
await until(`location.hash === '${chat}/task/2' && !!document.querySelector('dialog.task-sheet[open] .story')`, "a chip did not open the task sheet");
await until("document.querySelector('dialog.task-sheet')?.getAnimations().length === 0", "the sheet kept moving");
await closeSheet("the sheet", chat);
const kept = await evaluate("({ value: document.querySelector('.composer-field').value, focused: document.activeElement === document.querySelector('.composer-field') })");
if (kept.value !== "a draft that stays" || !kept.focused) await fail(`after the sheet the composer has ${JSON.stringify(kept)}`);
await go(page(2));
await until("!!document.querySelector('dialog.task-sheet[open] .story')", "the sheet did not open again");
await evaluate("document.querySelector('.task-sheet .bar .icon-button').click()");
await until(`location.hash === ${JSON.stringify(chat)} && !document.querySelector('dialog.task-sheet')`, "Back did not close the sheet");
await go(page(2));
await until("!!document.querySelector('dialog.task-sheet[open] .story')", "the sheet did not open a third time");
await until("document.querySelector('dialog.task-sheet')?.getAnimations().length === 0", "the sheet kept moving");
const grip = await evaluate("(() => { const r = document.querySelector('.task-sheet-top').getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) }; })()");
await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: grip.x, y: grip.y }] });
for (let step = 1; step <= 6; step++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: grip.x, y: grip.y + step * 30 }] });
await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
await until(`location.hash === ${JSON.stringify(chat)} && !document.querySelector('dialog.task-sheet')`, "a swipe down did not close the sheet");
if (await evaluate("document.querySelector('.composer-field').value") !== "a draft that stays") await fail("the swipe lost the draft");
await typeInto(".composer-field", "");

phase("The # picker: every task, filtered by number or words, a pic");
// --- The `#` picker: every task, filtered by number or words, a pick inserts `#n `.
const taskCount = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((view) => view.tasks.length)`);
await typeInto(".composer-field", "land #");
await until(`document.querySelectorAll('.slash-option').length === ${taskCount}`, "the # picker did not list the tasks");
// ^ Words of one title: only #6 keeps a worker busy.
await typeInto(".composer-field", "land #busy");
await until("document.querySelectorAll('.slash-option').length === 1", "the picker does not filter by words");
await key("Enter", 13);
await until("document.querySelector('.composer-field').value === 'land #6 '", "Enter did not insert the task");
if (await count(".slash")) await fail("the picker stayed open after a pick");
await typeInto(".composer-field", "#qqq");
await until("(document.querySelector('.slash-note')?.textContent ?? '') === 'No task matches that.'", "no note for a picker without matches");
await key("Escape", 27);
await until("!document.querySelector('.slash')", "Escape did not close the picker");
// Each task option is two lines. Tasks done more than a day ago fold away until the text names
// them; #7 and #8 landed, so the store backdates them in the page.
await typeInto(".composer-field", "#");
await until(`document.querySelectorAll('.slash-option').length === ${taskCount}`, "the picker did not reopen for its rows");
await twoLineList("mentions-tasks");
const fresh = await inStore(`return JSON.parse(JSON.stringify(state.tasks[${project}]))`);
await inStore(`const ov = state.tasks[${project}];
  update({ tasks: { ...state.tasks, [${project}]: { ...ov, tasks: ov.tasks.map((task) => task.stage === 'done' ? { ...task, updated_unix_ms: Date.now() - 2 * 86400000 } : task) } } })`);
const doneCount = fresh.tasks.filter((task) => task.stage === "done").length;
await typeInto(".composer-field", "#");
await until(`document.querySelectorAll('.slash-option').length === ${taskCount - doneCount}`, "the picker did not fold the old done tasks");
const foldNote = await text(".slash-note");
if (!doneCount || foldNote.join() !== `${doneCount} done more than a day ago: type a number or a word to find them.`) await fail(`the fold note reads ${JSON.stringify(foldNote)} for ${doneCount} done tasks`);
await typeInto(".composer-field", "#7");
await until("[...document.querySelectorAll('.slash-option .slash-key')].some((node) => node.textContent === '#7')", "a folded task is not found by its number");
await inStore(`update({ tasks: { ...state.tasks, [${project}]: ${JSON.stringify(fresh)} } })`);
await typeInto(".composer-field", "#");
await until(`document.querySelectorAll('.slash-option').length === ${taskCount}`, "the picker did not reopen");
// With the keyboard up: the composer stays above the keyboard, the reservoir steps aside.
await keyboard(420);
await pause(300);
const fit = await evaluate(`(() => { const box = (selector) => document.querySelector(selector).getBoundingClientRect();
  return { composer: Math.round(box('.composer').bottom + parseFloat(getComputedStyle(document.querySelector('.composer')).marginBottom)), visible: Math.round(visualViewport.offsetTop + visualViewport.height),
    reservoir: document.querySelector('.reservoir')?.getBoundingClientRect().height ?? 0 }; })()`);
if (Math.abs(fit.composer - fit.visible) > 1 || fit.reservoir) await fail(`the composer is not above the keyboard with the picker open: ${JSON.stringify(fit)}`);
await shot("picker-keyboard", ".composer-send");
await typeInto(".composer-field", "");
await shot("project-keyboard", ".composer-send");
await evaluate("document.activeElement.blur()");
await keyboard(null);
await resize([390, 420, 2]);
await shot("project-short", ".composer-send");
await resize([390, 844, 2]);

phase("Following the end (docs/web-client-chat.md Following the end");
// --- Following the end (docs/web-client-chat.md "Following the end"). A reply arrives the way
// another device's message does (not the composer, which goes to the end).
// ^ Each one spends the task-action budget (10 at once, 20 a minute, crates/wsx-web/src/http.rs
// act_budget); the page waits when it is spent (`watchFetch`), so a say or a tap is never refused.
const say = (words, of = project) => evaluate(`fetch('api/tasks/${of}/say', { method: 'POST', headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ text: ${JSON.stringify(words)} }) }).then((response) => response.status)`);
const fromEnd = () => evaluate("(() => { const log = document.querySelector('.log'); return Math.round(log.scrollHeight - log.scrollTop - log.clientHeight); })()");
const drawnDiagrams = "document.querySelectorAll('.log .bubble .diagram img').length";
// The manager answers with a diagram; the bubble shows "Drawing the diagram…" first.
async function diagramReply() {
  const before = await evaluate(drawnDiagrams);
  if (await say("DIAGRAM") !== 200) await fail("the message for a diagram reply was not taken");
  await until(`${drawnDiagrams} > ${before} && !document.querySelector('.log .typing')`, "the reply with a diagram did not arrive", 240);
  await evaluate("Promise.all([...document.querySelectorAll('.log .diagram img')].map((image) => image.decode()))");
  await pause(300);
}
// ^ The button may draw after the first click and a new row moves the end: each try clicks again. A failure names the calling line and the log's numbers: a log short of its end with no button is the app's own 80 px rule, not a button that did nothing.
const toLatest = async (where) => {
  const call = new Error().stack.split("\n")[2]?.trim() ?? "";
  await until(`(document.querySelector('.jump')?.click(), ${atEnd})`, async () => `${where}: Jump to latest did not return to the end (${call}): ${await endState()}`);
};
// Jump to latest from the top of the log, again and again (the chat of 95 rows after "Show earlier" too): each round must reach the end and hold it, with the button gone.
async function jumpRounds(where, rounds = 5) {
  for (let round = 1; round <= rounds; round++) {
    await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = 0; log.dispatchEvent(new Event('scroll')); })()");
    await until("!!document.querySelector('.jump')", async () => `${where}, round ${round}: no Jump to latest at the top of the log: ${await endState()}`);
    if (await count(".log-earlier")) { await click(".log-earlier"); await pause(300); }
    await toLatest(`${where}, round ${round}`);
    await pause(500);
    if (!(await evaluate(atEnd)) || await count(".jump")) await fail(`${where}, round ${round}: the end was not held after Jump to latest: ${await endState()}`);
  }
}
// The probe is the first bubble wholly in view; its distance from the screen's top must not change.
const probe = "document.querySelector('[data-follow-probe]').getBoundingClientRect().top";
const markProbe = `(() => { const top = document.querySelector('.log').getBoundingClientRect().top;
  document.querySelector('[data-follow-probe]')?.removeAttribute('data-follow-probe');
  const bubble = [...document.querySelectorAll('.log > .bubble')].find((node) => node.getBoundingClientRect().top > top + 20);
  bubble.setAttribute('data-follow-probe', ''); return ${probe}; })()`;
// ^ The probe's place in the log box, from layout: the page moves on the keyboard, the text must not.
const probeInLog = "(() => { const log = document.querySelector('.log'); return document.querySelector('[data-follow-probe]').offsetTop - log.scrollTop; })()";
// The newest reply with the last named row, its bottom's distance from the log's visible bottom,
// the log's distance from its end and how far the last row reaches below the composer's top, read
// at each frame. A row that arrives under the reply (an event line) moves it as the end is kept:
// its reading names another last row. The typing bubble has no name.
const tail = `(() => { const log = document.querySelector('.log'); const reply = [...log.querySelectorAll(':scope > .bubble[data-in][data-key]')].at(-1);
  const last = [...log.querySelectorAll(':scope > [data-key]')].at(-1);
  return [(reply?.dataset.key ?? '') + ' ' + last.dataset.key, reply ? log.clientHeight - (reply.offsetTop + reply.offsetHeight - log.scrollTop) : null,
    log.scrollHeight - log.scrollTop - log.clientHeight, last.getBoundingClientRect().bottom - document.querySelector('.composer').getBoundingClientRect().top]; })()`;
const scrolledUp = "(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight - log.clientHeight * 2; log.dispatchEvent(new Event('scroll')); })()";
// ^ As an iPhone 13 does: the keyboard leaves 508 px and the visual viewport moves 336 px down the page.
async function keyboardUpAndDown() {
  await evaluate("document.querySelector('.composer-field').focus({ preventScroll: true })");
  await keyboard(508, 336);
  await pause(400);
  await evaluate("document.activeElement.blur()");
  await keyboard(null);
  // ^ Past the second look main.js takes after the focus left.
  await pause(700);
}
const barAt = async (side) => {
  await go("#/settings/ui");
  await until("!!document.querySelector('input[name=bar]')", "Settings has no header setting");
  await click(`input[name=bar][value=${side}]`);
  await until(`(document.documentElement.dataset.bar ?? 'top') === '${side}'`, `the header did not go to the ${side}`);
  await go(chat);
  await until("!!document.querySelector('.log .bubble') && !!document.querySelector('.composer-field')", "the chat did not come back");
  await pause(300);
};
async function followEnd(where) {
  const moves = [];
  // (a) At the end, a reply whose diagram draws after it shows: still at the end. From the frame
  // it shows, the reply keeps its place over the composer: the typing bubble it replaces does
  // not come back under it, and the end is kept in every frame.
  await toLatest(where);
  await watch(tail);
  await diagramReply();
  const replied = await watched();
  const lateDiagram = await fromEnd();
  if (lateDiagram > 2) await fail(`${where}: a diagram that drew late left the chat ${lateDiagram} px above its end`);
  const replyMoves = jumps(replied.map(([key, gap]) => [key, gap]));
  if (replyMoves.length) moves.push(`at the end, the new reply moved ${JSON.stringify(replyMoves)}`);
  const offEnd = Math.max(...replied.map((reading) => reading[2]));
  if (offEnd > 2) moves.push(`at the end, a frame showed the chat ${Math.round(offEnd)} px above its end`);
  for (let more = 0; more < 4 && await evaluate("(() => { const log = document.querySelector('.log'); return log.scrollHeight < log.clientHeight * 3; })()"); more++) await diagramReply();
  // (b, c) Scrolled up: rows below, a late diagram below, the "Since you left" line above, rows
  // inserted above (as older messages would be) and removed again keep the bubble in view where it is.
  const drift = [];
  for (const anchoring of ["auto", "none"]) {
    // ^ iOS Safari has no CSS scroll anchoring: with it off, Chrome scrolls as Safari does.
    await evaluate(`document.querySelector('.log').style.overflowAnchor = '${anchoring}'`);
    await evaluate(scrolledUp);
    await pause(200);
    const start = await evaluate(markProbe);
    const moved = async (step) => drift.push(`${anchoring} ${step} ${Math.round((await evaluate(probe)) - start)}`);
    // ^ Every frame between the steps, not only after each: a move that is taken back still shows.
    // The reading ('probe' keeps every frame comparable) names the step it was taken in and carries the log's own numbers, so a frame
    // that moves says which step and what moved (the log's scroll, its box, or the page).
    const stage = (name) => evaluate(`window.wsxStep = ${JSON.stringify(name)}`);
    await watch(`['probe', ${probe}, window.wsxStep, (() => { const log = document.querySelector('.log'); return [log.scrollTop, log.scrollHeight, log.clientHeight, log.getBoundingClientRect().top, document.scrollingElement.scrollTop, log.querySelector('[data-late]')?.offsetHeight ?? 0].map(Math.round); })()]`);
    await stage("reply below");
    await diagramReply();
    await moved("reply below");
    await evaluate(`localStorage.setItem('wsx-project-left', JSON.stringify({ ${project}: Date.now() - 2 * 3600 * 1000 }))`);
    await stage("since line");
    await evaluate("document.dispatchEvent(new Event('visibilitychange'))");
    await until("!!document.querySelector('.since')", `${where}: no since-you-left line`);
    await pause(300);
    await moved("since line");
    await stage("since dismissed");
    await evaluate("document.querySelector('.since button[title=Dismiss]').click()");
    await pause(300);
    await moved("since dismissed");
    await stage("rows above");
    await evaluate(`(() => { const log = document.querySelector('.log');
      for (let n = 0; n < 5; n++) {
        const row = Object.assign(document.createElement('p'), { className: 'note', textContent: 'an older message' });
        row.setAttribute('data-older', '');
        log.prepend(row);
      } })()`);
    await pause(200);
    await moved("rows above");
    await stage("rows above removed");
    await evaluate("document.querySelectorAll('.log > [data-older]').forEach((node) => node.remove())");
    await pause(200);
    await moved("rows above removed");
    // An image that loads in a bubble above the screen (a diagram's image again). ^ Not a row that
    // starts in view: it is the anchor, and what is below it on the screen moves as it grows.
    await stage("image above");
    const above = await evaluate(`(() => { const log = document.querySelector('.log');
      const above = [...log.querySelectorAll(':scope > .bubble')].filter((node) => node.offsetTop + node.offsetHeight <= log.scrollTop).at(-1);
      if (!above) return false;
      const image = document.querySelector('.log .diagram img').cloneNode(); image.setAttribute('data-late', ''); above.append(image); return image.decode().then(() => true); })()`);
    if (!above) await fail(`${where}: scrolled up, no bubble is wholly above the screen`);
    await pause(200);
    await moved("image above");
    await stage("image removed");
    // ^ In the task of a scroll the log made itself (a net-zero nudge: its event is still to come
    // at the next frame): the event must not take the moved row as the reader's place.
    await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop += 1; log.scrollTop -= 1; log.querySelector('[data-late]').remove(); })()");
    await pause(200);
    await moved("image removed");
    const read = await watched();
    const frames = jumps(read);
    if (frames.length) moves.push(`scrolled up (${anchoring}), the bubble in view moved in frames ${JSON.stringify(frames)} of ${read.length}, the readings ['probe', top, step, [scrollTop, scrollHeight, clientHeight, log top, page scroll, late image height]] around the first: ${JSON.stringify(read.slice(Math.max(0, frames[0][0] - 2), frames[0][0] + 4))}`);
    if (await evaluate(atEnd) || !(await count(".jump"))) drift.push(`${anchoring}: the reader was moved to the end`);
  }
  await evaluate("document.querySelector('.log').style.overflowAnchor = ''");
  // ^ A passing check prints only its last line: the measures are kept beside the captures.
  fs.appendFileSync(path.join(captures, "follow-end.txt"), `following the end, ${where}: late diagram ${lateDiagram} px from the end, ${drift.join(", ")}\n`);
  if (drift.some((line) => !/ -?[0-2]$/.test(line))) await fail(`${where}: the bubble in view moved: ${drift.join(", ")}`);
  // (d) On a phone with the composer focused and the keyboard up: a late diagram keeps the end.
  await toLatest(where);
  if (phone()) {
    await evaluate("document.querySelector('.composer-field').focus()");
    await keyboard(508, 336);
    await pause(300);
    const keyboardUp = await fromEnd();
    await diagramReply();
    const replied = await fromEnd();
    await evaluate("document.activeElement.blur()");
    await keyboard(null);
    if (keyboardUp > 2 || replied > 2) await fail(`${where}: with the keyboard up the chat is ${keyboardUp} px, after a reply ${replied} px above its end`);
    // (e) The keyboard opens and closes, with the header on top and at the bottom: a reader
    // scrolled up keeps the text in the log where it was in every frame and after; at the end
    // the chat stays at its end with its last message above the composer.
    for (const side of ["top", "bottom"]) {
      if (side === "bottom") await barAt("bottom");
      await evaluate(scrolledUp);
      await pause(200);
      await evaluate(markProbe);
      await watch(probeInLog);
      await keyboardUpAndDown();
      const read = await watched();
      const frames = jumps(read);
      if (frames.length || Math.abs(read.at(-1) - read[0]) > 3) moves.push(`header ${side}, scrolled up, the keyboard moved the text in frames ${JSON.stringify(frames)}, from ${Math.round(read[0])} to ${Math.round(read.at(-1))} px`);
      await toLatest(where);
      await watch(tail);
      await keyboardUpAndDown();
      const ends = await watched();
      const off = Math.max(...ends.map((reading) => reading[2])), under = Math.max(...ends.map((reading) => reading[3]));
      if (off > 2 || under > 1) moves.push(`header ${side}, at the end, a frame with the keyboard showed the chat ${Math.round(off)} px above its end, its last message ${Math.round(under)} px under the composer's top`);
    }
    await barAt("top");
    // (f) A find's match: a row with a match that arrives does not move a reader who scrolled away.
    await tool("Find in chat");
    await until("document.activeElement === document.querySelector('.find-field')", `${where}: the find bar did not open`);
    await evaluate(`(() => { const field = document.querySelector('.find-field'); field.value = 'DIAGRAM'; field.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await until("/^[1-9]\\d*\\/\\d+$/.test(document.querySelector('.find-count').textContent)", `${where}: the find did not count its matches`, 200);
    await pause(300);
    await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = 0; log.dispatchEvent(new Event('scroll')); })()");
    await pause(200);
    await watch("document.querySelector('.log').scrollTop");
    await evaluate("document.querySelector('.log').append(Object.assign(document.createElement('p'), { className: 'note', textContent: 'DIAGRAM later' }))");
    await pause(500);
    const found = jumps(await watched());
    if (found.length) moves.push(`a find moved the reader to a match that arrived, in frames ${JSON.stringify(found)}`);
    await evaluate("document.querySelector('.log > .note:last-child').remove()");
    await click('.find button[aria-label="Close find"]');
    await until("!document.querySelector('.find')", `${where}: the find bar did not close`);
    await toLatest(where);
  }
  fs.appendFileSync(path.join(captures, "follow-end.txt"), `steady scroll, ${where}: ${moves.join("; ") || "no move"}\n`);
  if (moves.length) await fail(`${where}: the chat moved without the reader: ${moves.join("; ")}`);
  await jumpRounds(where);
}
await followEnd("390 px");

phase("Opening a chat and replying (docs/web-client-chat.md Opening");
// --- Opening a chat and replying (docs/web-client-chat.md "Opening a chat", "Replies"). This
// device keeps how far it read each chat and where it left it.
const jumpWords = () => evaluate("document.querySelector('.jump')?.textContent.trim() ?? ''");
// ^ The newest reply by its key: a count of replies stays the same once the log shows only its
// newest rows (`useRecent` in chat.js).
const lastReply = "[...document.querySelectorAll('.log > .bubble[data-in]')].at(-1)?.dataset.key";
const fiveColumns = "[...document.querySelectorAll('.log > .bubble[data-in]')].findLast((node) => node.dataset.quote === 'Five columns:')";
// The first named row that starts in view, and its distance from the log's top.
const rowInView = () => evaluate(`(() => { const top = document.querySelector('.log').getBoundingClientRect().top;
  const row = [...document.querySelectorAll('.log > [data-key]')].find((node) => node.getBoundingClientRect().top >= top);
  return row ? { key: row.dataset.key, down: Math.round(row.getBoundingClientRect().top - top) } : null; })()`);
const rowAt = (key) => evaluate(`(() => { const top = document.querySelector('.log').getBoundingClientRect().top;
  const row = [...document.querySelectorAll('.log > [data-key]')].find((node) => node.dataset.key === ${JSON.stringify(key)});
  return row ? Math.round(row.getBoundingClientRect().top - top) : null; })()`);
async function reopen(where) {
  await go("#/");
  await until("!!document.querySelector('.home-row') && !document.querySelector('.composer-field')", `${where}: home did not replace the chat`);
  await go(chat);
  await until("!!document.querySelector('.log > .bubble') && !!document.querySelector('.pill')", `${where}: the chat did not come back`);
  await pause(500);
}
// A two-finger pinch out around `at`: the fingers move from 20 px to 220 px apart.
async function pinch(at) {
  const points = (gap) => [{ x: at.x - gap / 2, y: at.y, id: 1 }, { x: at.x + gap / 2, y: at.y, id: 2 }];
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: points(20) });
  for (let step = 1; step <= 10; step++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: points(20 + step * 20) });
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}
// A touch drag from `from` by `dx` px to the right, or a press held for `hold` ms.
async function touch(from, dx, hold = 0) {
  await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: from.x, y: from.y }] });
  if (hold) await pause(hold);
  if (dx) for (let step = 1; step <= 5; step++) await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: from.x + (dx * step) / 5, y: from.y }] });
  await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
}
// A tap at `at`: a finger on a phone, the mouse on a wide screen. A double tap is two taps, a
// mouse's the system's double click (the second press says so).
async function tapAt(at, clickCount = 1) {
  if (phone()) return touch(at, 0, 30);
  for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount });
}
async function doubleTap(at) {
  await tapAt(at, 1);
  await tapAt(at, 2);
}
// Where to press a bubble: its first line of text, clear of tables and links.
const pressPoint = (bubble) => evaluate(`(() => { const first = ${bubble}.querySelector('.bubble-body p'); first.scrollIntoView({ block: 'center' }); const rect = first.getBoundingClientRect();
  return { x: Math.round(rect.left + 12), y: Math.round(rect.top + 8) }; })()`);
async function readAndReply(where) {
  await toLatest(where);
  // (a) Scrolled up: a reply below moves nothing, and the button counts it.
  await evaluate("document.querySelector('.log').scrollTop = 0");
  await pause(300);
  const held = await rowInView();
  const before = await evaluate(lastReply);
  if (await say("TABLE5") !== 200) await fail(`${where}: the message for a table reply was not taken`);
  await until(`${lastReply} !== ${JSON.stringify(before)} && !!${fiveColumns} && !document.querySelector('.log .typing')`, `${where}: the table reply did not arrive`, 240);
  await pause(300);
  const drift = (await rowAt(held.key)) - held.down;
  if (Math.abs(drift) > 2) await fail(`${where}: a reply below moved the row in view by ${drift} px`);
  if (await jumpWords() !== "1 new") await fail(`${where}: scrolled up, the button reads "${await jumpWords()}", not "1 new": ${await evaluate(`JSON.stringify((() => { const log = document.querySelector('.log');
    return { top: log.scrollTop, height: log.scrollHeight, client: log.clientHeight, rows: [...log.children].filter((row) => row.dataset.in != null && row.dataset.at).map((row) => [row.dataset.key, row.offsetTop, row.offsetHeight, row.dataset.at]).slice(-4),
      read: localStorage.getItem('wsx-read'), last: [...log.children].slice(-3).map((row) => [row.className, row.dataset.key, row.dataset.at]) }; })())`)}`);
  // (b) Left with that reply unread: the chat opens at a New line over it, at the top of the
  // screen, and the button still counts it.
  await reopen(where);
  const line = await evaluate(`(() => { const line = document.querySelector('.log > .log-new'), log = document.querySelector('.log'); if (!line) return null;
    const down = line.getBoundingClientRect().top - log.getBoundingClientRect().top;
    return { inView: down >= 0 && down < log.clientHeight, next: line.nextElementSibling?.dataset.quote ?? '', words: line.textContent.trim() }; })()`);
  if (!line || !line.inView || line.next !== "Five columns:" || line.words !== "New") await fail(`${where}: the chat did not open at the New line: ${JSON.stringify(line)}`);
  if (await jumpWords() !== "1 new") await fail(`${where}: opened at the New line, the button reads "${await jumpWords()}"`);
  await shot("chat-unread", ".composer-send");
  // (c) The table: on a phone two columns, the others as "Header: value" lines in the second,
  // nothing left out and no sideways scroll; on a wide screen five columns.
  const table = await evaluate(`(() => { const wrap = ${fiveColumns}.querySelector('.table-wrap'), cells = [...wrap.querySelectorAll('tbody td')];
    return { fold: wrap.hasAttribute('data-fold'), heads: [...wrap.querySelectorAll('th')].filter((node) => node.getBoundingClientRect().width > 0).map((node) => node.textContent),
      hidden: cells.filter((cell) => !cell.textContent.trim() || cell.getBoundingClientRect().width === 0).length, cells: cells.length,
      named: wrap.querySelector('tbody td:nth-child(5)').dataset.head }; })()`);
  const tableOk = phone() ? table.fold && table.heads.join() === "Name,State" && table.named === "Note"
    : table.heads.join() === "Name,State,Owner,Since,Note";
  if (!tableOk || table.hidden || table.cells !== 100) await fail(`${where}: the five-column table reads ${JSON.stringify(table)}`);
  await capture(`${size[0]}x${size[1]}-table-five`, await evaluate(`(() => { const r = ${fiveColumns}.querySelector('.table-wrap').getBoundingClientRect(); return { x: Math.max(0, r.left - 8), y: Math.max(0, r.top - 8), width: Math.min(innerWidth, r.width + 16), height: Math.min(innerHeight - r.top, r.height + 16), scale: 1 }; })()`));
  await toLatest(where);
  if (await count(".jump")) await fail(`${where}: the button stayed at the end`);
  // (d) Nothing unread: the chat opens where it was left, without a New line.
  await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = Math.round((log.scrollHeight - log.clientHeight) / 2); })()");
  await pause(300);
  const left = await rowInView();
  await reopen(where);
  const back = await rowAt(left.key);
  if (back === null || Math.abs(back - left.down) > 2 || await count(".log-new") || await jumpWords() !== "Jump to latest") {
    await fail(`${where}: the chat did not open where it was left: ${JSON.stringify({ left, back, line: await count(".log-new"), jump: await jumpWords() })}`);
  }
  // (e) Reply: a double tap (a phone) or a double click (a wide screen) on a message opens the menu
  // where it landed (interact.js); Reply quotes, × removes the quote, Copy copies the words. A tap,
  // a long press and a vertical drag open no menu, and a double click leaves no word selected.
  const point = await pressPoint(fiveColumns);
  const quote = "(document.querySelector('.composer .reply-quote-text')?.textContent ?? '').replace('Replying to: ', '')";
  // ^ The menu closes on any scroll (reply.js), also one the page makes while a capture runs: take
  // the item when the menu is still there, else open it again. Copy is tapped as a person does, so
  // the clipboard sees a user's action.
  const menuItem = (name) => `[...document.querySelectorAll('.reply-menu button')].find((node) => node.textContent.trim() === '${name}')`;
  const openMenu = async (at) => {
    await doubleTap(at);
    await until("!!document.querySelector('.reply-menu')", `${where}: a double ${phone() ? "tap" : "click"} on a message opened no menu`);
  };
  const fromMenu = async (name, at) => {
    for (let attempt = 0; attempt < 5; attempt++) {
      await openMenu(at);
      const item = await evaluate(`(() => { const box = ${menuItem(name)}?.getBoundingClientRect(); return box && { x: Math.round(box.left + box.width / 2), y: Math.round(box.top + box.height / 2) }; })()`);
      if (item) return tapAt(item);
    }
    await fail(`${where}: the reply menu closed before ${name} was tapped`);
  };
  await openMenu(point);
  await shot("reply-menu");
  const selected = await evaluate("getSelection().toString()");
  if (selected) await fail(`${where}: the double ${phone() ? "tap" : "click"} left "${selected}" selected`);
  await evaluate("document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))");
  await until("!document.querySelector('.reply-menu')", `${where}: Escape did not close the reply menu`);
  await fromMenu("Reply", point);
  await until(`${quote} === 'Five columns:'`, `${where}: the reply shows no quote over the composer`);
  // ^ A quote longer than the card ends in an ellipsis inside it, its × inside the border (task 570).
  await evaluate(`document.querySelector('.composer .reply-quote-text').lastChild.textContent = '${'Assuming "that 10" means the 15 GB disk limit. '.repeat(3)}'`); await shot("reply-quote-long");
  const long = await evaluate(`(() => { const text = document.querySelector('.composer .reply-quote-text'), read = { row: Math.round(text.closest('.composer-row').getBoundingClientRect().right),
    remove: Math.round(text.parentElement.querySelector('button').getBoundingClientRect().right), cut: text.scrollWidth > text.clientWidth }; text.lastChild.textContent = 'Five columns:'; return read; })()`);
  if (long.remove > long.row || !long.cut) await fail(`${where}: a long quote runs past the composer card: ${JSON.stringify(long)}`);
  await evaluate("document.querySelector('.composer .reply-quote button').click()");
  await until("!document.querySelector('.composer .reply-quote')", `${where}: × did not remove the quote`);
  await send("Browser.grantPermissions", { permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] }).catch(() => {});
  await fromMenu("Copy", await pressPoint(fiveColumns));
  await until("[...document.querySelectorAll('.notice')].some((node) => /^Copied|^Copy failed/.test(node.textContent))", `${where}: Copy said nothing`);
  const copied = { said: await evaluate("[...document.querySelectorAll('.notice')].map((node) => node.textContent).join()"),
    text: await evaluate("navigator.clipboard.readText().catch((error) => `unreadable: ${error.name}`)"),
    words: await evaluate(`${fiveColumns}.querySelector('.prose, .markdown').innerText`) };
  if (!copied.said.includes("Copied") || copied.text !== copied.words) await fail(`${where}: Copy did not copy the message: ${JSON.stringify({ ...copied, words: copied.words.slice(0, 60) })}`);
  if (phone()) {
    // ^ A vertical drag is the log's scroll and no gesture.
    {
      const log = "document.querySelector('.log')";
      await evaluate(`${log}.scrollTop = (${log}.scrollHeight - ${log}.clientHeight) / 2`);
      const before = await evaluate(`${log}.scrollTop`);
      const scrolls = await evaluate(`${log}.scrollHeight - ${log}.clientHeight > 100`);
      await fingerPath({ send }, await pressPoint(fiveColumns), [[4, 30, 100], [8, 80, 200], [12, 130, 300]]);
      await pause(300);
      if (await count(".reply-menu") || (scrolls && await evaluate(`${log}.scrollTop`) === before)) await fail(`${where}: a vertical drag opened a menu or did not scroll the log (scrollTop ${before} to ${await evaluate(`${log}.scrollTop`)})`);
    }
    // ^ A press of 700 ms is the system's (its text selection): no menu. One tap opens nothing.
    await touch(await pressPoint(fiveColumns), 0, 700);
    await pause(400);
    if (await count(".reply-menu")) await fail(`${where}: a long press opened a menu`);
    await tapAt(await pressPoint(fiveColumns));
    await pause(400);
    if (await count(".reply-menu")) await fail(`${where}: a tap on a message opened the menu`);
    // ^ One tap on a link in a bubble (a task chip or a picture) follows it at once: no menu, no wait for a second tap.
    const link = `[...document.querySelectorAll('.log > [data-quote] a[href^="#"], .log > [data-quote] a[data-view]')].at(-1)`;
    const aim = await evaluate(`(() => { const node = ${link}; if (!node) return null; node.scrollIntoView({ block: 'center' }); const box = node.getBoundingClientRect(), at = { x: Math.round(box.left + box.width / 2), y: Math.round(box.top + box.height / 2) };
      return node.contains(document.elementFromPoint(at.x, at.y)) && { at, hash: location.hash }; })()`);
    if (!aim) await fail(`${where}: no link in a bubble lies clear to tap`);
    await tapAt(aim.at);
    await until(`location.hash !== ${JSON.stringify(aim.hash)} || !!document.querySelector('dialog.viewer[open]')`, `${where}: one tap on a link in a bubble did not follow it`, 5);
    if (await count(".reply-menu")) await fail(`${where}: a tap on a link in a bubble opened the menu`);
    await evaluate("history.back()");
    await until(`location.hash === ${JSON.stringify(aim.hash)} && !document.querySelector('dialog.viewer, dialog.task-sheet[open]')`, `${where}: Back did not return from the link`);
  }
  await fromMenu("Reply", await pressPoint(fiveColumns));
  await until(`${quote} === 'Five columns:'`, `${where}: Reply in the menu shows no quote`);
  if (await evaluate("document.activeElement?.matches('.composer-field')") !== true) await fail(`${where}: the reply did not focus the composer`);
  await shot("reply-quote", ".composer-send");
  await typeInto(".composer-field", "my answer");
  // ^ Only a bubble this send adds counts: the one of an earlier round quotes the same words.
  const sentReplies = "[...document.querySelectorAll('.log > .bubble[data-side=out]:not([data-pending])')].filter((node) => node.querySelector('.quote')?.textContent === 'Five columns:')";
  const sentBefore = JSON.stringify(await evaluate(`${sentReplies}.map((node) => node.dataset.key)`));
  await click(".composer-send");
  const sentReply = `${sentReplies}.findLast((node) => !${sentBefore}.includes(node.dataset.key))`;
  await until(`!!${sentReply} && ${sentReply}.querySelector('.prose').textContent === 'my answer' && !document.querySelector('.composer .reply-quote')`, `${where}: the reply was not sent with its quote`, 60);
  const stored = (await chatRows()).filter((row) => row.kind === "message" && row.author === "owner").at(-1);
  if (stored?.quoted !== "Five columns:" || stored.text !== "my answer") await fail(`${where}: the manager got ${JSON.stringify(stored)}`);
  // (f) A tap on the quote goes to the quoted message.
  await evaluate("document.querySelector('.log').scrollTop = 0");
  await pause(300);
  await evaluate(`${sentReply}.querySelector('.quote').click()`);
  await until(`(() => { const log = document.querySelector('.log').getBoundingClientRect(), box = ${fiveColumns}.getBoundingClientRect();
    return ${fiveColumns}.hasAttribute('data-found') && box.top < log.bottom && box.bottom > log.top; })()`, `${where}: the quote did not go to its message`);
  await toLatest(where);
  // (g) A tap on a task chip opens the task, not the menu.
  if (phone()) {
    // ^ The log may scroll back to its end once more (a late diagram, a pinned log): the chip is
    // brought to the middle again until it is what is under its own point.
    const chip = await evaluate(`(async () => { const last = () => [...document.querySelectorAll('.log .bubble[data-in] a.task-chip')].at(-1); let found = null;
      for (let attempt = 0; attempt < 20; attempt++) { const chip = last(); if (!chip) return null; chip.scrollIntoView({ block: 'center' });
        await new Promise((resolve) => setTimeout(resolve, 150)); const rect = chip.getBoundingClientRect(), x = Math.round(rect.left + rect.width / 2), y = Math.round(rect.top + rect.height / 2);
        found = { x, y, href: chip.getAttribute('href'), hit: document.elementFromPoint(x, y)?.closest('a.task-chip')?.getAttribute('href') ?? document.elementFromPoint(x, y)?.outerHTML.slice(0, 120) };
        if (found.hit === found.href) break; }
      return found; })()`);
    if (!chip) await fail(`${where}: the chat shows no task chip to tap`);
    if (chip.hit !== chip.href) await fail(`${where}: the task chip is not what is under the point ${JSON.stringify(chip)}`);
    await touch(chip, 0, 60);
    const opened = await evaluate(`(async () => { for (let attempt = 0; attempt < 40 && !/\\/task\\/\\d+/.test(location.hash); attempt++) await new Promise((resolve) => setTimeout(resolve, 50));
      return { hash: location.hash, menu: !!document.querySelector('.reply-menu') }; })()`);
    if (!/\/task\/\d+/.test(opened.hash) || opened.menu) await fail(`${where}: a tap on a task chip at ${JSON.stringify(chip)} left ${JSON.stringify(opened)}`);
    await evaluate("history.back()");
    await until("!/\\/task\\/\\d+/.test(location.hash)", `${where}: Back did not leave the task`);
    // ^ The chip was scrolled to the middle: back at the end, as the next screens expect (their capture shows no jump button over a diagram).
    await toLatest(where);
  }
}
await readAndReply("390 px");

phase("The task sheet of #2: how it does, one sentence of what chan");
// --- The task sheet of #2: how it does, one sentence of what changed and the one action; the
// report (Changes, Evidence, To check, Left open) in one Report fold, then History. No verdict,
// no Asked, no revision number. Land, then its item is live under To check, outside the folds.
await go(page(2));
await until("document.querySelectorAll('dialog.task-sheet[open] .task-section.task-fold').length >= 1", "the task sheet did not show the folded report");
let told = await story();
if (told.steps || told.summary !== "did: WORK a.txt HV" || !/^Checks 1 of 1 passed; it lands .+ on main\.$/.test(told.next)) await fail(`the top of a ready task reads ${JSON.stringify(told)}`);
if (!(await sheetState()).startsWith("Ready: ")) await fail(`a ready task's state reads ${await sheetState()}`);
// ^ The top bar is short: the number and the state word; the whole title is the heading under it (docs/design/task-asks/README.md).
const sheetTitle = await evaluate("(() => { const bar = document.querySelector('.task-sheet .bar'); return [bar.querySelector('.bar-label')?.textContent, !!bar.querySelector('.bar-state'), document.querySelector('.task-sheet .story-title')?.textContent ?? '']; })()");
if (sheetTitle[0] !== "#2" || !sheetTitle[1] || !sheetTitle[2]) await fail(`the sheet's top row reads ${JSON.stringify(sheetTitle)}`);
// ^ One fold level: the report, then History; the report's parts are headings in it.
const folds = await text(".task-sheet .scroll > details > .fold-head");
if (folds.join("|") !== "Report · 1 check passed · 1 left open|History") await fail(`the folds read ${JSON.stringify(folds)}`);
if (await count(".task-sheet details details")) await fail("a fold holds a fold");
const parts = await text(".task-sheet .task-part > .task-heading");
if (parts.join("|") !== "Changes|Evidence|Left open") await fail(`the report's parts read ${JSON.stringify(parts)}`);
const sheetWords = await evaluate("document.querySelector('dialog.task-sheet').innerText");
if (/Asked|Human Verify|Decisions|Review|Pass r\d|Verified/.test(sheetWords)) await fail(`the sheet still shows the verdict or old sections: ${sheetWords}`);
if (await count(".task-sheet .label, .task-sheet .story-explain, .verify, .verify-note")) await fail("the sheet still has labels, Explain or the Verify panel");
if ((await text(".task-next button")).join() !== "Land,Take over") await fail(`a ready task offers ${await text(".task-next button")}`);
const handHint = await evaluate("[...document.querySelectorAll('.task-next button')].find((node) => node.textContent === 'Take over')?.title ?? ''");
if (handHint !== "Stops the worker; you continue in its session" || await count(".task-hint")) await fail(`Take over does not say what it does in its title: ${handHint}`);
await resize([1280, 800, 1]);
await shot("task-sheet-take-over-1280", ".composer-send");
await resize([390, 844, 2]);
if (await evaluate("/\\br\\d+\\b/.test(document.querySelector('.task-sheet .bar').textContent + document.querySelector('.task-next').textContent)")) await fail("the sheet names a revision");
// ^ What shows above the fold of the sheet (text lines of the scroll whose box ends inside it),
// and whether the Flow facts and every action button are there: printed as the overhaul's measure.
const aboveFold = `(() => { const scroll = document.querySelector('dialog.task-sheet[open] .scroll'); const limit = scroll.getBoundingClientRect().bottom + 1;
  const tops = new Set(); const walker = document.createTreeWalker(scroll, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) { if (!node.textContent.trim() || !node.parentElement.checkVisibility()) continue;
    const range = document.createRange(); range.selectNodeContents(node);
    for (const rect of range.getClientRects()) if (rect.height && rect.bottom <= limit) tops.add(Math.round(rect.top / 4)); }
  const buttons = [...document.querySelectorAll('dialog.task-sheet[open] .task-next button')];
  // ^ The first line of the content is not under the header.
  const first = document.querySelector('dialog.task-sheet[open] .story-state'); const point = first.getBoundingClientRect();
  return { lines: tops.size, state: point.bottom <= limit && document.elementFromPoint(point.left + 2, point.top + point.height / 2)?.closest('.story') !== null,
    actions: buttons.length > 0 && buttons.every((button) => button.getBoundingClientRect().bottom <= limit) }; })()`;
const glance = await evaluate(aboveFold);
if (!glance.state || !glance.actions) await fail(`the ready task's state line or actions are hidden or below the fold at 390 px: ${JSON.stringify(glance)}`);
// ^ The glance in both schemes at 375, 390 and 1280 px (a resize across 900 px mounts the sheet again).
for (const scheme of ["dark", "light"]) {
  await inScheme(scheme);
  for (const next of [[375, 812, 2], [1280, 800, 1], [390, 844, 2]]) {
    await resize(next);
    await until("!!document.querySelector('dialog.task-sheet[open] .story-state')", `the sheet lost its state line at ${next[0]} px`);
    const seen = await evaluate(aboveFold);
    if (!seen.state) await fail(`at ${next[0]} px the state line is under the header: ${JSON.stringify(seen)}`);
    await shot(`task-sheet-glance-${scheme}`, ".composer-send");
  }
}
await inScheme("dark");
await shot("task-sheet", ".composer-send");
// ^ A ready task waits for the owner's Land: its summary, with the decisions, and its open To check
// item show with no fold opened; More keeps the Flow facts.
const decided = "/Decided: fake choice \\(fixture\\)\\./.test(document.querySelector('.story').textContent)";
if (!(await evaluate(decided)) || !(await evaluate("document.querySelector('.story-summary')?.checkVisibility()"))) await fail("a ready task's sheet does not show the summary with its decisions");
if ((await count(".story .story-fold:not([open])")) !== 1 || (await count(".story-fold .story-summary"))) await fail("More is open or holds the summary of a ready task");
if (!(await openSections()).includes("To check · 1 open") || (await count(".task-sheet .scroll > .task-section .check-item")) !== 1) await fail(`a ready task's To check item is not shown before the land: ${await openSections()}`);
console.log(`task sheet above the fold at 390x844: ${glance.lines} lines, state and actions in view, More closed`);
await shot("task-sheet-summary", ".composer-send");
// Evidence opens to the checks and what the worker showed.
await evaluate("document.querySelector('.task-section.task-fold > .fold-head').click()");
await until("/test ! -e broken\\.txt/.test(document.querySelector('.task-section.task-fold[open]')?.textContent ?? '') && /the fixture ran/.test(document.querySelector('.task-section.task-fold[open]').textContent)", "Evidence did not open to the checks and the worker's evidence");
await shot("task-sheet-open");
await evaluate("document.querySelector('.task-section.task-fold > .fold-head').click()");
await clickNext("Land");
await until("(document.querySelector('.task-sheet .progress-health')?.textContent ?? '') === 'Landed'", "#2 did not land", 300);
told = await story();
// ^ The core's sentence (docs/tasks.md "Status"); only the web knows the deploy fact.
if (told.next !== "On main; the last deploy does not have it yet.") await fail(`the top of a done task reads ${JSON.stringify(told)}`);
// ^ A landed task's open items are rows of its Left open block, outside the folds (docs/design/task-asks/README.md "Report").
await until("[...document.querySelectorAll('.task-sheet .scroll > .task-section[aria-label=\"Left open\"]')].some((node) => node.querySelectorAll('.check-item').length === 1 && /Left open · [1-9]/.test(node.querySelector('.task-heading').textContent))", "#2's item is not open under Left open, outside the folds", 60);
const offers = await evaluate("[...document.querySelectorAll('.task-sheet .scroll > .task-section .check-item .check-act')].map((node) => node.title).join()");
if (await count(".task-sheet .progress, .task-sheet .progress-now, .task-sheet .progress-steps")) await fail("a finished task still shows the progress view, its steps or a now line");
if (offers !== "Reply,Fail,Pass") await fail(`#2's item offers ${offers}`);
await evaluate("document.querySelector('.timeline > .fold-head').click()");
const history = await text(".timeline-what");
if ((await text(".timeline > .fold-head")).join() !== "History" || !history.includes("Landed") || history.some((line) => /Verified|without verification/.test(line))) await fail(`the history reads ${history}`);
await shot("task-landed");

phase("#4: a pending approval in the sentence and its buttons. Deny");
// --- #4: a pending approval in the sentence and its buttons. Deny, then answer through the manager.
// ^ Opened from the chat: its close is history back, and from #2's sheet it would return to #2.
await go(chat);
await go(page(4));
await until("!!document.querySelector('.task-next button[aria-label=\"Approve land #4\"]')", "#4 shows no pending approval");
// ^ The story says what an action is for; its row holds the buttons alone.
if ((await text(".task-next p")).length) await fail(`an action row repeats the story: ${await text(".task-next p")}`);
told = await story();
if (told.ask !== "Its chat asks: Approve land #4" || told.next !== "It goes on when you approve or deny it." || await sheetState() !== "Waiting for your approval") await fail(`the top of a blocked task with an approval reads ${JSON.stringify(told)}`);
// ^ No Shared files outside a conflict.
if ((await openSections()).includes("Shared files")) await fail("a task that is not in conflict shows Shared files");
await shot("task-blocked", ".composer-send");
await buttonRoom("#4's sheet");
await resize([1280, 800, 1]);
await buttonRoom("#4's sheet");
await shot("task-blocked", ".composer-send");
await resize([390, 844, 2]);
await clickNext("Deny");
await until("!document.querySelector('.task-next button[aria-label=\"Approve land #4\"]')", "the denied approval stayed", 300);
told = await story();
if (!told.ask || told.next !== "Answer its chat; the worker goes on then.") await fail(`the story of a blocked task reads ${JSON.stringify(told)}`);
if (await count(".task-sheet textarea, .task-message, .task-steer")) await fail("the sheet still has a message field");
// ^ Opened from another place, with Home under it: its Answer goes to the project's chat, and the
// draft is there.
await closeSheet("#4", chat);
await typeInto(".composer-field", "see the logs");
await go("#/");
await until("!!document.querySelector('.home-rows > .row:has(.home-row)')", "Home did not open");
await go(page(4));
await until("!!document.querySelector('.task-next button[aria-label^=\"Answer #4\"]')", "#4's sheet has no Answer");
await evaluate(`window.__nav = []; for (const type of ['hashchange', 'popstate', 'error']) addEventListener(type, (event) => window.__nav.push([type, Math.round(performance.now()), location.hash, event.message ?? '']));
  document.addEventListener('close', (event) => window.__nav.push(['close', Math.round(performance.now()), location.hash, event.target.className]), true)`);
await click(".task-next button[aria-label^=\"Answer #4\"]");
await until(`location.hash === ${JSON.stringify(chat)} && !document.querySelector('dialog.task-sheet')`, async () => `the sheet's Answer did not go to the chat: nav ${await evaluate("JSON.stringify(window.__nav)")} field ${await evaluate("document.querySelector('.composer-field')?.value")} ${await evaluate("JSON.stringify({ hash: location.hash, dialogs: document.querySelectorAll('dialog').length, open: document.querySelectorAll('dialog[open]').length, bubbles: document.querySelectorAll('.log .bubble').length, composer: !!document.querySelector('.composer-field'), depth: history.state })")}`);
await composerHas("see the logs #4 ", "the sheet's Answer did not add #4 after the draft");
await shot("answer-from-sheet", ".composer-send");
await typeInto(".composer-field", `see the logs #4\nRUN wsx task add 4 "WORK answered4.txt" -p ui --json`);
await click(".composer-send");
await go(page(4));
await until("/^.+; it lands .+ on main\\.$/.test(document.querySelector('.story-next')?.textContent ?? '')", "#4 did not resume after the manager's add", 300);
await until("document.querySelectorAll('.task-talk .bubble').length === 1", "the manager's add is not in the sheet's messages", 60);
if ((await nextButtons()).includes("Answer")) await fail("a ready task's sheet offers Answer");

phase("Notices lie over the screen, one at a time. An approved acti");
// --- Notices show one at a time. An approved action that did not run stays
// until dismissed, also when a later outcome comes; an outcome clears itself.
await go(chat);
await until("!!document.querySelector('.pill')", "the chat did not come back for the notices");
await typeInto(".composer-field", "RUN wsx task land 6 -p ui --json");
await click(".composer-send");
await openReservoir();
await until(`!!${rowOf("Approve land #6")}`, "the manager's request to land #6 has no row", 60);
await evaluate(`${rowOf("Approve land #6")}.querySelectorAll('.need-action')[1].click()`);
await until("[...document.querySelectorAll('.notice[data-tone=danger]')].some((node) => /^Land #6 did not run: failed: /.test(node.querySelector('.notice-text').textContent))", "the failed approval left no notice", 60);
await closeReservoir();
const overlay = await evaluate(`({ count: document.querySelectorAll('.notice').length, dismiss: !!document.querySelector('.notice[data-tone=danger] button') })`);
if (overlay.count !== 1 || !overlay.dismiss) await fail(`the notice is not one with Dismiss: ${JSON.stringify(overlay)}`);
await shot("notice-failure", ".composer-send");
// A later outcome (Take over) does not hide the failure; it waits past the outcome's time.
await go(page(4));
await until(hasNext("Take over"), "#4 offers no Take over");
await clickNext("Take over");
await until(hasNext("Hand back"), "Take over did not end in Hand back", 60);
await pause(5000);
if (!(await evaluate("/Land #6 did not run/.test(document.querySelector('.notice')?.textContent ?? '')"))) await fail("a later outcome or the time hid the failure");
await closeSheet("#4");
await evaluate("document.querySelector('.notice[data-tone=danger] button').click()");
await until("!document.querySelector('.notice')", "Dismiss did not clear the failure");
// An action the owner approved in the chat leaves no failure notice, even while it runs:
// the manager runs it itself and replies with its result.
await go(chat);
await until("!!document.querySelector('.composer-field')", "the chat did not come back for the owner's word");
await typeInto(".composer-field", "land #6\nRUN wsx task land 6 --owner-said OWNER_SAID -p ui --json");
await click(".composer-send");
await until("/--owner-said \\d+ -p ui --json -> /.test(document.body.textContent)", "the manager did not run the land the owner asked for", 60);
await pause(4000);
if (await evaluate("!!document.querySelector('.notice[data-tone=danger]')")) await fail("an action the owner approved in the chat left a failure notice: " + (await evaluate("document.querySelector('.notice')?.textContent")));
// An outcome alone clears itself.
await go(page(4));
await until(hasNext("Hand back"), "#4 offers no Hand back");
await pause(3000);
await clickNext("Hand back");
await until("[...document.querySelectorAll('.notice')].some((node) => /^#4: /.test(node.textContent))", "Hand back of #4 showed no outcome", 60);
await until("!document.querySelector('.notice')", "the outcome did not clear itself", 80);
await until("/^.+; it lands .+ on main\\.$/.test(document.querySelector('.story-next')?.textContent ?? '')", "#4 did not come back ready after Hand back", 300);
await closeSheet("#4 again");

phase("The manager chat attaches files as a session's chat does, an");
// --- The manager chat attaches files as a session's chat does, and shows another project's
// manager as its own bubbles (docs/web-client-tasks.md "Project screen").
await go(chat);
await until("!!document.querySelector('.composer .icon-button[aria-label=\"Attach files\"]')", "the manager chat has no attach button");
// ^ The reply to plans is older than the newest 60 rows the chat keeps at its end: the reader
// goes up and shows earlier rows until it is there (docs/web-client-chat.md "Long chats").
const replyToPlans = "[...document.querySelectorAll('.log [data-talk] .fold-count')].some((node) => node.textContent === 'Talked to plans')";
const showTalk = async () => {
  for (let n = 0; n < 20 && !(await evaluate(replyToPlans)) && await count(".log-earlier"); n++) {
    await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = 0; log.dispatchEvent(new Event('scroll')); })()");
    await pause(200);
    await click(".log-earlier");
    await pause(300);
  }
};
await showTalk();
// ^ What plans' manager and this chat said to each other is one muted "Talked to plans" row, closed: the words show on a tap, under the writer's name.
// The chat's name is a link to that chat, beside the toggle, not in it.
const peers = await evaluate("[...document.querySelectorAll('.log [data-talk]')].map((node) => ({ tag: node.querySelector('.fold-count').textContent, open: node.querySelector('.fold-toggle').getAttribute('aria-expanded'), words: node.querySelectorAll('.reply-open').length, link: node.querySelector('a.talk-name')?.getAttribute('href') ?? '', nested: !!node.querySelector('.fold-toggle a') }))");
if (!peers.some(({ tag, open, words, link, nested }) => tag === "Talked to plans" && open === "false" && words === 0 && link === "#/c/plans" && !nested)) await fail(`the managers' messages read ${JSON.stringify(peers)}`);
if (await evaluate("document.querySelectorAll('.log .bubble[data-speaker=\"peer\"]').length")) await fail("a message of another chat is a bubble");
// ^ A card that scrolls behind Jump to latest stays under it: the name is lifted over its own card only. The name is
// made long enough to reach Jump's centre, and with Jump hidden it is what lies there.
const plansName = "[...document.querySelectorAll('.log [data-talk] a.talk-name')].find((node) => node.getAttribute('href') === '#/c/plans')";
await evaluate(`(() => { const log = document.querySelector('.log'); log.scrollTop += ${plansName}.getBoundingClientRect().top - log.getBoundingClientRect().top - log.clientHeight / 2; log.dispatchEvent(new Event('scroll')); })()`);
await until("!!document.querySelector('.jump')", "no Jump to latest with the reader up at the talk card");
// ^ A task's lines fold into its newest, so little may lie above the card: a spacer above it (taken out again; the log is a flex column, so it must not shrink) lets the log scroll to put the name at Jump's centre.
const behindJump = await evaluate(`(() => { const log = document.querySelector('.log'), jump = document.querySelector('.jump'), name = ${plansName}, words = name.firstChild, was = words.nodeValue, pad = document.createElement('div');
  pad.style.cssText = 'flex: none; height: ' + innerHeight + 'px';
  log.prepend(pad);
  words.nodeValue = 'plans-and-releases';
  const over = jump.getBoundingClientRect(), x = over.left + over.width / 2, y = over.top + over.height / 2, at = name.getBoundingClientRect();
  log.scrollTop += at.top + at.height / 2 - y;
  jump.style.visibility = 'hidden';
  const under = document.elementFromPoint(x, y) === name;
  jump.style.visibility = '';
  const onTop = jump.contains(document.elementFromPoint(x, y));
  words.nodeValue = was;
  pad.remove();
  return { under, onTop }; })()`);
if (!behindJump.under || !behindJump.onTop) await fail(`a talk card's name under Jump to latest takes its tap: ${JSON.stringify(behindJump)}`);
if (await count(".jump")) await toLatest("the managers' messages");
if (!(await count('.log .bubble[data-speaker="owner"]')) || await count('.log .bubble[data-speaker="owner"] .bubble-author')) await fail("the chat has no owner bubble, or it shows a name");
// ^ This is the project's main chat with no goal, its lead: the name carries the lead role, so the name's text stays the name (docs/web-client-tasks.md "Project screen").
const leadTag = await evaluate(`(() => { const node = document.querySelector('.log .bubble[data-speaker="manager"] .bubble-author');
  return node && { role: node.dataset.role ?? null, text: node.textContent }; })()`);
if (leadTag?.role !== "lead" || /lead$/.test(leadTag.text)) await fail(`the lead's name has no lead tag: ${JSON.stringify(leadTag)}`);
for (const scheme of ["dark", "light"]) {
  await inScheme(scheme);
  await showTalk();
  // ^ The latest-rows window above dropped the older "Talked to" row: load it again.
  await evaluate("document.querySelector('.log [data-talk]').scrollIntoView({ block: 'center' })");
  await shot(`speakers-${scheme}`);
  // ^ The same card open, to compare with the closed one: its writers read as its head does.
  await click(".log [data-talk] .fold-toggle");
  await shot(`speakers-open-${scheme}`);
  await click(".log [data-talk] .fold-toggle");
  await resize([1280, 800, 1]);
  await evaluate("document.querySelector('.log [data-talk]').scrollIntoView({ block: 'center' })");
  await shot(`speakers-1280-${scheme}`);
  await resize([390, 844, 2]);
  // ^ The owner's bubbles beside the manager's, with no tint on their right edge.
  await evaluate("[...document.querySelectorAll('.log .bubble[data-side=\"out\"]')].at(-1).scrollIntoView({ block: 'center' })");
  await shot(`owner-${scheme}`);
}
await evaluate("delete document.documentElement.dataset.scheme; [...document.querySelectorAll('.log .bubble, .log .status-line')].at(-1).scrollIntoView({ block: 'end' })");
await pause(6000);
await evaluate(`(() => { const input = document.querySelector('.composer input[type=file]'); const files = new DataTransfer();
  files.items.add(new File(['notes for the manager'], 'notes.txt', { type: 'text/plain' })); input.files = files.files;
  input.dispatchEvent(new Event('change', { bubbles: true })); })()`);
await until("document.querySelectorAll('.composer .chips li').length === 1 && !document.querySelector('.composer .chips [data-uploading]')", "the file did not upload in the manager chat", 100);
// A pasted screenshot attaches the same way; a text paste is left to the browser.
if (!(await pasteInto(".composer-field", "pasted words"))) await fail("a text paste was cancelled in the manager chat");
if (await pasteInto(".composer-field", "image")) await fail("a pasted image was left to the manager's text box");
await until("document.querySelectorAll('.composer .chips li').length === 2 && !document.querySelector('.composer .chips [data-uploading]')", "the pasted image did not upload in the manager chat", 100);
// ^ A second screenshot, a second later so its name differs: the message has two images, which
// the image viewer goes between.
await pause(1100);
if (await pasteInto(".composer-field", "image-2")) await fail("a second pasted image was left to the manager's text box");
await until("document.querySelectorAll('.composer .chips li').length === 3 && !document.querySelector('.composer .chips [data-uploading]')", "the second pasted image did not upload in the manager chat", 100);
// ^ An image shows as its thumbnail and another file as its name; each has its remove (×).
await until("[...document.querySelectorAll('.composer .chips img')].filter((image) => image.naturalWidth).length === 2", "the composer's image chips show no thumbnail");
const chips = await evaluate(`[...document.querySelectorAll('.composer .chips li')].map((node) => ({ image: node.querySelector('img')?.naturalWidth ?? 0,
  square: !node.querySelector('img') || node.querySelector('img').offsetWidth === node.querySelector('img').offsetHeight,
  name: node.querySelector('span')?.textContent ?? '', remove: node.querySelector('button.icon-button:has(.icon)')?.getAttribute('aria-label') ?? '',
  link: !!node.querySelector('.link-action') }))`);
if (chips.length !== 3 || !chips[0].name.startsWith("notes.txt") || chips[0].image || chips[0].remove !== "Remove notes.txt"
  || chips.slice(1).some((chip) => !chip.image || !chip.square || chip.name || !/^Remove pasted-\d{14}/.test(chip.remove)) || chips.some((chip) => chip.link)) await fail(`the composer's file chips read ${JSON.stringify(chips)}`);
await shot("manager-attach", ".composer-send");
// ^ The same card focused in both schemes (docs/design/web-polish.md); 1280 px follows the send: the files are the
// composer's own, so a change of layout drops them.
const attachShots = async (width) => {
  for (const scheme of ["dark", "light"]) { await inScheme(scheme); await evaluate("document.querySelector('.composer-field').focus()"); await shot(`manager-attach-${width}-${scheme}`, ".composer-send"); }
  await inScheme("dark");
};
await attachShots(390);
await typeInto(".composer-field", "Here are the notes");
await click(".composer-send");
const sentWithFile = "[...document.querySelectorAll('.log .bubble[data-side=out]')].some((node) => /Here are the notes/.test(node.textContent) && [...node.querySelectorAll('.attachments a')].some((link) => link.textContent.startsWith('notes.txt')) && [...node.querySelectorAll('.attachments img')].some((image) => /^pasted-\\d{14}\\.(png|jpg)$/.test(image.alt)))";
await until(`${sentWithFile} || !!document.querySelector('.composer .error')`, "the sent message shows no attachment", 100);
if (!(await evaluate(sentWithFile))) await fail(`the message with a file was not sent: ${await evaluate("document.querySelector('.composer .error')?.textContent ?? ''")}; bubbles ${JSON.stringify(await bubbles())}`);
if (await count(".composer .chips li")) await fail("the sent file stayed in the composer");
await resize([1280, 800, 1]);
await evaluate(`(() => { const input = document.querySelector('.composer input[type=file]'); const files = new DataTransfer();
  files.items.add(new File(['notes for the manager'], 'notes.txt', { type: 'text/plain' })); input.files = files.files;
  input.dispatchEvent(new Event('change', { bubbles: true })); })()`);
await pasteInto(".composer-field", "image");
await until("document.querySelectorAll('.composer .chips li').length === 2 && !document.querySelector('.composer .chips [data-uploading]')", "the files did not upload at 1280 px", 100);
await attachShots(1280);
await resize([390, 844, 2]);

const chatImages = ".log .bubble[data-side=out] .attachments a[data-view]";
await viewImages("chat-images", chatImages);

// A long text paste (over 2,000 characters or 30 lines) becomes a pasted-<time>.txt attachment, not
// text in the field; a short one stays the browser's. "Paste as text" puts it back in the field.
const longPaste = Array.from({ length: 60 }, (_, index) => `line ${index + 1} of a long pasted note, with words to fill it`).join("\n");
const shortPaste = "a short paste ".repeat(14);
if (!(await pasteInto(".composer-field", shortPaste))) await fail("a 200 character paste was cancelled in the manager chat");
await pause(300);
if (await count(".composer .chips li")) await fail("a 200 character paste became a file in the manager chat");
if (await pasteInto(".composer-field", longPaste)) await fail("a 3,000 character paste was left to the manager's text box");
await until("document.querySelectorAll('.composer .chips li').length === 1 && !document.querySelector('.composer .chips [data-uploading]')", "the long paste did not upload in the manager chat", 100);
const pastedChip = await evaluate(`({ field: document.querySelector('.composer-field').value, chip: document.querySelector('.composer .chips [data-pasted]')?.textContent ?? '',
  inline: [...document.querySelectorAll('.composer .chips button')].map((node) => node.textContent) })`);
if (pastedChip.field || pastedChip.chip !== "Pasted text · 60 lines · line 1 of a long pasted note, with words to fill it" || !pastedChip.inline.includes("Paste as text")) {
  await fail(`the pasted text chip reads ${JSON.stringify(pastedChip)}`);
}
await shot("manager-pasted-text", ".composer-send");
await click(".composer .chips .link-action");
await until("document.querySelector('.composer-field').value.length > 0 && !document.querySelector('.composer .chips li')", "Paste as text did not put the text back");
if ((await evaluate("document.querySelector('.composer-field').value")) !== longPaste) await fail("Paste as text changed the text");
await typeInto(".composer-field", "");
if (await pasteInto(".composer-field", longPaste)) await fail("the second long paste was left to the manager's text box");
await until("document.querySelectorAll('.composer .chips li').length === 1 && !document.querySelector('.composer .chips [data-uploading]')", "the second long paste did not upload", 100);
await click(".composer-send");
const pastedLink = "[...document.querySelectorAll('.log .bubble[data-side=out] .attachments a')].find((link) => /^pasted-\\d{14}\\.txt /.test(link.textContent))";
await until(`!!(${pastedLink}) || !!document.querySelector('.composer .error')`, "the sent pasted text shows no attachment", 100);
const sentText = await evaluate(`(${pastedLink})?.href ? fetch((${pastedLink}).href).then((response) => response.text()) : ''`);
if (sentText !== longPaste) await fail(`the attached file holds ${JSON.stringify(sentText.slice(0, 60))}, not the pasted text`);
if (await count(".composer .chips li")) await fail("the sent pasted text stayed in the composer");


// Reply on #7's item closes the sheet and quotes the item in the manager's composer
// (`> check <id>`) and leaves it open; the sent words close it as replied, are its note, and the
// manager gets them (docs/tasks.md "To check").
async function replyQuotesAndCloses(back) {
  const replyButton = "[...document.querySelectorAll('.check-list .check-item')].find((node) => node.querySelector('.task-chip').textContent.trim() === '#7').querySelector('.check-acts .check-act[title=\"Reply\"]')";
  await evaluate(`${replyButton}.click()`);
  await until("!document.querySelector('dialog.task-sheet[open]') && !!document.querySelector('.composer .reply-quote')", "Reply did not close the sheet and quote the item in the manager's composer");
  if (await evaluate("document.activeElement !== document.querySelector('.composer-field')")) await fail("Reply did not focus the composer");
  const quotedState = await evaluate(`fetch('api/tasks/${project}/checks').then((r) => r.json()).then((list) => list.items.find((item) => item.task === 7)?.state)`);
  if (quotedState !== "open") await fail(`Reply left #7's item ${quotedState} before the words were sent`);
  await typeInto(".composer-field", "the text is cut off");
  await click(".composer-send");
  await untilApi(`fetch('api/tasks/${project}/checks').then((r) => r.json()).then((list) => list.items.find((item) => item.task === 7)).then((item) => item?.state === 'replied' && item.note === 'the text is cut off')`, "the reply did not close #7's item as replied with its note", 30);
  await go(back);
  await until("document.querySelectorAll('dialog.task-sheet[open] .check-item').length === 2", "the replied item stayed in the list after the reply");
}

phase("To check: the reservoir's row opens the list; Fail closes th");
// --- To check: the reservoir's row opens the list; Fail closes the item and quotes it for the
// owner's note; Pass in a To check row changes its bubble in place; Skip closes the last without a verdict.
await go(chat);
await until("!!document.querySelector('.pill')", "the chat did not come back for To check");
await openReservoir("you");
// ^ A task's row in For you opens its thread, where its To check items are.
await evaluate(`${rowOf("#7")}.querySelector('.row-open').click()`);
await until("!!document.querySelector('dialog.task-sheet[open] .thread-page .check-bubble')", "#7's For you row did not open its thread");
await closeSheet("the thread of #7", chat);
// ^ A link to an item opens the sheet at it, scrolled to it and marked. The list and #8's
// capture are in the sheet before it moves, so it rises once and stays.
const itemOf2 = await evaluate(`fetch('api/tasks/${project}/checks').then((r) => r.json()).then((list) => list.open.find((item) => item.task === 2).id)`);
await sheetOpens("To check on a phone", async () => {
  await go(`${chat}/checks/${itemOf2}`);
  await until("document.querySelectorAll('dialog.task-sheet[open] .check-item').length === 3", "the To check list did not open at the item");
});
// ^ The scroll and the mark come a frame after the sheet shows: wait for them. An item with a
// capture can be taller than the sheet, so it is seen when it covers part of the view.
const seenItem = `(() => { const node = document.querySelector('dialog.task-sheet[open] .check-item[data-check=' + JSON.stringify(location.hash.split('/').at(-1)) + ']'), scroll = document.querySelector('dialog.task-sheet[open] .scroll').getBoundingClientRect(), box = node?.getBoundingClientRect();
  return { task: node?.querySelector('.task-chip')?.textContent.trim(), seen: !!box && box.top < scroll.bottom - 20 && box.bottom > scroll.top + 20 && node.hasAttribute('data-found') }; })()`;
await until(`${seenItem}.seen`, "the sheet did not scroll to the item its link names");
const atItem = await evaluate(seenItem);
if (!/^#2/.test(atItem.task ?? "")) await fail(`the link to #2's item opened the sheet at ${JSON.stringify(atItem)}`);
await closeSheet("the To check list", chat);
// ^ On a slow network the list and then its captures come late: the captures still load.
await send("Network.setCacheDisabled", { cacheDisabled: true });
await send("Network.emulateNetworkConditions", { offline: false, latency: 1500, downloadThroughput: -1, uploadThroughput: -1 });
await sheetOpens("To check on a slow network", () => go(`#/p/${project}/checks`));
await until("[...document.querySelectorAll('.check-list .check-capture img')].every((image) => image.complete && image.naturalWidth)", "the captures did not load on a slow network", 100);
await pause(500);
await send("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
await send("Network.setCacheDisabled", { cacheDisabled: false });
await closeSheet("the To check list on a slow network", chat);
await resize([1280, 800, 1]);
await sheetOpens("To check on a wide screen", () => go(`#/p/${project}/checks`));
await shot("to-check", ".composer-send");
// ^ An item is found by its task chip, not its place: #7's capture is an image, #8's a video.
const captureOf = async (task) => `.check-list .check-item[data-check=${JSON.stringify(await evaluate(`[...document.querySelectorAll('.check-list .check-item')].find((node) => node.querySelector('.task-chip')?.textContent.trim() === '#${task}')?.dataset.check ?? ''`))}] .check-capture`;
await viewImages("to-check", await captureOf(7), 1, true);
for (const href of await evaluate("[...document.querySelectorAll('.check-list .check-capture[data-video]')].map((link) => link.dataset.download)")) await savedCopy("the To check video", href);
await closeSheet("the wide To check list", chat);
await resize([390, 844, 2]);
await sheetOpens("To check opened again on a phone", () => go(`#/p/${project}/checks`));
const listed = await evaluate("[...document.querySelectorAll('.check-list .check-item')].map((node) => [node.querySelector('.task-chip').textContent.trim(), node.querySelector('.check-what').textContent, node.querySelector('.check-pass').textContent])");
if (JSON.stringify(listed) !== JSON.stringify([["#2", "open the file", "it has text"], ["#7", "open the file", "it has text"], ["#8", "open the file", "it has text"]])) await fail(`the To check list reads ${JSON.stringify(listed)}`);
if (await sheetState() !== "3 open") await fail(`the list's top row reads ${await sheetState()}`);
// ^ Each item says what its task did and where to look; #7's and #8's show their captures.
const context = await evaluate("[...document.querySelectorAll('.check-list .check-item')].map((node) => [(node.querySelector('.check-task')?.textContent ?? '').replace(node.querySelector('.task-chip').textContent, '').trim(), [...node.querySelectorAll('.check-facts > *')].map((line) => line.textContent).join('|')])");
if (!context.every(([did]) => did.startsWith("did: WORK")) || context.slice(1).some(([, facts]) => facts !== "Check|open the file|Look at|/#/x|Passes if|it has text") || context[0][1] !== "Check|open the file|Look at|a real device|Passes if|it has text") await fail(`the items' context reads ${JSON.stringify(context)}`);
await until("[...document.querySelectorAll('.check-list .check-capture img')].map((image) => image.naturalWidth).join() === '480,480'", "#7's and #8's captures did not load");
if (await count(".check-list .check-capture") !== 2) await fail("an item without a capture shows one");
await until("document.querySelector('dialog.task-sheet')?.getAnimations().length === 0", "the sheet kept moving");
await evaluate(`document.querySelectorAll('.check-list .check-item')[2].querySelector('.check-pass').append(' and the words of the page'.repeat(4))`);
// ^ On a phone the chip starts the item's title line, also under #2's long pass line. All passed is in the top bar.
const room = await evaluate(`(() => { const items = [...document.querySelectorAll('.check-list .check-item')]; const chip = items[0].querySelector('.task-chip');
  return { inline: chip.closest('p') === items[0].querySelector('.check-task'),
    all: !!document.querySelector('dialog.task-sheet header.bar .check-all'), intro: !!document.querySelector('.check-intro') }; })()`);
if (!room.inline || !room.all || room.intro) await fail(`the To check items are not laid out on a phone: ${JSON.stringify(room)}`);
// ^ #8's capture is a video (docs/web-client-tasks.md "To check"): its poster with a play mark,
// served with byte ranges for iPhone Safari, and the viewer plays it with controls, no autoplay.
const videoLink = await captureOf(8);
const clip = await evaluate(`(async () => { const link = document.querySelector('${videoLink}');
  const part = await fetch(link.href, { headers: { Range: 'bytes=0-99' } });
  return { video: link.hasAttribute('data-video'), poster: link.querySelector('img').src.endsWith('/poster'), play: !!link.querySelector('.check-play svg'),
    status: part.status, type: part.headers.get('content-type'), range: part.headers.get('content-range'), accept: part.headers.get('accept-ranges'),
    length: (await part.arrayBuffer()).byteLength }; })()`);
if (!clip.video || !clip.poster || !clip.play || clip.status !== 206 || clip.type !== "video/mp4" || !/^bytes 0-99\/\d+$/.test(clip.range || "")
  || clip.accept !== "bytes" || clip.length !== 100) await fail(`#8's video capture reads ${JSON.stringify(clip)}`);
await evaluate(`document.querySelector('${videoLink}').scrollIntoView({ block: 'nearest' })`);
const playAt = await evaluate(`(() => { const box = document.querySelector('${videoLink}').getBoundingClientRect(); return [Math.round(box.left + box.width / 2), Math.round(box.top + box.height / 2)]; })()`);
for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x: playAt[0], y: playAt[1], button: "left", clickCount: 1 });
const playing = "document.querySelector('dialog.viewer[open] .viewer-stage video')";
await until(`${playing}?.readyState >= 1 && !${playing}.hasAttribute('data-loading')`, "#8's video did not load its metadata in the viewer");
const player = await evaluate(`(() => { const video = ${playing}; return { controls: video.controls, inline: video.playsInline, preload: video.getAttribute('preload'), autoplay: video.autoplay,
  paused: video.paused, poster: video.poster.endsWith('/poster'), size: [video.videoWidth, video.videoHeight], zoom: !!document.querySelector('.viewer-zoom button') }; })()`);
if (!player.controls || !player.inline || player.preload !== "metadata" || player.autoplay || !player.paused || !player.poster
  || player.size.join() !== "160,90" || player.zoom) await fail(`#8's video in the viewer reads ${JSON.stringify(player)}`);
await until("document.querySelector('dialog.viewer').getAnimations({ subtree: true }).length === 0", "#8's video viewer kept moving");
await capture("to-check-video");
await key("Escape", 27);
await until("!document.querySelector('dialog.viewer') && !!document.querySelector('dialog.task-sheet[open]')", "Escape did not close the video viewer alone");
await shot("to-check", ".composer-send");
await viewImages("to-check", await captureOf(7), 1, true);
await replyQuotesAndCloses(`#/p/${project}/checks`);
await closeSheet("the To check list after a reply", chat);
// ^ Each To check item is also a bubble in the chat at the time it was added: its words, its
// capture (the image viewer opens it) and Reply, Fail and Pass; a decided one shows its result
// (docs/web-client-tasks.md "Project screen").
const checkBubbles = "[...document.querySelectorAll('.thread-page .log .check-bubble')]";
// ^ A task's To check items are bubbles in the task's thread (`task-<n>`, wsx-core `thread::group_checks`); the chat holds its
// one row, which says how many wait, and no bubble (docs/design/task-asks/README.md "A task's To check items are one thread").
const showEarlier = async () => { for (let n = 0; n < 10 && (await count(".log-earlier")); n++) await click(".log-earlier"); };
await showEarlier();
if (await count(".log .check-bubble")) await fail("the main chat still holds To check bubbles");
const openTaskThread = async (task) => {
  await go(`#/p/${project}/thread/task-${task}`);
  await until(`!!document.querySelector('dialog.task-sheet[open] .thread-page .check-bubble')`, `the thread of #${task} has no To check bubble`, 60);
};
const bubbleOf = (task) => `${checkBubbles}.find((node) => node.querySelector('.check-task .task-chip')?.textContent.trim() === '#${task}')`;
await openTaskThread(8);
await until(`(${bubbleOf(8)}?.querySelector('.check-capture img')?.naturalWidth ?? 0) > 0`, "#8's To check bubble did not load its capture", 100);
const open8 = await evaluate(`(() => { const open = ${bubbleOf(8)};
  return { tag: open?.querySelector('.bubble-tag')?.textContent, author: open?.querySelector('.bubble-author')?.textContent, image: open?.querySelector('.check-capture img')?.naturalWidth ?? 0,
    acts: [...(open?.querySelectorAll('.check-acts .check-act') ?? [])].map((node) => node.title) }; })()`);
if (open8.tag !== "To check" || open8.author !== "Atlas" || open8.image !== 480 || open8.acts.join() !== "Reply,Fail,Pass") await fail(`#8's To check bubble reads ${JSON.stringify(open8)}`);
await evaluate(`${bubbleOf(8)}.scrollIntoView({ block: 'center' })`);
await pause(300);
await shot("to-check-bubble", ".composer-send");
await closeSheet("the thread of #8", chat);
await openTaskThread(7);
await until(`/^Replied: the text is cut off$/.test(${bubbleOf(7)}?.querySelector('.check-state')?.textContent ?? '')`, "#7's To check bubble did not show its result", 100);
const failed7 = await evaluate(`(() => { const failed = ${bubbleOf(7)}; return { state: failed?.querySelector('.check-state')?.textContent ?? '', acts: failed?.querySelectorAll('.check-acts').length ?? -1 }; })()`);
if (failed7.state !== "Replied: the text is cut off" || failed7.acts !== 0) await fail(`#7's To check bubble reads ${JSON.stringify(failed7)}`);
// ^ Each bubble is its own set; #7's capture is an image (#8's is a video).
const bubbleKey = await evaluate(`${bubbleOf(7)}.dataset.key`);
await viewImages("to-check-bubble", `.thread-page .log .check-bubble[data-key=${JSON.stringify(bubbleKey)}] .check-capture`, 1, true);
await resize([1280, 800, 1]);
await until(`!!${bubbleOf(7)}`, "the wide thread has no To check bubble");
await evaluate(`${bubbleOf(7)}.scrollIntoView({ block: 'center' })`);
await pause(300);
await shot("to-check-bubble-wide", ".composer-send");
await resize([390, 844, 2]);
await until(`!!${bubbleOf(7)}`, "the thread has no To check bubble after the wide layout");
await closeSheet("the thread of #7", chat);
// ^ Pass in the thread: the bubble settles there.
await openTaskThread(8);
await until(`!!${bubbleOf(8)}?.querySelector('.check-act[title="Pass"]')`, "#8's bubble has no Pass");
await evaluate(`${bubbleOf(8)}.querySelector('.check-act[title="Pass"]').click()`);
await until(`(${bubbleOf(8)}?.querySelector('.check-state')?.textContent ?? '') === 'Passed' && !${bubbleOf(8)}.querySelector('.check-acts')`, "Pass in the thread did not settle the bubble", 60);
await closeSheet("the thread of #8", chat);
await untilApi(`fetch('api/tasks/${project}/checks').then((r) => r.json()).then((list) => list.items.filter((item) => item.state === 'open').length === 1)`, "Pass in the thread did not drop the To check count", 10);
await go(`#/p/${project}/checks`);
await until("document.querySelectorAll('dialog.task-sheet[open] .check-item').length === 1", "the item passed in the chat stayed in the list", 60);
// ^ Fail closes an item at once and opens nothing (docs/tasks.md "To check"). Its bubble shows "Failed" at once, and the count of the
// reservoir drops (the list is closed first: Fail is pressed on #2's bubble, which has no other way to show a result).
await closeSheet("the To check list", chat);
await openTaskThread(2);
await until(`!!${bubbleOf(2)}?.querySelector('.check-act[title="Fail"]')`, "#2's bubble has no Fail");
if (await evaluate(`${bubbleOf(2)}.querySelector('.check-act[title="Pass"]').getAttribute('aria-label')`) !== "Pass: open the file") await fail("Pass has no clear label");
await evaluate(`${bubbleOf(2)}.querySelector('.check-act[title="Fail"]').click()`);
await until(`(${bubbleOf(2)}?.querySelector('.check-state')?.textContent ?? '') === 'Failed' && !${bubbleOf(2)}.querySelector('.check-acts')`, "Fail in the bubble did not show Failed", 60);
await closeSheet("the thread of #2", chat);
await go(`#/p/${project}/checks`);
await until("(document.querySelector('dialog.task-sheet .empty')?.textContent ?? '') === 'Nothing to check.'", "the failed item stayed in the list", 60);
await shot("to-check-done");
await closeSheet("the To check list", chat);
await untilApi(`fetch('api/tasks/${project}/checks').then((r) => r.json()).then((list) => !list.items.some((item) => item.state === 'open'))`, "the lists still count items to check", 10);
// ^ With #4 and the fix task landed (a pending approval denied) only Running is left: the one
// pill, and its list's first row whole at the reservoir's top.
const onlyRunning = "document.querySelectorAll('.pill').length > 0 && [...document.querySelectorAll('.pill')].every((node) => ['tasks', 'routines', 'threads'].includes(node.dataset.kind))";
// ^ A Land that checks again clears the row, then brings it back: two seconds in a row, not a moment.
let runningSince = 0;
for (let attempt = 0; attempt < 600 && runningSince < 20; attempt++) {
  runningSince = (await evaluate(onlyRunning)) ? runningSince + 1 : 0;
  if (attempt % 40 === 0) {
    await evaluate("document.querySelector('.pill[data-kind=you]:not([aria-pressed=true])')?.click()");
    await pause(300);
    await evaluate("document.querySelector('.reservoir-scroll .need:not([data-leaving]) .need-action[title=Deny]')?.click()");
    await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => Promise.all(data.task_asks.filter((ask) => ask.kind === 'land')
      .map((ask) => fetch('api/tasks/${project}/t/' + ask.task + '/land', { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' }))))`);
  }
  await pause(100);
}
if (!(await evaluate(onlyRunning))) await fail(`Running is not the only task pill: ${await pillWords()}`);
await openReservoir("tasks");
await firstRowInside("with only running tasks");
await shot("reservoir-running-first", ".composer-send");
await closeReservoir();

phase("A deep link to a task opens the chat with the sheet over it;");
// --- A deep link to a task opens the chat with the sheet over it; Back closes the sheet, then
// the chat is the first entry, so the next Back leaves the page.
// ^ Through a blank page: a navigation that changes only the hash stays in this document.
await send("Page.navigate", { url: "about:blank" });
await until("location.href === 'about:blank'", "the blank page did not open");
await send("Page.navigate", { url: `${siteUrl}#/p/${project}/t/3` });
await until("!!document.querySelector('dialog.task-sheet[open] .story') && !!document.querySelector('.composer-field')", "a deep link did not open the chat with the sheet");
if (await evaluate("history.state?.depth") !== 1) await fail(`a deep link sits at depth ${await evaluate("JSON.stringify(history.state)")}`);
// One load reads the tasks once: no second `api/tasks`, and no read of the one project.
await pause(1000);
const taskReads = await evaluate(`performance.getEntriesByType('resource').map((entry) => new URL(entry.name).pathname).filter((path) => /\\/api\\/tasks(\\/\\d+)?$/.test(path))`);
if (taskReads.length !== 1 || !taskReads[0].endsWith("/api/tasks")) await fail(`a load read the tasks as ${JSON.stringify(taskReads)}`);
await evaluate("history.back()");
await until(`location.hash === ${JSON.stringify(chat)} && !document.querySelector('dialog.task-sheet')`, "Back after a deep link did not close the sheet");
// ^ The chat is the first entry: its Back replaces it with Home, no entry is added, and
// history.back() then leaves the page, as two history.back() calls from the deep link do.
// ^ A history.back() that leaves the page runs after the evaluate returns: a navigation during it
// closes the evaluate's context.
const deepLength = await evaluate("history.length");
await click(".manager > .bar > a.icon-button");
await until("location.hash === '#/' && !!document.querySelector('.home-row')", "Back on the first entry did not go to Home");
const deepHome = await evaluate("({ length: history.length, depth: history.state?.depth })");
if (deepHome.length !== deepLength || deepHome.depth !== 0) await fail(`Back on the first entry pushed: ${JSON.stringify(deepHome)}, was length ${deepLength}`);
await evaluate("setTimeout(() => history.back())");
await until("location.href === 'about:blank'", "history.back() after Back on the first entry did not leave the page");
await send("Page.navigate", { url: `${siteUrl}#/p/${project}/t/3` });
await until("!!document.querySelector('dialog.task-sheet[open] .story') && !!document.querySelector('.composer-field')", "the deep link did not open again");
// ^ A done task's top row holds its title and stage word, not its model too.
if (await count("dialog.task-sheet .bar .bar-model")) await fail("a done task's top row shows its model");
await evaluate("history.back()");
await until(`location.hash === ${JSON.stringify(chat)} && !document.querySelector('dialog.task-sheet')`, async () => `history.back() after the deep link did not close the sheet: ${await evaluate("JSON.stringify({ hash: location.hash, state: history.state, sheets: document.querySelectorAll('dialog.task-sheet').length })")}`);
await evaluate("setTimeout(() => history.back())");
await until("location.href === 'about:blank'", "a second history.back() after the deep link did not leave the page");
await send("Page.navigate", { url: `${siteUrl}#/` });
await until("!!document.querySelector('.home-row')", "the page did not open again on Home");

phase("Back in a top row or a sheet and the system's swipe back (hi");
// --- Back in a top row or a sheet and the system's swipe back (history.back()) lead to the same
// place with the same scroll (docs/web-client.md "Screens"): each screen opens the normal way
// twice, left once by its Back and once by history.back(). A list's scroll comes back too.
// ^ Short enough that Home's seven rows scroll.
await resize([390, 400, 2]);
const where = () => evaluate("JSON.stringify({ hash: location.hash, length: history.length, depth: history.state?.depth, scroll: [...document.querySelectorAll('#main > .page > .scroll, #main .log')].map((node) => Math.round(node.scrollTop)) })");
// ^ What grew a chat's log between two reads of its place: its height and rows, the last row's key and the tray.
const logState = () => evaluate("JSON.stringify((() => { const log = document.querySelector('.log'); if (!log) return null; const rows = [...log.children]; return { height: log.scrollHeight, client: log.clientHeight, rows: rows.length, last: rows.at(-1)?.textContent.slice(0, 80), lastHeight: rows.at(-1)?.getBoundingClientRect().height, pad: getComputedStyle(log).paddingBottom, composer: document.querySelector('.composer')?.getBoundingClientRect().height }; })())");
const topBack = "#main > .page > .bar > a.icon-button";
const sheetBack = "dialog.task-sheet[open] .bar button[aria-label='Back to the chat']";
async function sameBack(name, open, back) {
  // ^ A chat left within 80 px of its end is at its end for the page (it keeps no place, lib.js `keep`) and opens at the end: the reader goes to the exact end first, so the scroll compared is a place the page keeps.
  if (await count(".log")) {
    await evaluate("(() => { const log = document.querySelector('.log'); log.scrollTop = log.scrollHeight; })()");
    await until(atEnd, async () => `${name}: the chat did not go to its end before Back: ${await endState()}`);
  }
  await pause(400);
  const before = await where();
  const beforeLog = await logState();
  // ^ The screen left stays as a forward entry, so history.length is compared between the two
  // ways only, and the place (hash, depth, scroll) also with the start.
  const place = (json) => JSON.stringify({ ...JSON.parse(json), length: undefined });
  let byBack;
  for (const how of ["Back", "history.back()"]) {
    await open();
    await pause(400);
    if (how === "Back") await click(back);
    else await evaluate("history.back()");
    await until(`location.hash === ${JSON.stringify(JSON.parse(before).hash)} && !document.querySelector('dialog.task-sheet')`, `${name}: ${how} did not return`);
    await pause(400);
    const after = await where();
    if (place(after) !== place(before)) await fail(`${name}: after ${how} the page is ${after}, was ${before}; the log was ${beforeLog}, is ${await logState()}`);
    if (byBack && after !== byBack) await fail(`${name}: history.back() leads to ${after}, Back to ${byBack}`);
    byBack ??= after;
  }
}
const opens = (selector, ready, what) => async () => {
  await click(selector);
  await until(ready, `${what} did not open`);
};
const fromMenu = (selector, ready, what) => async () => {
  await click(".manager > .bar .more-button");
  await opens(`.more-menu ${selector}`, ready, what)();
};
await evaluate("document.querySelector('#main > .page > .scroll').scrollTop = 120");
if (!(JSON.parse(await where()).scroll[0] > 0)) await fail("Home does not scroll at 390 × 400: the scroll place is not checked");
await sameBack("a project's chat", opens(`a.home-row[href="${chat}"]`, "!!document.querySelector('.composer-field')", "the chat"), topBack);
await go(chat);
await until("!!document.querySelector('.composer-field')", "the chat did not open");
const sheetOpen = (part) => `!!document.querySelector('dialog.task-sheet[open]') && location.hash.startsWith(${JSON.stringify(chat + part)})`;
await sameBack("the overview", async () => { await tool("Overview"); await until(sheetOpen("/page"), "the overview did not open"); }, sheetBack);
await sameBack("the task sheet", opens(`.log a.task-chip[href^="${chat}/task/"]`, sheetOpen("/task/"), "the task sheet"), sheetBack);
await sameBack("the usage sheet", fromMenu(`a[href="${chat}/usage"]`, sheetOpen("/usage"), "the usage sheet"), sheetBack);
await sameBack("the project's sessions", fromMenu(`a[href="${repoBase}/sessions"]`, "!!document.querySelector('#main .worktree')", "the project's sessions"), topBack);
await go("#/sessions");
await until("[...document.querySelectorAll('a[href*=\"#/s/\"]')].some((node) => node.textContent.includes('old chat'))", "the inbox does not list old chat");
const oldChat = await evaluate("[...document.querySelectorAll('a[href*=\"#/s/\"]')].find((node) => node.textContent.includes('old chat')).getAttribute('href')");
await sameBack("a session", opens(`a[href="${oldChat}"]`, "!!document.querySelector('.session .bar')", "the session"), topBack);
// ^ Tabs and Settings sections replace the entry: Back leaves the section, not the taps.
await go(chat);
await until("!!document.querySelector('.composer-field')", "the chat did not open");
await go("#/");
await until("!!document.querySelector('.tabbar')", "Home has no tab bar");
const tabbed = await evaluate("({ length: history.length, depth: history.state?.depth })");
for (const href of ["#/sessions", "#/settings", "#/"]) {
  await click(`.tabbar a[href="${href}"]`);
  await until(`location.hash === ${JSON.stringify(href)}`, `the ${href} tab did not open`);
}
await click('.tabbar a[href="#/settings"]');
await until("!!document.querySelector('.subtabs')", "Settings has no sections");
await click('.subtabs a[href="#/settings/ui"]');
await until("location.hash === '#/settings/ui'", "the UI section did not open");
const afterTabs = await evaluate("({ length: history.length, depth: history.state?.depth })");
if (JSON.stringify(afterTabs) !== JSON.stringify(tabbed)) await fail(`tab and section taps added entries: ${JSON.stringify(afterTabs)}, was ${JSON.stringify(tabbed)}`);
await evaluate("history.back()");
await until(`location.hash === ${JSON.stringify(chat)}`, "history.back() after the tabs did not leave the section");

phase("A task that waits for the owner's answer: in plans' chat its");
// --- A task that waits for the owner's answer: in plans' chat its manager reads "plans" and
// ui's chat "ui". #1's reservoir row with Answer, whose chip opens its sheet: the story asks for
// the answer, the field says so, and the answer is a bubble; then the list cleared one row
// after another: Land #2, Land #1, and then no reservoir with the focus on the composer.
await resize([390, 844, 2]);
// ^ The Back phase above ends at 390x400.
const plans = Number(plansArg);
const plansChat = `#/c/${await homeOf(plans)}`;
await go(plansChat);
await until("!!document.querySelector('.pill')", "plans has no reservoir");
await until("document.querySelectorAll('.log .bubble').length >= 2 && !!document.querySelector('.log [data-talk]')", "plans' chat shows no managers' bubbles or talk", 30);
const plansAuthors = await bubbles();
// ^ A bubble's time shows once per run of one sender's bubbles in the same minute, whatever lines lie between them.
const timeRuns = await evaluate(`(() => { const all = [...document.querySelectorAll('.log .bubble:not(.check-bubble)')]; const minute = (node) => Math.floor(Number(node.dataset.at) / 60000);
  return all.slice(0, -1).filter((node, at) => node.querySelector('.bubble-time') && node.dataset.at && all[at + 1].dataset.at && all[at + 1].dataset.speaker === node.dataset.speaker
    && all[at + 1].dataset.peer === node.dataset.peer && minute(all[at + 1]) === minute(node)).map((node) => node.dataset.key); })()`);
if (timeRuns.length) await fail(`a time shows under a bubble that the next one of its sender in the same minute follows: ${timeRuns}`);
// ^ plans' manager has no name of its own: its bubbles keep no author line (the top row names plans); ui's chat is a peer, named by its chat name `ui` (not the manager's shown name "Atlas").
// A message of ui's chat is no bubble: it and plans' own are muted rows, "Talked to ui", that name their writers when they open.
// ^ The rows come from the route: a run of muted rows folds on the page, closed, so its Talk rows are not drawn.
const plansTalk = (await chatRows(plans)).filter((row) => row.kind === 'talk' && row.tag === 'Talked to ui').flatMap((row) => row.said.map((one) => one.name));
// ^ The writers are the chats' agents, by their own names: ui's lead is Atlas (`tasks.lead.name`), plans' a picked word.
const plansLead = await evaluate(`fetch('api/tasks/${plans}/chat').then((r) => r.json()).then((data) => data.manager.name)`);
if (!plansTalk.includes("Atlas") || !plansTalk.includes(plansLead) || plansTalk.includes("ui") || plansAuthors.some(({ author }) => author === "ui" || author === "plans" || (author && author !== plansLead))) await fail(`plans' managers read ${JSON.stringify({ plansAuthors, plansTalk })}`);
// ^ An empty `sent` and a `-` reply in plans' older log are no bubbles: no bubble says nothing.
const emptyBubbles = plansAuthors.filter(({ tag, text }) => ["", "-"].includes(text.slice(tag.length).trim()));
if (emptyBubbles.length) await fail(`plans' chat shows bubbles that say nothing: ${JSON.stringify(emptyBubbles)}`);
// ^ plans' older log (test-web-client.py): six events with quiet replies fold into one row, the
// tasks once each with their newest words and the count of rows it hides; the last event and its
// reply stay under it. The owner's message ends the run: the one event after it does not fold.
const foldRow = "[...document.querySelectorAll('.log > .fold')].find((node) => /#89/.test(node.textContent))";
await until(`!!${foldRow}`, "plans' run of events did not fold", 30);
const foldSeen = async () => evaluate(`(() => { const fold = ${foldRow}; const toggle = fold.querySelector('.fold-toggle');
  const after = (node) => node.nextElementSibling?.textContent.trim();
  const words = (node) => { const copy = node.cloneNode(true); copy.querySelectorAll('.visually-hidden').forEach((hidden) => hidden.remove()); return copy.textContent; };
  return { chips: [...toggle.querySelectorAll('.fold-chip')].map(words), plain: [...toggle.querySelectorAll('.fold-chip')].every((node) => node.firstElementChild?.classList.contains('task-chip')),
    count: toggle.querySelector('.fold-count').textContent, open: toggle.getAttribute('aria-expanded'), inside: [...fold.querySelectorAll('.status-line, .reply-text')].map((node) => node.textContent),
    next: [after(fold), after(fold.nextElementSibling)], hidden: [...document.querySelectorAll('.log > .reply-line, .log > .status-line')].some((node) => /Landing #89|^#89 ready/.test(node.textContent)),
    short: [...document.querySelectorAll('.log > .status-line')].some((node) => node.textContent === '#92 ready') && [...document.querySelectorAll('.log > .reply-line')].some((node) => /Landing #92/.test(node.textContent)) }; })()`);
let folding = await foldSeen();
// ^ The fold names only the rows it hides, with the chip the chat uses everywhere. A task's lines are one, its newest
// (docs/tasks.md, threads): #89, #91 and #88 each keep their "done" line, and #88's stays under the fold, so the fold hides
// 7 rows: the six quiet replies but the last, and the lines of #89 and #91.
if (JSON.stringify(folding.chips) !== JSON.stringify(["#89 done", "#91 done"]) || !folding.plain || folding.count !== "7 updates" || folding.open !== "false"
  || folding.inside.length || folding.hidden || folding.next[0] !== "#88 done" || !/#88 is on main/.test(folding.next[1] ?? "") || !folding.short) await fail(`plans' folded run reads ${JSON.stringify(folding)}`);
// ^ The usage limit's pause and resume are muted wsx lines with the manager's name, between the owner's
// message and the reply it held, never a bubble or under the name as a reply.
const limitSeen = await evaluate(`(() => { const log = [...document.querySelectorAll('.log > *')]; const at = log.findIndex((node) => node.textContent.trim() === '${plansLead} paused: usage limit, resumes at 07:45');
  return { at, resumed: log[at + 1]?.textContent.trim(), tone: at < 0 ? '' : log[at].className, before: log[at - 1]?.textContent.trim().slice(0, 12), after: log[at + 2]?.textContent.trim().slice(0, 12) }; })()`);
if (limitSeen.at < 0 || limitSeen.resumed !== `${plansLead} resumed` || limitSeen.tone !== "status-line" || !/Thanks/.test(limitSeen.before) || !/Noted/.test(limitSeen.after)) await fail(`plans' limit rows read ${JSON.stringify(limitSeen)}`);
// ^ A long reply stored as quiet (a table and a list after an event) is a whole bubble.
const longQuiet = await evaluate("({ bubble: [...document.querySelectorAll('.log .bubble')].some((node) => /Release notes are ready/.test(node.textContent) && !!node.querySelector('table')), line: [...document.querySelectorAll('.reply-line')].some((node) => /Release notes are ready/.test(node.textContent)) })");
if (!longQuiet.bubble || longQuiet.line) await fail(`a long reply to events reads ${JSON.stringify(longQuiet)}`);
// ^ A short reply to an event is a muted line; its marks are wsx's facts, drawn as the chips the lists use: the `#92` link to the task and the `ready` status chip in its tone.
const markLine = await evaluate(`(() => { const line = [...document.querySelectorAll('.reply-line')].find((node) => /Landing #92/.test(node.textContent)); const token = line?.querySelector('.reply-tokens .token');
  return { link: token?.querySelector('a.task-chip')?.textContent.trim(), href: token?.querySelector('a.task-chip')?.getAttribute('href') ?? '', state: token?.querySelector('.state-chip')?.textContent.trim(), tone: token?.querySelector('.state-chip')?.dataset.tone, chips: token?.querySelectorAll('.state-chip').length }; })()`);
if (!/#92$/.test(markLine.link ?? "") || !/92/.test(markLine.href) || markLine.state !== "ready" || markLine.tone !== "attention" || markLine.chips !== 1) await fail(`the muted reply to #92 reads ${JSON.stringify(markLine)}`);
await evaluate(`${foldRow}.scrollIntoView({ block: 'center' })`);
await shot("fold-closed");
await evaluate(`${foldRow}.querySelector('.fold-toggle').click()`);
await until(`${foldRow}.querySelector('.fold-toggle').getAttribute('aria-expanded') === 'true'`, "a tap did not open the folded run");
// ^ The number on the toggle is the number of rows the fold opens (wait on both: the rows mount after the toggle flips).
await until(`(() => { const fold = ${foldRow}; const rows = fold.querySelectorAll('.status-line, .reply-text').length; return rows > 0 && Number(fold.querySelector('.fold-count').textContent.match(/\\d+/)?.[0]) === rows; })()`, "the number on the fold's toggle is not the number of rows it opened", 30);
folding = await foldSeen();
if (folding.inside.length !== 7 || folding.inside[0] !== "Landing #89." || folding.inside[1] !== "#89 done" || folding.inside[3] !== "I'm landing #91. More" || folding.count !== "Hide 7 updates") await fail(`plans' open run reads ${JSON.stringify(folding)}`);
await evaluate(`${foldRow}.scrollIntoView({ block: 'start' })`);
await shot("fold-open");
await evaluate(`${foldRow}.querySelector('.fold-toggle').click()`);
await until(`${foldRow}.querySelector('.fold-toggle').getAttribute('aria-expanded') === 'false' && !${foldRow}.querySelector('.status-line')`, "a second tap did not fold the run");
phase("A long chat's render (docs/web-client-chat.md Long chats): p");
// --- A long chat's render (docs/web-client-chat.md "Long chats"): plans' log holds 3,000 older
// messages with markdown and chips. At 390 px with the CPU slowed 4x, a read that brings no new
// message (the event a change sends) is timed on the main thread; it renders no bubble again. The
// rows and the page's elements are counted with the newest rows shown, while a find shows every
// row, and back at the end after the find closed, where the log keeps its newest rows again.
await send("Performance.enable");
const moduleUrl = (name) => `new URL('${name}', document.querySelector('script[type=module]').src)`;
await evaluate(`(async () => { const { options } = await import(${moduleUrl("preact.js")});
  // ^ Preact's render hook (\`options._render\`, \`__r\` in its build) runs for each component it renders, not for one it skips.
  const before = options.__r; window.wsxRenders = 0;
  options.__r = (vnode) => { if (vnode.type?.name === 'Bubble') window.wsxRenders += 1; before?.(vnode); }; })()`);
const renderCost = async (label) => {
  const busy = async () => (await send("Performance.getMetrics")).metrics.find((item) => item.name === "TaskDuration").value;
  await send("Emulation.setCPUThrottlingRate", { rate: 4 });
  const start = await busy();
  await evaluate(`(async () => { window.wsxRenders = 0; performance.clearResourceTimings();
    const { events } = await import(${moduleUrl("store.js")});
    events.dispatchEvent(new CustomEvent('manager', { detail: {} }));
    for (let n = 0; n < 500 && !performance.getEntriesByType('resource').some((entry) => /\\/chat(\\?|$)/.test(entry.name)); n++) await new Promise((done) => setTimeout(done, 20));
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))); })()`);
  const ms = Math.round(((await busy()) - start) * 1000);
  await send("Emulation.setCPUThrottlingRate", { rate: 1 });
  const seen = await evaluate("({ rows: document.querySelector('.log').children.length, named: document.querySelectorAll('.log > [data-key]').length, nodes: document.getElementsByTagName('*').length, renders: window.wsxRenders })");
  const line = { label, ms, ...seen };
  fs.appendFileSync(path.join(captures, "render.txt"), `${JSON.stringify(line)}\n`);
  return line;
};
const costs = [await renderCost("newest rows")];
phase("Find (docs/web-client-chat.md Find): the header's icon opens");
// --- Find (docs/web-client-chat.md "Find"): the header's icon opens the bar and loads the whole
// chat; "quasar" is only in plans' 1st and 4th older turns, past the newest 400 entries
// (test-web-client.py). It starts at the newer match; Previous goes to the older one, Next back.
if (await evaluate("!document.querySelector('.bar-tools [aria-label=\"Find in chat\"]')")) await fail("the header has no Find");
if (await evaluate("[...document.querySelectorAll('.log .bubble')].some((node) => /quasar/i.test(node.textContent))")) await fail("the oldest turns show before a find");
await tool("Find in chat");
await until("document.activeElement === document.querySelector('.find-field')", "the find bar did not open with its field focused");
await typeInto(".find-field", "QUASAR");
const found = () => evaluate(`(() => { const current = CSS.highlights.get('find-current'); const range = current && [...current][0];
  const node = range?.startContainer.parentElement; const log = document.querySelector('.log').getBoundingClientRect(); const box = node?.getBoundingClientRect();
  return { count: document.querySelector('.find-count').textContent, marks: CSS.highlights.get('find')?.size ?? 0, text: range?.toString(),
    bubble: node?.closest('.bubble')?.textContent ?? '', shown: !!box && box.top >= log.top && box.bottom <= log.bottom }; })()`);
await until("document.querySelector('.find-count').textContent === '2/2'", "the find did not count 2/2 over the whole chat", 30);
costs.push(await renderCost("find open"));
let seen = await found();
if (seen.marks !== 2 || seen.text !== "quasar" || !/notes are in docs/.test(seen.bubble) || !seen.shown) await fail(`the newest match reads ${JSON.stringify(seen)}`);
await shot("find");
await evaluate("document.querySelector('.find button[aria-label=\"Previous match\"]').click()");
await until("document.querySelector('.find-count').textContent === '1/2'", "Previous did not move to the older match");
seen = await found();
if (seen.text !== "Quasar" || !/Where did the Quasar notes go/.test(seen.bubble) || !seen.shown) await fail(`the older match reads ${JSON.stringify(seen)}`);
await evaluate("document.querySelector('.find button[aria-label=\"Next match\"]').click()");
await until("document.querySelector('.find-count').textContent === '2/2'", "Next did not move back to the newer match");
await evaluate("document.querySelector('.find-field').focus()");
await key("Escape", 27);
await until("!document.querySelector('.find') && !CSS.highlights.has('find') && !CSS.highlights.has('find-current')", "Esc did not close the find and clear its marks");
await evaluate("document.querySelector('.log').scrollTop = document.querySelector('.log').scrollHeight");
await until("!document.querySelector('.jump')", "the long chat did not reach its end after the find");
await pause(300);
costs.push(await renderCost("at the end after a find"));
console.log(`long chat render at 390 px, CPU 4x: ${costs.map((cost) => `${cost.label} ${cost.ms} ms, ${cost.named} rows, ${cost.nodes} elements, ${cost.renders} bubbles rendered`).join("; ")}`);
const costly = costs.filter((cost) => cost.renders > 0 || (cost.label === "at the end after a find" && cost.named > 60));
if (costly.length) await fail(`a read with no new message rendered bubbles again, or the log kept more than its newest 60 rows: ${JSON.stringify(costs)}`);
phase("Questions (docs/tasks.md Questions under Manager): plans' lo");
// --- Questions (docs/tasks.md "Questions" under "Chat host"): plans' log asked four times and the
// owner answered some (test-web-client.py); the plain owner messages since answered more, so plans
// is asked once more here. Each open question waits in the reservoir with Reply and Dismiss; a
// dismiss clears only that one: its row, its bubble's border and the overview's `asks`, which
// Home's accent reads.
// ^ The find above left the whole log among the rows (docs/web-client-chat.md "Find"), the old
// questions with them; the chat read anew shows only its newest part.
await go("#/");
await go(plansChat);
await until("!!document.querySelector('.log .bubble') && !document.querySelector('.find')", "plans' chat did not come back after the find");
const plansAsks = () => evaluate(`fetch('api/tasks/${plansArg}').then((r) => r.json()).then((data) => data.asks)`);
// ^ The fake manager answers ASK with "Should I land it now?" (scripts/fake-claude-stream.py).
await evaluate(`fetch('api/tasks/${plansArg}/say', { method: 'POST', headers: { 'content-type': 'application/json' }, body: ${JSON.stringify(JSON.stringify({ text: "ASK" }))} })`);
await untilApi(`fetch('api/tasks/${plansArg}').then((r) => r.json()).then((data) => data.asks.some((ask) => ask.quote.includes('Should I land it now?')))`, "plans' manager did not ask", 30);
const openAsks = await plansAsks();
const plansQuestion = openAsks.find((ask) => ask.quote.includes("Should I land it now?"));
if (openAsks.some((ask) => ask !== plansQuestion && !["Should the fold keep five rows?", "Can #92 wait for Monday?"].includes(ask.quote))) await fail(`plans' open questions read ${JSON.stringify(openAsks)}`);
const question = plansQuestion.quote;
await openReservoir();
await until(`!!${rowOf(question)}`, "an open question has no reservoir row");
const questionRow = (await rows()).find((row) => row[1] === question);
if (questionRow[2] !== "Asks you" || questionRow[3] !== "Dismiss+Reply") await fail(`the question's row reads ${JSON.stringify(questionRow)}`);
await shot("question-row");
// ^ A tap on a question's label opens its thread (docs/design/task-threads.md: an ask is a thread from the start;
// beside the chat when wide, over it on a phone): the question's bubble is in the thread's log, and Back returns to the
// chat. plans' first question is older than the rows the page loads (test-web-client.py).
const oldQuestion = openAsks.find((ask) => ask.quote === "Should the fold keep five rows?");
if (!oldQuestion) await fail(`plans' open questions read ${JSON.stringify(openAsks)}`);
// ^ The node is in the log and its box inside the log's box.
const inLog = (selector) => `(() => { const node = document.querySelector(${JSON.stringify(selector)}); if (!node) return false;
  const log = document.querySelector('.log').getBoundingClientRect(), at = node.getBoundingClientRect(); return at.top >= log.top && at.bottom <= log.bottom; })()`;
const threadOf = (id) => `location.hash.endsWith('/thread/reply-${id}') && !!document.querySelector('.thread-page .log [data-key="reply-${id}"]')`;
// ^ A question older than the rows the page loads has its thread open all the same, and its sheet says the thread is not in the part read.
const threadOld = (id) => `location.hash.endsWith('/thread/reply-${id}') && /not in the part of the chat that is read/.test(document.querySelector('.thread-page .log')?.innerText ?? '')`;
const leaveThread = async (words) => {
  await click('.thread-page button[aria-label="Back to the chat"]');
  await until("!document.querySelector('.thread-page')", `Back did not leave the thread of ${words}`, 50);
  await openReservoir();
};
for (const ask of [oldQuestion, plansQuestion]) {
  await evaluate(`${rowOf(ask.quote)}.querySelector('button.row-open').click()`);
  await until(ask === oldQuestion ? threadOld(ask.id) : threadOf(ask.id), async () => `a tap on the question "${ask.quote}" did not open its thread: ${await evaluate("JSON.stringify([location.hash, document.querySelector('.thread-page .log')?.innerText.slice(0, 200)])")}`, 50);
  if (ask === plansQuestion) await shot("question-shown");
  await leaveThread(ask.quote);
  if (!(await rows()).some((row) => row[1] === ask.quote && row[3] === "Dismiss+Reply")) await fail(`the tap on "${ask.quote}" changed its row`);
}
// ^ Reply opens the same thread, with its own composer: a message written there quotes the question, which is fixed and not shown.
await evaluate(`${rowOf(question)}.querySelector('.need-action[title="Reply"]').click()`);
await until(`${threadOf(plansQuestion.id)} && !!document.querySelector('.thread-page .composer-field')`, "Reply did not open the question's thread with its own composer");
await leaveThread(question);
await openReservoir();
await evaluate(`${rowOf(question)}.querySelector('.need-action[title="Dismiss"]').click()`);
await until(`!${rowOf(question)}`, "Dismiss did not clear the question's row", 100);
const left = await plansAsks();
if (left.some((ask) => ask.id === plansQuestion.id) || left.length !== openAsks.length - 1) await fail(`after a dismiss plans asks ${JSON.stringify(left)}`);
const chatAsks = await evaluate(`fetch('api/tasks/${plansArg}/chat').then((r) => r.json()).then((data) => data.asks)`);
if (JSON.stringify(chatAsks) !== JSON.stringify(left.map((ask) => ask.id))) await fail(`the chat's asks ${JSON.stringify(chatAsks)} differ from the overview's ${JSON.stringify(left)}`);
await until(`!document.querySelector('.log [data-key="reply-${plansQuestion.id}"][data-asks], .log [data-key="reply-${plansQuestion.id}"] [data-asks]')`, "the dismissed question's bubble keeps its border");
// ^ A message written in a thread stays there with the lead's answer; Home's row names the thread of that answer and opens it. Read there, it keeps no dot and no place in Threads.
await go(`${plansChat}/thread/reply-${plansQuestion.id}`);
const mainSaid = "[...document.querySelectorAll('.log:not(.thread-log) .bubble')].filter((node) => node.textContent.includes('from the thread')).length";
await typeInto(".thread-page .composer-field", "SLOW STATUS from the thread");
await click(".thread-page .composer-send");
await until("document.querySelector('.thread-page .composer-field').value === ''", "the thread's message was not sent");
await go("#/");
await until(`document.querySelector('.row[data-key="${plans}"] .row-context')?.textContent.trim().startsWith('in thread:')`, "Home's row does not name the thread of the answer", 300);
await click(`.row[data-key="${plans}"] a`);
await until(`location.hash.endsWith('/thread/reply-${plansQuestion.id}') && [...document.querySelectorAll('.thread-log .bubble')].some((node) => node.textContent.includes('open:'))`, "Home's row did not open the thread with the answer", 100);
if (await evaluate(mainSaid)) await fail("a message written in a thread shows in the main chat");
await go(plansChat);
await until(`(() => { const bar = document.querySelector('.log:not(.thread-log) [data-key="reply-${plansQuestion.id}"] .thread-bar'); return !!bar && !('unread' in bar.dataset); })()`, "a thread read here keeps its unread dot", 100);
await until(`(() => { const list = document.querySelector('.reservoir-list[aria-label=Threads]'), pill = document.querySelector('.pill[data-kind=threads]'); if (!list) { pill?.click(); return false; } const gone = !list.querySelector('[data-key="reply-${plansQuestion.id}"]'); if (gone) pill.click(); return gone; })()`, "a thread read here is still counted in Threads", 50);
phase("A tap on a quote whose message is not among the rows (docs/w");
// --- A tap on a quote whose message is not among the rows (docs/web-client-chat.md "Replies"):
// plans' first older turn (message 5001, test-web-client.py) is past the rows the page holds, so
// the manager's quote of it opens the chat around that message, marked, and Back to newest returns.
// (After the questions: this plain owner message would answer the newest open one.)
await evaluate(`fetch('api/tasks/${plansArg}/say', { method: 'POST', headers: { 'content-type': 'application/json' }, body: ${JSON.stringify(JSON.stringify({ text: "QUOTE 5001 about the notes" }))} })`);
const oldQuote = "[...document.querySelectorAll('.log .bubble[data-side=in] button.quote')].at(-1)";
await until(`${oldQuote}?.textContent === 'Where did the Quasar notes go?' && !document.querySelector('.log .typing')`, "the manager's quote of the oldest turn did not show", 120);
if (await evaluate("!!document.querySelector('.log > [data-id=\"5001\"]')")) await fail("message 5001 is among the rows before the tap");
await evaluate(`${oldQuote}.click()`);
await until("!!document.querySelector('.log > [data-id=\"5001\"][data-found]')", "a tap on the quote of a message outside the rows did not open the chat there, marked", 60);
const around = await evaluate(`(() => {
  return { shown: ${inLog('.log > [data-id="5001"]')}, note: document.querySelector('.note.around')?.textContent ?? '', text: document.querySelector('.log > [data-id="5001"]').textContent }; })()`);
if (!around.shown || !/earlier part/.test(around.note) || !/Where did the Quasar notes go/.test(around.text)) await fail(`the chat opened around the quoted message reads ${JSON.stringify(around)}`);
await shot("quote-around");
await click(".note.around button");
await until("!document.querySelector('.note.around') && [...document.querySelectorAll('.log .bubble')].some((node) => node.textContent.includes('about the notes'))", "Back to newest did not return to the newest part", 60);
await openReservoir();
await until(`!!${rowOf("#1")}`, "the waiting task has no reservoir row");
const waitRow = (await rows()).find((row) => row[0] === "#1");
if (!waitRow[1] || waitRow[3] !== "") await fail(`the waiting row reads ${JSON.stringify(waitRow)}`);
await evaluate(`${rowOf("#1")}.querySelector('.row-open').click()`);
await until("!!document.querySelector('dialog.task-sheet[open] .thread-page .ask-bubble')", "the waiting row did not open its thread with the ask");
await shot("waiting-thread", ".composer-send");
await closeSheet("the waiting thread", plansChat);
await go(`${plansChat}/task/1`);
await until("!!document.querySelector('dialog.task-sheet[open] .story')", "the waiting task's sheet did not open");
told = await story();
if (!told.ask || told.next !== "Answer its chat; the worker goes on then.") await fail(`the top of a waiting task reads ${JSON.stringify(told)}`);
await shot("waiting-sheet", ".composer-send");
await resize([1280, 800, 1]);
await until("!!document.querySelector('dialog.task-sheet[open] .task-next button[aria-label^=\"Answer #1\"]')", "the waiting sheet has no Answer at 1280 px");
await buttonRoom("the waiting sheet");
await shot("waiting-sheet", ".composer-send");
await resize([390, 844, 2]);
await until("!!document.querySelector('dialog.task-sheet[open] .task-next button[aria-label^=\"Answer #1\"]')", "the waiting sheet has no Answer at 390 px");
await buttonRoom("the waiting sheet");
// ^ The sheet's Answer closes the sheet over the chat and puts the mention into the composer. The
// manager relays it, and the message shows read-only in the sheet's Messages fold.
// ^ All of it inside the tap, read in the same task: a phone raises the keyboard only for a focus
// made there (docs/web-client-tasks.md "Task sheet").
const inTap = await evaluate(`(() => {
  document.querySelector('.task-next button[aria-label^="Answer #1"]').click();
  const field = document.querySelector('.composer-field');
  return { open: document.querySelector('dialog.task-sheet').open, focused: document.activeElement === field, value: field.value, caret: field.selectionStart, end: field.selectionEnd };
})()`);
if (inTap.open || !inTap.focused || inTap.value !== "#1 " || inTap.caret !== 3 || inTap.end !== 3) await fail(`the sheet's Answer did not focus the composer inside the tap: ${JSON.stringify(inTap)}`);
await until(`location.hash === ${JSON.stringify(plansChat)} && !document.querySelector('dialog.task-sheet')`, "the sheet's Answer did not close the sheet");
await composerHas("#1 ", "the sheet's Answer did not put #1 into the composer");
await typeInto(".composer-field", `#1 go on\nRUN wsx task add 1 "WORK keys.txt" -p plans --json`);
await click(".composer-send");
await go(`#/p/${plans}/t/1`);
await until("document.querySelectorAll('.task-talk .bubble').length === 1", "the answer is not a bubble", 60);
if (await evaluate("document.querySelector('.task-talk .bubble').dataset.side") !== "out") await fail("the answer is not the owner's bubble");
await until(`(document.querySelector('.task-sheet .progress-health')?.textContent ?? '').startsWith('Ready: ') && ${hasNext("Land")}`, "#1 did not get ready after the answer", 120);
await closeSheet("the waiting sheet", plansChat);
// ^ Closing the sheet gives the composer the focus.
await until("document.activeElement?.classList.contains('composer-field') && !document.activeElement.closest('dialog')", "closing the sheet did not focus the composer");
phase("An uncommitted change in the main checkout to the file #2 wr");
// --- An uncommitted change in the main checkout to the file #2 writes: Land stays, a line
// under the buttons names it; a commit ends the line. The commit is then
// undone, so #2 still lands.
const git = (...args) => execFileSync("git", ["-C", plansCheckout, ...args], { stdio: "pipe" });
fs.writeFileSync(path.join(plansCheckout, longName), "the owner's draft\n");
await go(`#/p/${plans}/t/2`);
await until("(document.querySelector('.task-sheet .task-approval[role=note]')?.textContent ?? '').startsWith('Land stops:')", "no Land stops line for a dirty main checkout", 30);
const stops = await evaluate(`(() => { const line = document.querySelector('.task-sheet .task-approval[role=note]').getBoundingClientRect();
  const note = document.querySelector('.task-sheet .task-approval[role=note]'), scroll = document.querySelector('.task-sheet .scroll');
  return { text: note.textContent, right: line.right, width: innerWidth,
    sideways: [document.documentElement, scroll, note].filter((node) => node.scrollWidth > node.clientWidth + 1).map((node) => node.className || node.tagName) }; })()`);
if (!stops.text.includes(longName)) await fail(`the Land stops line reads ${stops.text}`);
if (!(await nextButtons()).includes("Land")) await fail(`with the line the buttons are ${await nextButtons()}`);
if (stops.right > stops.width || stops.sideways.length) await fail(`the Land stops line overflows: ${JSON.stringify(stops)}`);
await shot("land-stops");
git("add", longName);
git("-c", "user.name=owner", "-c", "user.email=owner@example.invalid", "commit", "-q", "-m", "the owner's draft");
await closeSheet("the land-stops sheet", plansChat);
await go(`#/p/${plans}/t/2`);
await until("!!document.querySelector('dialog.task-sheet[open] .story') && !document.querySelector('.task-sheet .task-approval[role=note]')", "the Land stops line stayed after the commit", 30);
git("reset", "-q", "--hard", "HEAD~1");
await closeSheet("the committed sheet", plansChat);

phase("plans' failed deploy: its fold opens to the last lines, mono");
// --- plans' failed deploy: its fold opens to the last lines.
await go(`#/p/${plans}/page`);
await until("!!document.querySelector('.project-overview .deploy-output summary')", "plans' page has no fold for the failed deploy", 30);
if (!/^How the deploy of [0-9a-f]{8} ended$/.test((await text(".deploy-output summary"))[0])) await fail(`the fold reads ${await text(".deploy-output summary")}`);
await click(".deploy-output summary");
await until("document.querySelector('.deploy-output').open", "the fold did not open");
await pause(200);
const fold = await evaluate(`(() => { const pre = document.querySelector('.deploy-output pre');
  return { end: pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 1,
    last: pre.textContent.trim().split('\\n').pop(), sideways: document.documentElement.scrollWidth > innerWidth }; })()`);
if (fold.last !== "deploy step 60" || !fold.end) await fail(`the fold does not open to the last lines: ${JSON.stringify(fold)}`);
if (fold.sideways) await fail(`the page scrolls sideways with the fold open: ${JSON.stringify(fold)}`);
await shot("deploy-output");
await closeSheet("plans' page", plansChat);

await landInThread(plansChat, 2);
await landInThread(plansChat, 1);
await until("!document.querySelector('.pill[data-kind=you]') && !document.querySelector('.reservoir')", "For you still holds a landed task", 600);
await shot("reservoir-cleared", ".composer-send");

phase("Settings > Notifications: three switches, sound or silent, and the reminder timing");
await resize([390, 844, 2]);
// --- Settings > Notifications: three switches, each saved at once, sound or silent per switch, and
// the reminder timing a lead set (docs/web-client.md "Notifications"). The page reads as Android
// Chrome. Only the browser's permission prompt and push service are stubbed: the
// subscription is the local receiver's (WSX_PUSH_FIXTURE), and the server checks and stores it.
const fixture = JSON.parse(process.env.WSX_PUSH_FIXTURE);
await evaluate(`(() => {
  globalThis.PUSH_PERMISSION = "default";
  globalThis.PUSH_ENDPOINT = ${JSON.stringify(fixture.endpoint)};
  Notification.requestPermission = async () => globalThis.PUSH_PERMISSION;
  const subscription = { toJSON: () => ({ endpoint: globalThis.PUSH_ENDPOINT, keys: ${JSON.stringify(fixture.keys)}, expirationTime: null }),
    unsubscribe: async () => { globalThis.PUSH_SUBSCRIBED = false; return true; } };
  PushManager.prototype.getSubscription = async () => (globalThis.PUSH_SUBSCRIBED ? subscription : null);
  PushManager.prototype.subscribe = async () => { globalThis.PUSH_SUBSCRIBED = true; return subscription; };
})()`);
const switches = () => evaluate("Object.fromEntries([...document.querySelectorAll('.options input[role=switch]')].map((node) => [node.name, node.checked]))");
const settled = (what) => until("![...document.querySelectorAll('.options input[role=switch]')].some((node) => node.disabled)", `${what}: the switches stayed disabled`);
const status = () => evaluate("document.querySelector('.option-status')?.textContent ?? ''");
// ^ The platform changes with the agent: a Mac's `MacIntel` on a touch viewport reads as an iPad.
const desktop = await evaluate("({ userAgent: navigator.userAgent, platform: navigator.platform })");
const wearAgent = (userAgent, platform) => send("Emulation.setUserAgentOverride", { userAgent, platform });
await wearAgent("Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Mobile Safari/537.36", "Linux armv81");
const sounds = () => evaluate("[...document.querySelectorAll('.option-sound input:checked')].map((node) => `${node.name}=${node.value}`).join()");
await go("#/settings");
await until("document.querySelectorAll('.options input[role=switch]').length === 3", "Settings does not show the three switches");
await settled("Settings opened");
if (JSON.stringify(await switches()) !== JSON.stringify({ manager: false, agents: false, reminders: false })) await fail(`a new device has switches on: ${JSON.stringify(await switches())}`);
const labels = await text(".option-row .option-text");
if (!labels[0].startsWith("A chat needs me") || !labels[1].startsWith("An agent needs me") || !labels[2].startsWith("Reminders")) await fail(`the switch labels are ${labels}`);
if (await sounds()) await fail(`a switch that is off offers a sound: ${await sounds()}`);
// ^ Short hints, no "on this device" in a title, and General holds no appearance or header setting (they are in UI).
const hints = await text("[aria-label=Notifications] .option-row .option-hint");
if (hints.join("|") !== "Tasks, approvals, things to check|Input needed or an error|A wait on you, again and again") await fail(`the notification hints are ${hints}`);
await until("!!document.querySelector('[aria-label=\"Reminder timing\"]')", "Settings does not show the reminder timing");
const general = await evaluate("[...document.querySelectorAll('.settings section')].map((section) => section.getAttribute('aria-label')).join()");
const timing = await text('[aria-label="Reminder timing"] .option-row');
if (timing.join("|") !== "RemindersOn|First reminder after4 hours|Then every24 hours") await fail(`the reminder timing reads ${timing}`);
if (general.replace(",Version", "") !== "Notifications,Reminder timing,This device" || await evaluate("/on this device/i.test(document.querySelector('.settings').textContent)")) await fail(`General is ${general}`);
if (await evaluate("/digest/i.test(document.querySelector('[aria-label=Notifications]').textContent) || !!document.querySelector('input[name=digest], input[name=digest-time]')")) await fail("Settings still offers a digest");
// ^ The label is left and the control right on a wide row; on a narrow one the control may wrap under it.
await shot("settings-notifications-empty");
await evaluate("globalThis.PUSH_PERMISSION = 'denied'");
await click("input[name=manager]");
await until("document.querySelector('.option-status.error')?.textContent.includes('blocks notifications')", "a refused permission shows no error");
await settled("the refused permission");
if ((await switches()).manager) await fail("the manager switch stayed on after the browser refused");
await shot("settings-notifications-denied");
await evaluate("globalThis.PUSH_PERMISSION = 'granted'");
await click("input[name=manager]");
await until("document.querySelector('.option-status')?.textContent === 'Saved.'", "turning on A chat needs me was not saved");
await settled("the manager switch");
const stored = await evaluate("fetch('api/push').then((response) => response.json())");
if (!stored.choices.manager || stored.choices.agents) await fail(`the server stored ${JSON.stringify(stored.choices)}`);
await shot("settings-notifications-saved");
// A failed save: the server refuses an endpoint the site does not list; the error stays.
// ^ The refusal is a 400 the browser logs; only that one is not a page defect.
const refusedFrom = problems.length;
await evaluate("globalThis.PUSH_ENDPOINT = 'https://push.invalid/x'");
await click("input[name=agents]");
await until("document.querySelector('.option-status.error')?.textContent.includes('not allowed')", "a refused save shows no error");
await settled("the refused save");
if ((await switches()).agents) await fail("the agents switch stayed on after the save failed");
await pause(4500);
if (!(await status()).includes("not allowed")) await fail("the save error went away by itself");
await shot("settings-notifications-failed");
problems.splice(refusedFrom, problems.length - refusedFrom, ...problems.slice(refusedFrom).filter((problem) => !/status of 400 .*\/api\/push$/.test(problem)));
await evaluate(`globalThis.PUSH_ENDPOINT = ${JSON.stringify(fixture.endpoint)}`);
await click("input[name=agents]");
await until("document.querySelector('.option-status')?.textContent === 'Saved.'", "turning on An agent needs me was not saved");
await settled("the agents switch");
await click("input[name=reminders]");
await until("!!document.querySelector('input[name=sound-reminders]')", "Reminders did not turn on");
await settled("the reminders switch");
await click("input[name=sound-reminders][value=silent]");
await untilApi("fetch('api/push').then((response) => response.json()).then((data) => data.choices.reminders && data.choices.silent.join() === 'reminders')", "Silent for reminders was not stored");
await settled("silent reminders");
if (await sounds() !== "sound-manager=sound,sound-agents=sound,sound-reminders=silent") await fail(`the sound choices read ${await sounds()}`);
for (const next of [[1280, 800, 1], [390, 844, 2]]) {
  await resize(next);
  await shot("settings-notifications-android");
  await evaluate("document.documentElement.dataset.scheme = 'light'");
  await shot("settings-notifications-android-light");
  await evaluate("delete document.documentElement.dataset.scheme");
}
// ^ `silent` on Android: the real sw.js gets a push and Chrome keeps the notice it showed. A task's
// next reminder (`replace`) leaves one notice, not two.
{
  const { origin } = new URL(await evaluate("location.href"));
  await send("Browser.grantPermissions", { origin, permissions: ["notifications"] });
  await send("ServiceWorker.enable");
  const scope = await evaluate("navigator.serviceWorker.ready.then((registration) => registration.scope)");
  const worker = () => registrations().find((found) => found.scopeURL === scope && !found.isDeleted);
  for (let waited = 0; !worker(); waited += 100) {
    if (waited > 10_000) await fail("Chrome names no service worker for the page");
    await pause(100);
  }
  const deliver = (data) => send("ServiceWorker.deliverPushMessage", { origin, registrationId: worker().registrationId, data: JSON.stringify(data) });
  const notices = "navigator.serviceWorker.ready.then((registration) => registration.getNotifications()).then((all) => JSON.stringify(all.map((notice) => [notice.title, notice.silent]).sort()))";
  const shown = (want) => until(`${notices}.then((now) => now === ${JSON.stringify(JSON.stringify(want))})`, async () => `the notices are ${await evaluate(notices)}, not ${JSON.stringify(want)}`);
  await deliver({ title: "quiet", tag: "check-quiet", silent: true });
  await shown([["quiet", true]]);
  await deliver({ title: "first", tag: "check-remind", silent: false, replace: true });
  await shown([["first", false], ["quiet", true]]);
  await deliver({ title: "next", tag: "check-remind", silent: false, replace: true });
  await shown([["next", false], ["quiet", true]]);
  await evaluate("navigator.serviceWorker.ready.then((registration) => registration.getNotifications()).then((all) => all.forEach((notice) => notice.close()))");
}
// iPhone offers no sound choice and says where the sound is set.
await wearAgent("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1", "iPhone");
await go("#/sessions");
await go("#/settings");
await until("!document.querySelector('.option-sound') && document.querySelector('[aria-label=Notifications] .option-note')?.textContent.startsWith('On iPhone the sound is set in iOS Settings > Notifications > ')",
  "iPhone still offers a sound, or does not say where it is set");
await shot("settings-notifications-iphone");
await wearAgent(desktop.userAgent, desktop.platform);
// Mute a session from its menu; Settings counts it and unmutes it.
await go("#/sessions");
await until("[...document.querySelectorAll('a[href*=\"#/s/\"]')].some((node) => node.textContent.includes('old chat'))", "the inbox does not list old chat");
await evaluate("[...document.querySelectorAll('a[href*=\"#/s/\"]')].find((node) => node.textContent.includes('old chat')).click()");
await until("!!document.querySelector('.session .more-button')", "the session has no ⋯ menu while notifications are on");
await click(".session .more-button");
if ((await text(".more-menu button")).join() !== "Mute notifications") await fail(`the session menu reads ${await text(".more-menu button")}`);
await click(".more-menu button");
await until("(document.querySelector('.notices')?.textContent ?? document.body.textContent).includes('No more notifications about old chat')", "muting said nothing");
await go("#/settings");
await until("[...document.querySelectorAll('.option-row')].some((node) => node.textContent.startsWith('1 session muted'))", "Settings does not count the muted session");
for (const next of [[1280, 800, 1], [390, 844, 2]]) {
  await resize(next);
  await shot("settings-notifications-muted");
}
await evaluate("[...document.querySelectorAll('.option-row button')].find((node) => node.textContent === 'Unmute all').click()");
await until("![...document.querySelectorAll('.option-row')].some((node) => node.textContent.includes('muted'))", "Unmute all left a muted session");
// Every switch off: the device has no subscription, so later pushes do not reach it.
await click("input[name=manager]");
await settled("the manager switch off");
await click("input[name=agents]");
await settled("the agents switch off");
await click("input[name=reminders]");
await until("document.querySelector('.option-status')?.textContent === 'Notifications are off for this device.'", "turning every switch off did not say so");

phase("Progress: the top of an open task's sheet at 390x844, for ea");
// --- Progress: the top of an open task's sheet at 390x844, for each state, from real tasks of
// `plans` (docs/web-client-tasks.md "Task sheet").
{
  const cli = JSON.parse(fs.readFileSync(wsxCli));
  const wsx = (...args) => JSON.parse(execFileSync(cli.wsx, [...args, "--json", "-p", "plans"], { env: cli.env, cwd: cli.cwd, stdio: "pipe" }));
  const taskNew = (...args) => wsx("task", "new", ...args).id;
  const show = (task) => wsx("task", "show", task);
  const stateIs = async (task, state, within = 60) => {
    for (let waited = 0; show(task).state !== state; waited += 200) {
      if (waited > within * 1000) await fail(`plans #${task} did not become ${state}: ${JSON.stringify(show(task))}`);
      await pause(200);
    }
  };
  const open = async (task) => {
    await go(`#/p/${plansArg}/t/${task}`);
    await until(`location.hash.endsWith('/task/${task}') && !!document.querySelector('dialog.task-sheet[open] .story')`, `plans #${task}'s sheet did not open`);
  };
  const top = () => evaluate(`({ health: document.querySelector('.progress-health')?.textContent ?? '', age: document.querySelector('.progress-age')?.textContent ?? '',
    steps: [...document.querySelectorAll('.progress-steps li')].map((node) => (node.dataset.done != null ? '+' : node.getAttribute('aria-current') ? '>' : '') + node.textContent.trim()).join(' '),
    now: document.querySelector('.progress-now')?.textContent ?? '', next: document.querySelector('.story-next')?.textContent ?? '',
    bar: document.querySelector('.task-sheet .bar-state')?.textContent ?? '', sheet: document.querySelector('dialog.task-sheet').innerText })`);
  const shows = async (task, state, want) => {
    await until(want.health instanceof RegExp ? `${want.health}.test(document.querySelector('.progress-health')?.textContent ?? '')` : `document.querySelector('.progress-health')?.textContent === ${JSON.stringify(want.health)}`, `plans #${task} never read ${want.health}`, 60);
    const seen = await top();
    for (const [name, value] of Object.entries(want)) {
      if (value instanceof RegExp ? !value.test(seen[name]) : seen[name] !== value) await fail(`${state}: ${name} reads ${JSON.stringify(seen[name])}, not ${value}`);
    }
    if (/\bBash\b|cd \/tmp|No report yet/.test(seen.sheet)) await fail(`${state}: the sheet shows a raw line: ${seen.sheet}`);
    // ^ The short top bar says the number and the state word (task.js; docs/design/task-asks/README.md): the sheet's own progress sits under the title.
    if (!seen.bar) await fail(`${state}: the top bar has no state word`);
    // ^ One glance: the folds are one level of closed heads and the last one is on the first screen.
    // Against the sheet's own bottom, since a sheet opened just now is still rising.
    const room = await evaluate(`(() => { const history = document.querySelector('.timeline'); return { open: history.open, nested: document.querySelectorAll('.task-sheet details details').length, bottom: history.querySelector('.fold-head').getBoundingClientRect().bottom, limit: history.closest('dialog').getBoundingClientRect().bottom }; })()`);
    if (room.open || room.nested || room.bottom > room.limit) await fail(`${state}: History is not folded on the first screen, or a fold holds a fold: ${JSON.stringify(room)}`);
  };
  const config = path.join(plansCheckout, "wsx.config.yml");
  const before = fs.readFileSync(config, "utf8");
  const release = path.join(path.dirname(wsxCli), "release-progress");
  await resize([390, 844, 2]);
  // ^ The config holds in the main checkout only for this block: a check that waits while its
  // working copy has hold-checks.txt, and three workflow steps. The build step commits, so its
  // ready task has something to land.
  const steps = `  workflow:\n    steps:\n      - { name: plan, prompt: NOOP }\n      - { name: build, prompt: "WAIT ${release} WORK parser.txt" }\n      - { name: review, prompt: NOOP }\n`;
  fs.writeFileSync(config, before.replace('"test ! -e broken.txt"', '"while test -e hold-checks.txt; do sleep 0.2; done"').replace("tasks:\n", `tasks:\n${steps}`));

  // Working: step 2 of 3 is current, the age is near now, the title is the only headline (no goal
  // line from the prompt) and the now line words the newest log line, a Bash call.
  const working = taskNew("--title", "Faster parser", "Goal: NOOP make the parser faster. It must stay correct.");
  await trackTimers();
  await open(working);
  const workingTop = { health: "Working on build (2 of 3)", steps: "+plan >build review", now: "running ls -la" };
  await until(`document.querySelector('.progress-now')?.textContent === 'running ls -la'`, "the sheet never shows what the worker does now", 60);
  await shows(working, "working", { ...workingTop, age: /^(now|\dm ago)$/ });
  if (await count(".story-goal") || /make the parser faster/.test(await evaluate("document.querySelector('.story').innerText"))) await fail("the sheet shows a goal line from the prompt");
  // ^ The age is renewed by a timer of 30 s that runs only while the age shows.
  // ^ An effect's timer: waited for, not read once.
  await until("window.__timers && [...window.__timers.values()].some((delay) => delay === 30000)", "a working task's sheet has no age timer", 20);
  await shot("progress-working", ".composer-send");
  const signal = () => evaluate(`(async () => { const word = document.querySelector('.progress-health'); const mark = document.querySelector('.story-state .mark'), takeOver = [...document.querySelectorAll('.task-sheet button')].find((node) => node.textContent.trim() === 'Take over')?.getBoundingClientRect();
    return { tone: word.dataset.tone, pulses: mark.dataset.running != null, takeOver: !!takeOver && takeOver.top >= 0 && takeOver.bottom <= innerHeight }; })()`);
  const workingSignal = await signal();
  if (!workingSignal.pulses || workingSignal.tone === "danger") await fail(`a working task does not read as working: ${JSON.stringify(workingSignal)}`);
  // ^ The tools of both adapters (claude: Edit, Bash…; pi: read, bash, grep, find…) in few words,
  // a tool of neither list by its name, wsx's own lines as they are.
  const lines = ["Edit /a/b/task.js", "read /x/y.rs", "Bash cd /tmp && ls -la", "bash cargo nextest run --workspace", "Grep foo", "find src", "WebFetch https://example.com/x", "mcp__s__lookup q", "Foo", "pi refused x: no reason"];
  const worded = await evaluate(`import(new URL('story.js', [...document.scripts].find((script) => script.type === 'module').src)).then(({ doing }) => ${JSON.stringify(lines)}.map(doing))`);
  const wanted = ["editing task.js", "reading y.rs", "running ls -la", "running cargo nextest run --workspace", "searching code", "listing files", "fetching example.com", "using lookup", "using Foo", "pi refused x: no reason"];
  if (worded.join("|") !== wanted.join("|")) await fail(`the now line words tools as ${JSON.stringify(worded)}`);

  // Stuck: wsx's own stall rule; the sheet reads it, no guess.
  // ^ A silent turn is an open turn record (`turn.json`) past its deadline, which its host did
  // not end; the page also waits out a grace from the worker's last log entry and the state's
  // start (`stall::stuck`): all three are an hour older, as test-task.py's silent worker.
  const log = show(working).log;
  if (!log || !fs.existsSync(log)) await fail(`wsx task show names no log: ${log}`);
  const aged = (file, change) => {
    const text = fs.readFileSync(file, "utf8");
    fs.writeFileSync(`${file}.tmp`, change(text));
    fs.renameSync(`${file}.tmp`, file);
  };
  const older = (entry) => ({ ...entry, unix_ms: entry.unix_ms - 3600_000 });
  aged(log, (text) => text.split("\n").filter(Boolean).map((line) => JSON.stringify(older(JSON.parse(line)))).join("\n") + "\n");
  aged(path.join(path.dirname(log), "task.json"), (text) => {
    const record = JSON.parse(text);
    return JSON.stringify({ ...record, state_unix_ms: record.state_unix_ms - 3600_000, created_unix_ms: record.created_unix_ms - 3600_000 });
  });
  const turnFile = path.join(path.dirname(log), "turn.json");
  if (!fs.existsSync(turnFile)) await fail(`the working task has no turn record: ${turnFile}`);
  aged(turnFile, (text) => {
    const turn = JSON.parse(text);
    return JSON.stringify({ ...turn, started_ms: turn.started_ms - 3600_000, output_ms: turn.output_ms - 3600_000, deadline_ms: turn.deadline_ms - 3600_000 });
  });
  await go(plansChat);
  await open(working);
  await shows(working, "stuck", { ...workingTop, health: "Stuck", age: "1h ago", next: "No output for 1 h 0 min. Its chat hears of the stall and decides what to do." });
  // ^ A stuck task stands out from a working one: its own tone, no pulse, Take over on the screen.
  const stuckSignal = await signal();
  if (stuckSignal.tone !== "danger" || stuckSignal.pulses || !stuckSignal.takeOver) await fail(`a stuck task does not stand out: ${JSON.stringify({ stuckSignal, workingSignal })}`);
  fs.appendFileSync(path.join(captures, "stuck-signal.txt"), `${JSON.stringify({ working: workingSignal, stuck: stuckSignal })}\n`);
  await shot("progress-stuck", ".composer-send");

  // Ready: no steps row (it shows while the task works); the age is how long the state has lasted.
  fs.writeFileSync(release, "go");
  await stateIs(working, "ready");
  await shows(working, "ready", { health: /^Ready: /, steps: "", age: /^(now|\d+[mhd] ago)$/, now: "" });
  // ^ The sheet clears its timer in an effect after the render: wait for it, do not read once.
  await until("[...window.__timers.values()].filter((delay) => delay === 30000).length === 0", "a ready task's sheet still has an age timer");

  // Running checks, and a second task that waits for the machine's one check slot. Neither has
  // workflow steps, so neither has a step row.
  const holder = taskNew("--no-steps", "WORK hold-checks.txt");
  await stateIs(holder, "checking");
  await open(holder);
  await shows(holder, "running checks", { health: "Running checks", steps: "", now: /^running while test -e hold-checks\.txt/ });
  await shot("progress-checks", ".composer-send");
  const queued = taskNew("--no-steps", "WORK hold-checks.txt");
  await open(queued);
  await shows(queued, "check slot", { health: "Waiting for the check slot", steps: "", now: "",
    next: new RegExp(`^#${holder} runs its checks now\\. Its checks start when the slot is free\\.$`) });
  await shot("progress-check-slot", ".composer-send");
  // The run that holds the slot is Moving; the one that waits for it is Waiting, its row says "queued" and since when
  // (`status.waits_on` kind `queue`, docs/tasks.md "Where a task goes"), and the queued rows sit in one card.
  await go(plansChat);
  await until("!document.querySelector('dialog.task-sheet')", "the check slot's sheet did not close");
  await openReservoir("tasks");
  await rowReads(queued, (text) => text.startsWith("Waiting for the check slot") && /queued /.test(text), "the queued run's row does not read the check slot and its wait");
  const bandOf = (task) => evaluate(`(() => { let node = ${rowOf(`#${task}`)}; while (node && !node.classList.contains('reservoir-band')) node = node.previousElementSibling; return node?.dataset.band; })()`);
  if ((await bandOf(holder)) !== "moving" || (await bandOf(queued)) !== "waiting") await fail(`the check slot's holder is in ${await bandOf(holder)} and the queued run in ${await bandOf(queued)}, not moving and waiting`);
  await evaluate(`${rowOf(`#${queued}`)}.scrollIntoView({ block: "center" })`);
  for (const scheme of ["dark", "light"]) {
    await inScheme(scheme);
    await shot(`tasks-check-queue-${scheme}`, ".composer-send");
  }
  await inScheme("dark");
  for (const task of [holder, queued]) {
    await stateIs(task, "checking");
    fs.rmSync(path.join(show(task).record.working_copy, "hold-checks.txt"));
    await stateIs(task, "ready");
    wsx("task", "close", task, "--discard");
  }

  // Two workers' scenario runs, the second queued behind the first: neither run holds its task,
  // so both are ready while the runs wait (docs/tasks.md "Check-run").
  const gate = path.join(path.dirname(wsxCli), "scenario-gate");
  fs.writeFileSync(config, fs.readFileSync(config, "utf8").replace("tasks:\n", `tasks:\n  scenarios:\n    slow: "while [ ! -e ${gate} ]; do sleep 0.2; done"\n`));
  const scenario = taskNew("--no-steps", "CHECKRUN_LATE slow WORK scenario1.txt");
  const behind = taskNew("--no-steps", "CHECKRUN_LATE slow WORK scenario2.txt");
  for (const task of [scenario, behind]) await stateIs(task, "ready", 120);
  // A wait for another task (`wsx task after`) on a ready task: its row reads "Waiting for #m to
  // land" with the reason (`status_with_result`), the sheet's Waits on row and sentence give it, and
  // the sheet of the task waited for lists who waits in its Chain section (docs/tasks.md "After
  // another task"). Both are ready: a check-run never holds a task.
  wsx("task", "after", behind, scenario, "WORK after.txt", "--because", "check");
  const reason = "its checks fail";
  if (show(behind).status.wait !== reason || show(behind).status.label !== `Waiting for #${scenario} to land` || show(scenario).status.waited_by?.[0]?.task !== behind) await fail(`wsx task show says ${JSON.stringify([show(behind).status, show(scenario).status])}`);
  await rowReads(behind, (text) => text.includes(`#${scenario} to land`), `the waiting task's row does not say it waits for #${scenario} to land`);
  await shot("running-after-reason", ".composer-send");
  await open(scenario);
  await until(`document.querySelector('.story-next')?.textContent.endsWith('Waited for by #${behind}.')`, `#${scenario}'s sheet does not say who waits for it`, 10);
  const chain = await evaluate("[...document.querySelectorAll('.task-sheet .task-chain .chain-row')].map((row) => row.querySelector('.task-number').textContent.trim() + (row.hasAttribute('aria-current') ? '*' : ''))");
  if (chain.join() !== `#${scenario}*,#${behind}`) await fail(`the Chain of #${scenario} reads ${JSON.stringify(chain)}, not itself then #${behind}`);
  // ^ The Chain with its numbers after the titles, at both phone and wide size, in both schemes.
  const chainSize = size;
  for (const next of [[390, 844, 2], [1280, 800, 1]]) {
    await resize(next);
    await until("document.querySelectorAll('.task-sheet .task-chain .chain-row').length === 2", `the Chain is not in the sheet at ${next[0]} px`, 10);
    for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`task-chain-${scheme}`, ".composer-send"); }
    await inScheme("dark");
  }
  await resize(chainSize);
  await open(behind);
  // ^ The label is the state line under the title; More's next line gives the reason (story.js `State`, `status.rest`).
  await until(`document.querySelector('.task-sheet .progress-health')?.textContent === 'Waiting for #${scenario} to land' && /Its checks fail on main until #${scenario} lands\\./.test(document.querySelector('.story-next')?.textContent ?? '')`, `#${behind}'s sheet does not say why it waits`, 10);
  const waitsOn = await evaluate("(() => { const term = [...document.querySelectorAll('.task-sheet .task-flow dt')].find((node) => node.textContent === 'Waits on'); return term?.nextElementSibling?.textContent.replace(/\\s+/g, ' ').trim() ?? ''; })()");
  if (!new RegExp(`^#${scenario}\\b.* to land, its checks fail$`).test(waitsOn)) await fail(`#${behind}'s Waits on row reads ${JSON.stringify(waitsOn)}`);
  await shot("task-waits-on", ".composer-send");
  wsx("task", "after", behind, "--off");
  await go(plansChat);
  await until("!document.querySelector('dialog.task-sheet')", "the wait's sheet did not close");
  fs.writeFileSync(gate, "go");
  for (const task of [scenario, behind]) {
    await stateIs(task, "ready", 120);
    wsx("task", "close", task, "--discard");
  }
  fs.writeFileSync(config, before.replace('"test ! -e broken.txt"', '"while test -e hold-checks.txt; do sleep 0.2; done"').replace("tasks:\n", `tasks:\n${steps}`));
  wsx("task", "close", working, "--discard");

  // Waiting for disk: a free space no volume has, and the host resumes by itself.
  fs.writeFileSync(config, before.replace("minFreeGb: 0", "minFreeGb: 100000"));
  const disk = taskNew("NOOP");
  await stateIs(disk, "waiting");
  await open(disk);
  await shows(disk, "disk space", { health: "Waiting for disk space", next: /^[\d.]+ GB free of the 100000 GB a task needs\. It goes on by itself once there is space\.$/ });
  await shot("progress-waiting", ".composer-send");
  fs.writeFileSync(config, before);
  wsx("task", "close", disk, "--discard");

  // Finished: the outcome is the state line and no steps or now line show; More holds the rest of the status sentence.
  await open(disk);
  await until("document.querySelector('.task-sheet .progress-health')?.textContent === 'Closed'", "a closed task's top row has no stage");
  const closed = await top(), closedStatus = show(disk).status;
  if (closed.health !== "Closed" || closed.steps || closed.now || closed.next !== closedStatus.sentence.slice(closedStatus.label.length).replace(/^[:. ]+/, "").replace(/^./, (c) => c.toUpperCase())) await fail(`a finished task's top reads ${JSON.stringify(closed)}`);
  await shot("progress-finished");
  await go(chat);
}

phase("A new build on the server: a pill until it is tapped; the ta");
// --- A new build on the server: a pill until it is tapped; the tap reloads at the same route
// with the composer's draft.
await go(chat);
await until("!!document.querySelector('.composer-field')", "the chat did not come back for the reload");
await typeInto(".composer-field", "a draft across the reload");
const before = await evaluate("new URL(document.querySelector('script[type=module]').src).pathname");
// ^ The server is down for a moment: its failed requests are not page defects.
const quietFrom = problems.length;
fs.writeFileSync(restartFile, "restart");
const restarted = Date.now();
while (!fs.existsSync(`${restartFile}.done`)) {
  if (Date.now() - restarted > 60_000) await fail("the server was not restarted");
  await pause(200);
}
await until("!!document.querySelector('.build-pill')", "no new-version pill after the server's build changed", 60);
if ((await text(".build-pill"))[0] !== "New version · Reload") await fail(`the pill reads ${await text(".build-pill")}`);
await shot("new-version", ".composer-send");
await evaluate("window.__beforeReload = true");
await click(".build-pill");
await until(`!window.__beforeReload && !!document.querySelector('.composer-field') && location.hash === ${JSON.stringify(chat)}`, "the pill did not reload at the same route", 30);
const after = await evaluate("new URL(document.querySelector('script[type=module]').src).pathname");
if (after === before) await fail(`the reload kept the old build ${before}`);
await until("document.querySelector('.composer-field').value === 'a draft across the reload'", "the reload lost the composer's draft");
if (await count(".build-pill")) await fail("the pill stayed after the reload");
problems.splice(quietFrom);

// Chats (docs/web-client-tasks.md "Chats"): Home lists the chat under its project, the chat's
// name over the project's, unread until read; it opens the chat at #/p/<project>/c/<chat>, the
// same bubbles without the manager's reservoir, and its composer talks to the chat.
// ^ The manager says something in the chat: three speakers there, the owner, the manager and the chat.
{
  const state = JSON.parse(fs.readFileSync(wsxCli)).env.XDG_STATE_HOME;
  const found = fs.readdirSync(state, { recursive: true }).find((file) => file.endsWith(path.join("chats", "billing", "log.jsonl")));
  if (!found) await fail(`no log of the billing chat under ${state}`);
  fs.appendFileSync(path.join(state, found), `${JSON.stringify({ unix_ms: Date.now(), kind: "message", id: 8990, from: `chat:${await homeOf(project)}`, text: "manager asks billing for the numbers" })}\n`);
}
const resolved = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.resolutions.length)`);
if (!resolved) await fail("the fixture project has no resolutions, so the chat check proves nothing");
for (const wide of [false, true]) {
  await resize(wide ? [1280, 800, 1] : [390, 844, 2]);
  await go(chat);
  await until("!!document.querySelector('.composer-field')", "the chat did not open for Chats");
  const projectName = (await text(".bar-label"))[0];
  const shownName = await evaluate(`fetch('api/tasks/${project}/chat').then((r) => r.json()).then((data) => data.manager.name)`);
  // ^ Home lists the open chat as a row of its own: its name, its reply alone on line 2 (no project name),
  // no dot before this device opened its chat; a click opens the chat.
  await go("#/");
  const chatRow = `[...document.querySelectorAll('.home-rows .chat-row')].find((r) => r.querySelector('.row-label').textContent === 'billing')`;
  await until(`!!(${chatRow})`, "Home lists no billing chat");
  const listed = await evaluate(`(() => { const row = ${chatRow}; return { name: row.querySelector('.row-label').textContent, label: row.getAttribute('aria-label'), lines: [...row.querySelector('.row-main').children].map((line) => line.className.split(' ')[0]).join(), projects: row.querySelector('.row-projects')?.textContent ?? '', context: row.querySelector('.row-context').textContent.trim(), dots: row.querySelectorAll('.news-mark').length }; })()`);
  if (listed.name !== "billing" || (!wide && listed.dots)) await fail(`Home lists the chat as ${JSON.stringify(listed)}, not billing of ${projectName}`);
  // ^ The owner's rule (msgs 5164, 5239, 5242): a chat that is not a project's first has three lines, its
  // name, its projects (muted), then its message alone; the label names the projects.
  const served = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.chats.find((chat) => chat.name === 'billing'))`);
  if (listed.lines !== "row-head,row-projects,row-context" || !served?.projects?.length || listed.projects !== served.projects.join(", ") || listed.context.includes(listed.projects)
    || !listed.label.startsWith(`Chat ${served.shown} of ${served.projects.join(", ")}`)) await fail(`the chat row's lines are not name, projects, message: ${JSON.stringify({ listed, served })}`);
  if (await count(".more-menu .chat-row")) await fail("the ⋯ menu lists chats");
  await shot(`chats-home${wide ? "-wide" : ""}`);
  await evaluate(`${chatRow}.click()`);
  await until(`location.hash === '#/c/billing' && !!document.querySelector('.log .bubble[data-side=in]')`, "the chat did not open with its reply");
  if (await count(".reservoir")) await fail("another chat shows the manager's reservoir");
  if ((await text(".bar-label"))[0] !== "billing") await fail(`the chat's title is ${await text(".bar-label")}, not its name`);
  // ^ The chat shows its own model, as the manager's chat shows the manager's (billing opened with --agent haiku-chat).
  // ^ The bar says typing instead of the model while the chat's turn runs.
  await until("!document.querySelector('.bar-title .bar-state')", "the billing chat's turn did not end", 400);
  if (!/^haiku\b/.test((await text(".bar-model"))[0] ?? "")) await fail(`the chat's bar shows the model ${JSON.stringify(await text(".bar-model"))}, not haiku (bar: ${JSON.stringify(await text(".bar-title"))}, served agent: ${JSON.stringify(await evaluate(`fetch('api/tasks/${project}/chat?chat=billing').then((r) => r.json()).then((data) => data.manager.agent ?? null)`))})`);
  // ^ The chat holds its own log: none of the project's resolutions ("#5 was closed") is in it.
  // ^ A fold of another chat's words ("Talked to ui", data-talk) is no event line.
  const events = await evaluate(`[...document.querySelectorAll('.log .status-line, .log .fold')].filter((node) => !node.matches('[data-talk]')).map((node) => node.textContent)`);
  if (events.length) await fail(`a chat shows the project's events: ${events}`);
  // ^ The speakers: the main chat's message is under its chat name, the chat's reply under the chat's own. Its message is
  // a Talked to row, closed: open it to read who wrote.
  await evaluate("(async () => { for (const toggle of document.querySelectorAll('.log [data-talk] .fold-toggle')) if (toggle.getAttribute('aria-expanded') === 'false') toggle.click(); await new Promise((done) => setTimeout(done, 100)); })()");
  const speakers = await evaluate(`[...document.querySelectorAll('.log .bubble, .log [data-talk] .reply-text')].map((node) => node.querySelector('.bubble-author, .talk-name')?.textContent ?? '').filter(Boolean)`);
  // ^ The speakers are the chats' agents, the leads, by their own names, and no chat's name.
  const billingLead = await evaluate(`fetch('api/tasks/${project}/chat?chat=billing').then((r) => r.json()).then((data) => data.manager.name)`);
  if (!speakers.includes(shownName) || !speakers.includes(billingLead) || speakers.includes("billing") || speakers.includes(await homeOf(project))) await fail(`the chat's speakers are ${speakers}, not the leads ${shownName} and ${billingLead}`);
  if (!wide) {
    const asked = await count(".log .bubble[data-side=out]");
    await typeInto(".composer-field", "STATUS");
    await click(".composer-send");
    await until(`document.querySelectorAll('.log .bubble[data-side=out]').length > ${asked} && ${answeredOpen}`, "the chat did not answer the page", 300); // its own STATUS (billing holds an older one), answered and the turn over: "typing" hides the bar's model
    // ^ The new bubble slides up from opacity 0 (app.css `.bubble[data-fresh]`), and the lint counts an element's
    // opacity into its text colour: the author and the time of a bubble caught at its first frame are 1.00:1
    // (run 43724397337). Wait for the page to stop moving, then for the bubble to be opaque.
    // (A wait for the bubble's `getAnimations()` to be empty did not end in run 43740915179; a finished animation that is kept is the likely cause, not proven.)
    await entered();
    await until("getComputedStyle([...document.querySelectorAll('.log .bubble[data-side=in]')].pop()).opacity === '1'", "the chat's new answer is not opaque");
  }
  await shot(`chat-room${wide ? "-wide" : ""}`, ".composer-send");
  await evaluate("document.querySelector('.bar a.icon-button').click()");
  // ^ The chat was opened from Home, so Back returns there (the entry before it).
  await until("location.hash === '#/'", "Back from a chat did not return to Home");
}
await go("#/");
await until("!!document.querySelector('.home-rows .chat-row')", "Home lost the chat");
if (await count(".chat-row .news-mark")) await fail("a chat read on this device still shows unread");

// Dismiss: a slide to the left shows it on a chat's row; the row leaves Home at once while the chat,
// its project and the project's tasks go on; a message brings the row back (docs/web-client-tasks.md "Home").
{
  const billing = `[...document.querySelectorAll('.home-rows > .row:has(.chat-row)')].find((r) => r.querySelector('.row-label').textContent === 'billing')`;
  const overview = () => evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => ({ tasks: data.tasks.length, working: data.working, billing: data.chats.find((chat) => chat.name === 'billing')?.listed }))`);
  const rowsOf = () => evaluate(`fetch('api/tasks/${project}/chat?chat=billing').then((r) => r.json()).then((data) => data.rows.length)`);
  await resize([390, 844, 2]);
  await go("#/");
  await until(`!!(${billing})`, "Home lists no billing chat to dismiss");
  const before = await overview();
  if (before.billing !== true) await fail(`billing is not listed before Dismiss: ${JSON.stringify(before)}`);
  await evaluate(`(() => { const row = ${billing}; row.scrollLeft = row.scrollWidth; })()`);
  await until(`!!(${billing})?.hasAttribute('data-open')`, "the chat's row did not open its Dismiss");
  const button = await evaluate(`({ name: ${billing}.querySelector('[aria-label="Dismiss chat billing"]').title })`);
  if (button.name !== "Dismiss") await fail(`the Dismiss button is ${JSON.stringify(button)}`);
  await shot(`home-dismiss`);
  await evaluate(`${billing}.querySelector('[aria-label="Dismiss chat billing"]').click()`);
  await until(`!(${billing})`, "Dismiss left the chat's row on Home", 30);
  if (!(await count(`.home-rows > .row[data-key="${project}"]`))) await fail("Dismiss took the project's own row away");
  const after = await overview();
  if (after.billing !== false || after.tasks !== before.tasks || after.working !== before.working) await fail(`Dismiss changed more than the row: ${JSON.stringify({ before, after })}`);
  await go("#/c/billing");
  await until("!!document.querySelector('.composer-field') && !!document.querySelector('.log .bubble[data-side=in]')", "a dismissed chat did not open by its link");
  await go("#/");
  await until(`!(${billing})`, "the dismissed row came back by itself");
  // ^ The owner writes to it, as a message of another chat or an event would: the row is back, and the reply is read in the chat.
  const rows = await rowsOf();
  await evaluate(`fetch('api/tasks/${project}/say', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ text: 'STATUS', chat: 'billing' }) })`);
  await until(`!!(${billing})`, "a message did not bring the dismissed chat back", 30);
  await shot(`home-dismiss-back`);
  await untilApi(`fetch('api/tasks/${project}/chat?chat=billing').then((r) => r.json()).then((data) => data.rows.length >= ${rows} + 2)`, "the chat did not answer the message", 10);
  // ^ An unread reply in another chat marks its row as the main chat's reply marks the project's
  // (the same mark, the reply's first line in the status line, "unread" in the label): one rule
  // for every chat, the server's `news` against what this device read (docs/web-client.md "Notifications").
  await until(`!!(${billing})?.querySelector('.news-mark') && ${billing}.hasAttribute('data-news') && (${billing}.querySelector('.row-context[data-news]')?.textContent.trim().length ?? 0) > 0`, "the chat's reply did not mark its row unread as the main chat's reply marks the project's", 300);
  const chatLabel = await evaluate(`${billing}.querySelector('.chat-row')?.getAttribute('aria-label') ?? ''`);
  if (!/unread/.test(chatLabel)) await fail(`the chat's row is not labelled unread: ${JSON.stringify(chatLabel)}`);
  await go("#/c/billing");
  await until("!!document.querySelector('.log .bubble[data-side=in]')", "the chat did not open after its message");
  await go("#/");
  await until(`!!(${billing}) && !${billing}.hasAttribute('data-news')`, "the chat's reply stayed unread after it was read");
  // ^ Folders (docs/web-client-tasks.md "Home"): the ⋯ of a row opens the folder sheet; a new name makes the
  // folder and a section; the section survives a reload; a fold is kept on this device and shows a dot while
  // it holds an unread message; "No folder" takes the chat out and an empty folder is gone.
  {
    const rowsNow = "[...document.querySelectorAll('.home-rows > .row')]";
    const sections = () => evaluate(`${rowsNow}.map((row) => row.classList.contains('folder-head') ? '#' + row.querySelector('.folder-name').textContent + (row.querySelector('.folder-toggle').getAttribute('aria-expanded') === 'true' ? '' : '+') : row.querySelector('.row-label')?.textContent ?? '').join()`);
    const folderOf = () => evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.chats.find((chat) => chat.name === 'billing')?.folder ?? null)`);
    const reloadHome = async () => { await send("Page.reload"); await until(`!!(${billing})`, "Home did not come back after a reload", 30); };
    if (await folderOf() !== null || (await sections()).includes("#")) await fail(`billing starts in a folder: ${await sections()}`);
    // ^ A phone: a touch held 500 ms on the row (home.js `PRESS_MS`) opens the same sheet and the click that ends it opens no chat; a touch that moves past the slop first (a scroll) opens nothing.
    if (phone()) {
      const rowPoint = () => evaluate(`(() => { const rect = ${billing}.querySelector('.row-link').getBoundingClientRect(); return { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height / 2) }; })()`);
      const at = await rowPoint();
      await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
      await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: at.x, y: at.y + 40 }] });
      await pause(700);
      await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await pause(300);
      if (await count("dialog[open]")) await fail("a touch that moved past the slop opened the folder sheet");
      await touch(await rowPoint(), 0, 700);
      await until("!!document.querySelector('dialog[open] .folder-new input')", "a touch held 500 ms on a row opened no folder sheet", 15);
      const hash = await evaluate("location.hash");
      if (hash !== "#/" && hash !== "") await fail(`the click that ended the long press opened ${hash}`);
      await key("Escape", 27);
      await until("!document.querySelector('dialog')", "Escape did not close the folder sheet and take it out of the page");
    }
    await evaluate(`${billing}.querySelector('.row-more').click()`);
    await until("!!document.querySelector('dialog[open] .folder-new input')", "the ⋯ of a row opened no folder sheet");
    const sheet = await evaluate("[...document.querySelectorAll('dialog[open] .folder-option')].map((option) => option.textContent.trim() + (option.getAttribute('aria-checked') === 'true' ? '*' : '')).join()");
    if (sheet !== "No folder*") await fail(`the folder sheet of a chat in no folder reads ${sheet}`);
    await shot("home-folder-sheet");
    await evaluate("(() => { const input = document.querySelector('dialog[open] .folder-new input'); input.value = 'Work'; input.dispatchEvent(new Event('input', { bubbles: true })); })()");
    await until("!document.querySelector('dialog[open] .folder-new .button').disabled", "a typed folder name did not enable Add");
    await evaluate("document.querySelector('dialog[open] .folder-new').requestSubmit()");
    await until(`(async () => (await fetch('api/tasks/${project}').then((r) => r.json())).chats.find((chat) => chat.name === 'billing')?.folder === 'Work')()`, "the new folder was not set");
    await until(`!!(${billing}) && !document.querySelector('dialog[open]') && ${rowsNow}.findIndex((row) => row.classList.contains('folder-head')) === ${rowsNow}.indexOf(${billing}) - 1`, "billing is not under its folder's heading", 30);
    // ^ The folder's rows first, the chats of no folder after them under their own heading, No folder; the For you row stays on top.
    const order = await sections();
    if (!/^(For you,)?#Work,billing,#No folder,/.test(order) || order.split(",").filter((word) => word.startsWith("#")).length !== 2) await fail(`Home reads ${order} with one folder`);
    await reloadHome();
    if (!(await sections()).includes("#Work,billing")) await fail(`a reload lost the folder section: ${await sections()}`);
    for (const next of [[390, 844, 2], [1280, 800, 1]]) {
      await resize(next);
      for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`home-folders-${scheme}`); }
    }
    await inScheme("dark");
    await resize([390, 844, 2]);
    // ^ A fold hides the folder's rows and is kept on this device; a message in a folded folder shows the dot.
    await click(".home-rows .folder-toggle");
    await until(`!(${billing}) && ${rowsNow}.some((row) => row.querySelector('.folder-toggle[aria-expanded=false]'))`, "the fold left the folder's rows");
    await send("Page.reload");
    await until("!!document.querySelector('.home-rows .folder-toggle[aria-expanded=false]')", "a reload lost the fold", 30);
    if (await count(".home-rows .folder-head .news-mark")) await fail("a folded folder with nothing unread shows the dot");
    await evaluate(`fetch('api/tasks/${project}/say', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ text: 'STATUS', chat: 'billing' }) })`);
    await until("!!document.querySelector('.home-rows .folder-head .news-mark')", "a folded folder shows no dot for an unread message", 300);
    await shot("home-folders-folded");
    await click(".home-rows .folder-toggle");
    await until(`!!(${billing})`, "the unfold did not show the folder's rows");
    await go("#/c/billing");
    await until("!!document.querySelector('.log .bubble[data-side=in]')", "the chat did not open from its folder");
    await go("#/");
    await until(`!!(${billing}) && !${billing}.hasAttribute('data-news')`, "the folder's chat stayed unread after it was read");
    // ^ "No folder" moves it out; with no chat left the folder has no heading, also after a reload.
    await evaluate(`${billing}.querySelector('.row-more').click()`);
    await until("!!document.querySelector('dialog[open] .folder-option[aria-checked=true]')", "the folder sheet did not open again");
    const again = await evaluate("[...document.querySelectorAll('dialog[open] .folder-option')].map((option) => option.textContent.trim() + (option.getAttribute('aria-checked') === 'true' ? '*' : '')).join()");
    if (again !== "Work*,No folder") await fail(`the folder sheet of a chat in Work reads ${again}`);
    await evaluate("[...document.querySelectorAll('dialog[open] .folder-option')].find((option) => option.textContent.trim() === 'No folder').click()");
    await until(`!document.querySelector('.home-rows .folder-head') && !!(${billing})`, "No folder left the heading or took the chat away", 30);
    if (await folderOf() !== null) await fail("No folder left the folder in the chat's row");
    await reloadHome();
    if (await count(".home-rows .folder-head")) await fail("an empty folder came back after a reload");
  }
  // ^ A chat of another project with a title, and one that runs in two projects (a hand-written
  // `repos`, no command makes one yet): Home shows each once, in three lines, with the project
  // line muted (docs/web-client-tasks.md "Home"). Closed again after the captures.
  const cli = JSON.parse(fs.readFileSync(wsxCli));
  const chatCmd = (...args) => execFileSync(cli.wsx, ["chat", ...args], { env: cli.env, cwd: cli.cwd, stdio: "pipe" }).toString();
  const goal = path.join(path.dirname(wsxCli), "rename-goal.md");
  fs.writeFileSync(goal, "Work out the fee table.\n");
  const staged = cli.env.XDG_STATE_HOME;
  const chatJson = (name) => path.join(staged, fs.readdirSync(staged, { recursive: true }).find((file) => file.endsWith(path.join("chats", name, "chat.json"))));
  chatCmd("new", "tuning", "--goal", goal, "--agent", "haiku-chat", "-p", "calm");
  chatCmd("rename", "tuning", "  Fee table  ", "-p", "calm");
  chatCmd("new", "shared", "--goal", goal, "--agent", "haiku-chat", "-p", "plans");
  {
    const file = chatJson("shared");
    const body = JSON.parse(fs.readFileSync(file));
    body.repos.push(JSON.parse(fs.readFileSync(chatJson("tuning"))).repos[0]);
    fs.writeFileSync(file, JSON.stringify(body));
  }
  const homeRow = (name) => `[...document.querySelectorAll('.home-rows .chat-row')].find((r) => r.getAttribute('aria-label').startsWith('Chat ${name} of'))`;
  await resize([390, 844, 2]);
  await go("#/");
  // ^ The hand-written `repos` sends no event: the page may hold the rows it fetched on `chat new`
  // just before it, so read Home again.
  await send("Page.reload");
  await until(`!!(${homeRow("Fee table")}) && !!(${homeRow("shared")})`, "Home did not list both chats after a reload");
  const lines3 = await evaluate(`['Fee table', 'shared'].map((name) => { const rows = [...document.querySelectorAll('.home-rows .chat-row')].filter((r) => r.getAttribute('aria-label').startsWith('Chat ' + name + ' of')); return { name: rows[0].querySelector('.row-label').textContent, projects: rows[0].querySelector('.row-projects').textContent, context: rows[0].querySelector('.row-context').textContent.trim(), copies: rows.length }; })`);
  if (lines3[0].projects !== "calm" || lines3[0].context !== "Work out the fee table." || lines3[1].projects !== "plans, calm" || lines3.some((line) => line.copies !== 1))
    await fail(`Home lists the titled chat and the chat of two projects as ${JSON.stringify(lines3)}`);
  if (await evaluate("[...document.querySelectorAll('.home-rows .home-row')].some((row) => row.querySelector('.row-projects'))")) await fail("a project's home row has a projects line");
  // ^ A title the rule refuses is 400 with its reason; the id stays what `chat list` and the routes name.
  const refused = await evaluate(`fetch('api/tasks/${project}/chats/tuning/rename', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ title: 'x'.repeat(41) }) }).then(async (r) => ({ status: r.status, body: await r.json() }))`);
  if (refused.status !== 400 || !/at most 40/.test(JSON.stringify(refused.body))) await fail(`a 41-character title answered ${JSON.stringify(refused)}`);
  const kept = JSON.parse(chatCmd("list", "--json", "-p", "calm")).chats.find((chat) => chat.name === "tuning");
  if (kept?.title !== "Fee table" || kept.shown !== "Fee table" || kept.projects.join() !== "calm") await fail(`chat list names the renamed chat as ${JSON.stringify(kept)}`);
  // ^ The room: the shown name and the projects as the small second line.
  await go("#/c/shared");
  await until("document.querySelector('.bar-label')?.textContent === 'shared' && !!document.querySelector('.bar-projects')", "the chat room's header has no projects line");
  if (!(await text(".bar-projects").then((words) => words[0])).startsWith("plans, calm · ")) await fail(`the room header's projects: ${await text(".bar-projects")}`);
  for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`chat-room-projects-${scheme}`); }
  await inScheme("dark");
  // ^ Rename chat in the ⋯ menu, before Close chat: the sheet, then the room and Home read the new name.
  await click(".bar .more-button");
  if ((await evaluate("[...document.querySelectorAll('.bar .more-menu [role=menuitem]')].map((item) => item.textContent.trim()).join()")) !== "Rename chat,Close chat") await fail("the chat's ⋯ menu is not Rename chat, Close chat");
  await evaluate("[...document.querySelectorAll('.bar .more-menu [role=menuitem]')].find((item) => item.textContent.trim() === 'Rename chat').click()");
  await until("!!document.querySelector('dialog[open] input[name=title]')", "Rename chat opened no sheet");
  for (const scheme of ["dark", "light"]) { await inScheme(scheme); await shot(`rename-chat-${scheme}`); }
  await inScheme("dark");
  await evaluate(`(() => { const input = document.querySelector('dialog[open] input[name=title]'); input.value = 'Fee table 2'; input.form.requestSubmit(); })()`);
  await until("document.querySelector('.bar-label')?.textContent === 'Fee table 2' && !document.querySelector('dialog[open]')", "the room did not show the new name", 30);
  if (JSON.parse(chatCmd("list", "--json", "-p", "plans")).chats.find((chat) => chat.name === "shared")?.title !== "Fee table 2") await fail("Save did not set the title");
  await go("#/");
  await until(`!!(${homeRow("Fee table 2")})`, "Home shows no new name");
  chatCmd("rename", "shared", "", "-p", "plans");
  if (JSON.parse(chatCmd("list", "--json", "-p", "plans")).chats.find((chat) => chat.name === "shared")?.shown !== "shared") await fail("an empty title did not show the id again");
  await until(`!!(${homeRow("shared")})`, "Home shows no cleared name", 30);
  // ^ The list as the owner reads it, at the two phone widths and at 1280 px, in both schemes.
  for (const next of [[375, 812, 2], [390, 844, 2], [1280, 800, 1]]) {
    await resize(next);
    for (const scheme of ["dark", "light"]) {
      await inScheme(scheme);
      await shot(`home-chats-${scheme}`);
    }
  }
  await inScheme("dark");
  // ^ The close writes the file first, then tells the main chat; with no manager host here that tell can fail. The chat is closed either way, which `chat list` says.
  for (const [name, owner] of [["tuning", "calm"], ["shared", "plans"]]) {
    let said = "";
    try { chatCmd("close", name, "-p", owner); } catch (error) { said = String(error.stderr); }
    const state = JSON.parse(chatCmd("list", "--json", "-p", owner)).chats.find((chat) => chat.name === name)?.state;
    if (state !== "closed") await fail(`chat close ${name} left it ${state}: ${said}`);
  }
}

// Chat unread is the server's `news` (the newest reply that is not quiet), read against what this
// device read: a ping, a quiet reply and the owner's own message are no news; a reply is.
{
  const state = JSON.parse(fs.readFileSync(wsxCli)).env.XDG_STATE_HOME;
  const found = fs.readdirSync(state, { recursive: true }).find((file) => file.endsWith(path.join("chats", "billing", "log.jsonl")));
  if (!found) await fail(`no log of the billing chat under ${state}`);
  let id = 9000;
  const append = (entry) => fs.appendFileSync(path.join(state, found), `${JSON.stringify({ unix_ms: Date.now(), ...entry })}\n`);
  const marked = async () => {
    // ^ Home is mounted afresh each time: the loop above leaves the page on Home, where go("#/") would change nothing.
    await go(chat);
    await until("!!document.querySelector('.composer-field')", "the manager's chat did not open for the chat dot");
    await go("#/");
    await until("!!document.querySelector('.home-row') && !document.querySelector('.composer-field')", "home did not replace the chat for the chat dot");
    await until("!!document.querySelector('.home-rows .chat-row')", "Home lost the chat for the chat dot");
    return count(".chat-row .news-mark");
  };
  // ^ The overview is the observer's (a poll behind the log), not read with the manager's chat any more:
  // wait until it holds the newest reply, then until the page does.
  const overviewReply = async (reply) => {
    for (let attempt = 0; attempt < 120; attempt++) {
      const last = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.chats.find((c) => c.name === 'billing')?.last_reply ?? null)`);
      if (last === reply) return;
      await pause(500);
    }
    await fail(`the overview never listed the reply ${JSON.stringify(reply)}`);
  };
  await pause(50);
  append({ kind: "ping" });
  append({ kind: "message", id: ++id, from: "owner", text: "later" });
  append({ kind: "reply", id: ++id, to: [], text: "-", quiet: true });
  await overviewReply("-");
  if (await marked()) await fail("a ping, the owner's message or a quiet reply marks the chat unread");
  append({ kind: "reply", id: ++id, to: [], text: "billing has an answer" });
  await overviewReply("billing has an answer");
  await marked();
  await until("!!document.querySelector('.chat-row .news-mark')", "a chat's reply that is news shows no dot", 60);
}

// A chat's Home row counts its own pending approvals, as the first chat's row counts the
// project's (chats::approvals_of; docs/web-client-tasks.md "Home").
{
  const state = JSON.parse(fs.readFileSync(wsxCli)).env.XDG_STATE_HOME;
  const found = fs.readdirSync(state, { recursive: true }).find((file) => file.endsWith(path.join("chats", "billing", "log.jsonl")));
  // ^ Chats live in tasks/chats/<name>/; the approvals are in the store of the repo the chat works in (its chat.json).
  const repo = JSON.parse(fs.readFileSync(path.join(state, path.dirname(found), "chat.json"))).repos[0];
  const approvals = path.join(state, path.dirname(path.dirname(path.dirname(found))), repo, "approvals.jsonl");
  const line = (entry) => fs.appendFileSync(approvals, `${JSON.stringify(entry)}\n`);
  // ^ billing's row, by its name: other chats' rows may count their own items. A chat's count is every item that waits in it
  // (wsx-core needs::chat_counts), so the check compares with the count before the approval, not with none.
  const billingRow = `[...document.querySelectorAll('.home-rows .chat-row')].find((row) => row.getAttribute('aria-label').startsWith('Chat billing of'))`;
  const chatCount = `Number(${billingRow}?.querySelector('.tray[data-kind=you] .tray-count')?.textContent || 0)`;
  const firstCount = `(document.querySelector('.home-rows .row[data-key="${project}"] .tray[data-kind=you] .tray-count')?.textContent ?? '')`;
  await resize([390, 844, 2]);
  await go("#/");
  await until(`!!(${billingRow})`, "Home lists no row for billing");
  const own = await evaluate(chatCount);
  const before = await evaluate(firstCount);
  line({ kind: "request", id: "a9001", action: "push", chat: "billing", unix_ms: Date.now() });
  await until(`${chatCount} === ${own + 1}`, "the chat's row shows no pending approval of its own", 30);
  if ((await evaluate(firstCount)) !== before) await fail("a chat's approval counted on the first chat's row");
  await shot("chats-home-approval");
  // ^ A chat that is not the main chat shows the same state on Home (task 510, owner 5329): the row of billing is
  // built as the main chat's is, so its manager's turn shows the typing dots, with its name, the same as the home row's.
  {
    await resize([390, 844, 2]);
    await go("#/");
    await until("!!document.querySelector('.home-rows .chat-row')", "Home lists no chat row for the working chat");
    const pageStore = `import(new URL("store.js", [...document.scripts].find((script) => script.type === 'module').src))`;
    // ^ Staged on the page's store: every main chat and billing run a turn (the server side is the tasks event's rows, test-web-client.py).
    const working = (busy) => evaluate(`(async () => {
      const { state, update } = await ${pageStore};
      update({ tasks: Object.fromEntries(Object.entries(state.tasks).map(([id, tasks]) => [id, { ...tasks, chats: (tasks.chats ?? []).map((chat) => ({ ...chat, busy: ${busy} && (chat.main || chat.name === 'billing') })) }])) });
    })()`);
    const typing = () => evaluate(`({ home: document.querySelectorAll('.home-rows .home-row .row-typing .typing-dot').length > 0,
      chats: [...document.querySelectorAll('.home-rows .chat-row')].filter((link) => link.querySelector('.row-typing')).map((link) => link.getAttribute('aria-label').split(' of ')[0]) })`);
    await working(true);
    await until(`!!document.querySelector('.home-rows .chat-row .row-typing .typing-dot')`, "a working chat's Home row shows no typing dots");
    const dots = await typing();
    if (!dots.home || dots.chats.join() !== "Chat billing") await fail(`the working rows on Home are ${JSON.stringify(dots)}: the main chat and billing should both type`);
    for (const scheme of ["light", "dark"]) { await inScheme(scheme); await shot(`home-working-chat-${scheme}`); }
    await inScheme("dark");
    await working(false);
    await until("!document.querySelector('.home-rows .row-typing')", "the typing dots stayed after the turns ended");
  }
  // ^ One For you list (docs/web-client-tasks.md "Home"): the row on top of Home counts what waits in every chat, and
  // the list it opens holds exactly those items by chat: the first chat's questions, approvals and checks, and billing's approval.
  const youRow = '.home-rows [data-key="for-you"]';
  // ^ The first chat's item is staged here: its earlier approvals and checks are settled by now, and a worker that
  // ended by chance (ui #6, a WAIT that gave up mid-run) was what the list counted before (2026-11-23).
  {
    const state = JSON.parse(fs.readFileSync(wsxCli)).env.XDG_STATE_HOME;
    const found = fs.readdirSync(state, { recursive: true }).find((file) => file.endsWith(path.join("chats", "billing", "log.jsonl")));
    const repo = JSON.parse(fs.readFileSync(path.join(state, path.dirname(found), "chat.json"))).repos[0];
    const approvals = path.join(state, path.dirname(path.dirname(path.dirname(found))), repo, "approvals.jsonl");
    fs.appendFileSync(approvals, `${JSON.stringify({ kind: "request", id: "a9002", action: "push", chat: "ui", unix_ms: Date.now() })}\n`);
  }
  // ^ The row was there before for the other chats: wait until it counts the staged ui approval, so
  // the row and the list below are read after the same change.
  await untilApi(`fetch('api/tasks/for-you').then((r) => r.json()).then((served) => served.some((entry) => entry.chat === "ui")
    && document.querySelector('${youRow} .row-context')?.textContent.includes(\`in \${served.length} chats\`))`, "Home's For you row never counted the staged ui approval", 30);
  const homeWords = await evaluate(`document.querySelector('${youRow} .row-context').textContent`);
  const [, homeItems, homeChats] = /^(\d+) items? in (\d+) chats?: \d+ (?:questions?|approvals?|to land|to close|checks?|stopped)/.exec(homeWords) ?? [];
  if (!homeItems || Number(homeChats) < 2) await fail(`Home's For you row reads ${JSON.stringify(homeWords)}`);
  const served = await evaluate("fetch('api/tasks/for-you').then((r) => r.json())");
  const entryItems = (entry) => entry.needs.length + entry.asks.length + entry.check_items.length;
  if (served.reduce((sum, entry) => sum + entryItems(entry), 0) !== Number(homeItems) || served.length !== Number(homeChats)) await fail(`the For you row says ${homeWords} but the list holds ${JSON.stringify(served.map((entry) => [entry.chat, entryItems(entry)]))}`);
  // ^ The same set as the server's chat counts (wsx-core needs::chat_counts): no second rule.
  const counted = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.chats.map((row) => [row.name, row.counts.needs + row.counts.check]))`);
  for (const entry of served.filter((entry) => entry.project === project)) {
    if (counted.find((row) => row[0] === entry.chat)?.[1] !== entryItems(entry)) await fail(`the chat ${entry.chat} lists ${entryItems(entry)} items but its counts say ${JSON.stringify(counted)}`);
  }
  for (const next of [[390, 844, 2], [1280, 800, 1]]) {
    await resize(next);
    await go("#/");
    await until(`!!document.querySelector('${youRow}')`, "Home lost its For you row after a resize");
    for (const scheme of ["light", "dark"]) { await inScheme(scheme); await shot(`for-you-home-${scheme}`); }
    const [, nowItems, nowChats] = /^(\d+) items? in (\d+) chats?/.exec(await evaluate(`document.querySelector('${youRow} .row-context').textContent`)) ?? [];
    // ^ Home's row and the list read the same store.forYou: compare what Home says now with the list it opens, not with the first read.
    await click(`${youRow} a`);
    await until("!!document.querySelector('.reservoir-list[aria-label=\"For you\"] .need')", "the For you row opened no list");
    const listed = await evaluate("({ items: document.querySelectorAll('.reservoir-list[aria-label=\"For you\"] .need').length, chats: document.querySelectorAll('.reservoir-list[aria-label=\"For you\"] .reservoir-band').length })");
    // ^ The list has one row for each task that waits, whatever it holds, and one for each approval and question.
    const rowCount = await evaluate("fetch('api/tasks/for-you').then((r) => r.json()).then((chats) => chats.reduce((sum, entry) => sum + entry.task_asks.length + entry.asks.length + entry.needs.filter((need) => need.kind === 'approval').length, 0))");
    if (listed.items !== rowCount || listed.chats !== Number(nowChats)) {
      const bands = await evaluate("[...document.querySelectorAll('.reservoir-list[aria-label=\"For you\"] .reservoir-band, .reservoir-list[aria-label=\"For you\"] .need')].map((row) => row.textContent.trim().slice(0, 60))");
      const again = await evaluate("fetch('api/tasks/for-you').then((r) => r.json()).then((chats) => chats.map((entry) => [entry.project, entry.chat, entry.needs.length, entry.asks.length, entry.check_items.length]))");
      await fail(`the For you list has ${JSON.stringify(listed)}, Home's row said ${nowItems} items in ${nowChats} chats at ${next.join("x")}; list rows ${JSON.stringify(bands)}; server ${JSON.stringify(again)}`);
    }
    for (const scheme of ["light", "dark"]) { await inScheme(scheme); await shot(`for-you-list-${scheme}`); }
    await go(chat);
    await until("!!document.querySelector('.composer-field')", "the first chat did not open for its Tasks list");
    await until("!!document.querySelector('.pill[data-kind=you]')", async () => `the chat's For you pill is not drawn at ${next.join("x")}: the server holds ${JSON.stringify(await evaluate("fetch('api/tasks/for-you').then((r) => r.json()).then((chats) => chats.map((entry) => [entry.project, entry.chat, entry.home, entry.needs.length, entry.asks.length, entry.check_items.length]))"))}, the chat's counts ${JSON.stringify(await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.chats.map((row) => [row.name, row.home, row.counts]))`))}, the pills ${JSON.stringify(await evaluate("[...document.querySelectorAll('.pill')].map((pill) => pill.getAttribute('aria-label'))"))}`, 300);
    // ^ The pill follows the chat's overview, read after the page opens: wait for it before reading its count.
    await openReservoir("tasks");
    if ((await evaluate("document.querySelector('.reservoir-list .need .row-label')?.textContent")) !== `${await evaluate("document.querySelector('.pill[data-kind=you]').getAttribute('aria-label').match(/\\d+/)[0]")} wait for you`) await fail("the Tasks list has no row \"N wait for you\" first");
    for (const scheme of ["light", "dark"]) { await inScheme(scheme); await shot(`tasks-wait-row-${scheme}`, ".composer-send"); }
    await inScheme("dark");
    // ^ The open For you list (task 510, owner 5622) has rows with actions.
    await openReservoir("you");
    await until("document.querySelectorAll('.reservoir .need .need-action').length > 0", async () => `the open For you list has no row with actions: its rows ${JSON.stringify(await evaluate("[...document.querySelectorAll('.reservoir .need, .reservoir-band')].map((row) => row.className + ': ' + row.textContent.trim().slice(0, 50))"))}, the server holds ${JSON.stringify(await evaluate("fetch('api/tasks/for-you').then((r) => r.json()).then((chats) => chats.map((entry) => [entry.project, entry.chat, entry.needs.length, entry.asks.length, entry.check_items.length]))"))}, the page is ${JSON.stringify(await evaluate("[location.hash, innerWidth, document.querySelector('.reservoir')?.outerHTML.slice(0, 400)]"))}`);
    for (const scheme of ["light", "dark"]) { await inScheme(scheme); await shot(`for-you-open-${scheme}`); }
    await inScheme("dark");
  }
  await resize([390, 844, 2]);
  line({ kind: "decision", id: "a9001", approved: false, outcome: "dropped; the check is done", unix_ms: Date.now() });
  await until(`${chatCount} === ${own}`, "the chat's row kept a decided approval", 30);
}

// New chat (docs/web-client-tasks.md "Home"): the + on Home opens a sheet with the projects, then a
// name (focused, with its rule as a hint), an optional goal and an agent whose Default names the
// manager's; a bad or an open name is refused in the sheet before it asks; Create makes the chat.
{
  const sheet = "dialog.sheet[open]";
  const open = async () => {
    await go("#/");
    await until("!!document.querySelector('.home-row')", "Home did not open for New chat");
    await click('[aria-label="New chat"]');
    await until(`!!document.querySelector('${sheet} select[name=project]')`, "the + opened no New chat sheet");
  };
  const choose = (name, value) => evaluate(`(() => { const field = document.querySelector('${sheet} [name=${name}]'); field.value = ${JSON.stringify(value)}; field.dispatchEvent(new Event(field.tagName === 'SELECT' ? 'change' : 'input', { bubbles: true })); })()`);
  const note = () => evaluate(`(() => { const node = document.querySelector('${sheet} .field-note'); return { text: node.textContent, alert: node.getAttribute('role'), invalid: document.querySelector('${sheet} input[name=name]').getAttribute('aria-invalid') }; })()`);
  await open();
  await until(`!!document.querySelector('${sheet} select[name=agent] option[value="haiku-chat"]')`, "the New chat sheet lists no agents", 30);
  const fields = await evaluate(`({ projects: [...document.querySelectorAll('${sheet} select[name=project] option')].map((option) => option.textContent), goal: document.querySelector('${sheet} textarea[name=goal]').disabled, agents: [...document.querySelectorAll('${sheet} select[name=agent] option')].map((option) => option.value),
    standard: document.querySelector('${sheet} select[name=agent] option').textContent, button: document.querySelector('${sheet} button[type=submit]').textContent, plus: document.querySelectorAll('[aria-label="Add project"]').length,
    focus: document.activeElement?.name, placeholder: document.querySelector('${sheet} input[name=name]').placeholder, hint: document.querySelector('${sheet} .field-note').textContent, agentDisabled: document.querySelector('${sheet} select[name=agent]').disabled })`);
  if (fields.goal || fields.agentDisabled || fields.button !== "Create" || fields.focus !== "name" || !fields.placeholder || !fields.hint || !/^Default \(.+\)$/.test(fields.standard) || !fields.agents.includes("haiku-chat") || fields.plus
    || fields.projects.some((name, at) => name === "Add project…" && at !== fields.projects.length - 1)) await fail(`the New chat sheet is ${JSON.stringify(fields)}`);
  await shot("new-chat");
  // ^ No name is refused in the sheet, which stays open and keeps the name field focused.
  await choose("project", String(project));
  await evaluate(`document.querySelector('${sheet} form').requestSubmit()`);
  await until(`/required/.test(document.querySelector('${sheet} .field-note')?.textContent ?? '')`, "an empty name showed no refusal");
  if (!(await evaluate(`document.activeElement?.name === 'name' && location.hash !== '${chat}'`))) await fail("an empty name left the name field or the sheet");
  // ^ A name makes the chat with its goal and agent, and opens it, titled by its name.
  await choose("name", "QA");
  if ((await evaluate(`document.querySelector('${sheet} input[name=name]').value`)) !== "qa") await fail("the name was not lower-cased as typed");
  await choose("goal", "Check the release notes.\nSecond line.");
  await choose("agent", "haiku-chat");
  await evaluate(`document.querySelector('${sheet} form').requestSubmit()`);
  await until(`location.hash === '#/c/qa' && document.querySelector('.bar-label')?.textContent === 'qa'`, "the new chat did not open under its name", 30);
  const made = await evaluate(`fetch('api/tasks/${project}').then((r) => r.json()).then((data) => data.chats.find((chat) => chat.name === 'qa'))`);
  if (!made || made.goal !== "Check the release notes.") await fail(`the new chat is ${JSON.stringify(made)}`);
  // ^ An open name and a name the store would refuse are refused in the sheet, with no request.
  const asked = await evaluate("performance.getEntriesByType('resource').filter((entry) => /\\/chats$/.test(entry.name)).length");
  await open();
  await choose("project", String(project));
  for (const [typed, words] of [["qa", /already open/], ["9lives", /a-z, 0-9 and -/], ["manager", /first chat/]]) {
    await choose("name", typed);
    // ^ The sheet reads the project's open chats again as it opens: wait for that read before the name is judged.
    await until(`${words}.test(document.querySelector('${sheet} .field-note')?.textContent ?? '')`, `"${typed}" is not refused in the sheet: ${JSON.stringify(await note())}`);
    const refused = await note();
    if (!words.test(refused.text) || refused.alert !== "alert" || refused.invalid !== "true") await fail(`"${typed}" is not refused in the sheet: ${JSON.stringify(refused)}`);
    await evaluate(`document.querySelector('${sheet} form').requestSubmit()`);
    await pause(200);
    if (!(await evaluate(`!!document.querySelector('${sheet}')`))) await fail(`"${typed}" closed the sheet`);
  }
  await shot("new-chat-refused");
  if ((await evaluate("performance.getEntriesByType('resource').filter((entry) => /\\/chats$/.test(entry.name)).length")) !== asked) await fail("a refused name was sent to the server");
  await choose("name", "fresh");
  if ((await note()).alert) await fail("a good name is still refused");
  await evaluate(`document.querySelector('${sheet} form').closest('dialog').close()`);
  await until("!document.querySelector('dialog.sheet')", "the New chat sheet stayed open");
  // ^ Close chat (docs/tasks.md "Chats"): the chat's ⋯ menu, one confirm, then Home without its
  // row; `wsx chat list` has it closed. The first chat's top row has no Close chat.
  const menuItems = () => evaluate("[...document.querySelectorAll('.bar .more-menu [role=menuitem]')].map((item) => item.textContent.trim())");
  await go(`#/p/${project}`);
  await until(`location.hash === '${chat}'`, "the old route #/p/<id> did not redirect to the main chat");
  await go(`#/p/${project}/t/2`);
  await until(`location.hash === '${page(2)}'`, "the old route #/p/<id>/t/<n> did not redirect to the sheet over the main chat");
  await go(`#/p/${project}`);
  await until(`location.hash === '${chat}'`, "the sheet's old route left the main chat");
  await until("!!document.querySelector('.bar .more-button')", "the manager chat has no ⋯ menu");
  await click(".bar .more-button");
  if ((await menuItems()).includes("Close chat")) await fail(`the first chat offers ${await menuItems()}`);
  await go(`#/p/${project}/c/qa`);
  await until("location.hash === '#/c/qa'", "the old route #/p/<id>/c/<chat> did not redirect to #/c/<chat>");
  await until("document.querySelector('.bar-label')?.textContent === 'qa' && !!document.querySelector('.bar .more-button')", "the qa chat has no ⋯ menu");
  await click(".bar .more-button");
  // ^ The open menu renders after the click: wait for its items, not one read.
  await until("[...document.querySelectorAll('.bar .more-menu [role=menuitem]')].map((item) => item.textContent.trim()).join() === 'Rename chat,Close chat'", async () => `the qa chat's menu is ${await menuItems()}`);
  await evaluate("[...document.querySelectorAll('.bar .more-menu [role=menuitem]')].find((item) => item.textContent.trim() === 'Close chat').click()");
  await until(`!!document.querySelector('${sheet} #dialog-title')`, "Close chat asked nothing");
  const asks = await evaluate(`({ title: document.querySelector('${sheet} #dialog-title').textContent, text: document.querySelector('${sheet} p').textContent,
    buttons: [...document.querySelectorAll('${sheet} button')].map((button) => button.textContent) })`);
  if (asks.title !== "Close qa?" || asks.text !== "Its log and notes stay; New chat with the same name opens it again." || asks.buttons.join() !== "Cancel,Close chat") await fail(`the Close chat confirm is ${JSON.stringify(asks)}`);
  await shot("close-chat");
  await evaluate(`[...document.querySelectorAll('${sheet} button')].find((button) => button.textContent === 'Close chat').click()`);
  await until(`location.hash === '#/' && !!document.querySelector('.home-row') && !document.querySelector('.row:has(.chat-row)[data-key="${project}/c/qa"]')`, "Close chat did not go Home without the qa row", 30);
  const cli = JSON.parse(fs.readFileSync(wsxCli));
  const listed = JSON.parse(execFileSync(cli.wsx, ["chat", "list", "--json", "-p", "ui"], { env: cli.env, cwd: cli.cwd, stdio: "pipe" }));
  if (listed.chats.find((chat) => chat.name === "qa")?.state !== "closed") await fail(`chat list after Close chat: ${JSON.stringify(listed)}`);
}

phase("Session news: the host's post for a session that needs the o");
// --- Session news: the host's post for a session that needs the owner links to that session
// (docs/tasks.md "Session news"). The fixture's host posts it when this file is written.
await go(chat);
await until("!!document.querySelector('.log .bubble')", "the chat did not open for the session news");
fs.writeFileSync(newsFile, "post");
for (let waited = 0; !fs.existsSync(`${newsFile}.done`); waited += 200) {
  if (waited > 120_000) await fail("the session news was not posted");
  await pause(200);
}
const newsSession = fs.readFileSync(`${newsFile}.done`, "utf8");
await until(`!!document.querySelector('.log .bubble a[href="#/s/${newsSession}/chat"]')`, "the session news shows no link to its session", 30);
const newsLine = await evaluate(`document.querySelector('.log .bubble a[href="#/s/${newsSession}/chat"]').closest('.bubble-box').textContent.trim()`);
if (newsLine !== "claude in old-work needs input") await fail(`the session news reads "${newsLine}"`);
await shot("session-news");
await evaluate(`document.querySelector('.log .bubble a[href="#/s/${newsSession}/chat"]').click()`);
await until(`location.hash === '#/s/${newsSession}/chat'`, "the link of the session news did not open its chat");
await go(chat);

// ^ The 401s are expected, and so is the 404 of the Routines block's probe of a project outside the grant.
phase("A message a routine wrote (a digest: wsx posts it with no ag");
// --- A message a routine wrote (a digest: wsx posts it with no agent turn) carries the routine mark and
// does not ask the owner, in both schemes.
{
  const cli = JSON.parse(fs.readFileSync(wsxCli));
  execFileSync(cli.wsx, ["task", "digest", "-p", "plans", "--since", "0"], { env: cli.env, cwd: cli.cwd, stdio: "pipe" });
  await go(plansChat);
  await until("!!document.querySelector('.bubble[data-routine]')", "the digest's bubble has no routine mark", 30);
  const look = () => evaluate("({ asks: document.querySelector('.bubble[data-routine]').hasAttribute('data-asks') })");
  for (const scheme of ["dark", "light"]) {
    await inScheme(scheme);
    const seen = await look();
    if (seen.asks) await fail(`the routine message asks the owner in the ${scheme} scheme: ${JSON.stringify(seen)}`);
    await shot(`routine-message-${scheme}`);
  }
  await inScheme("dark");
  // ^ Any wsx post has it, not only the digest's: a routine other than the digest, such as the retrospect,
  // posts under its own events text (`wsx task post --title`, docs/tasks.md "Routines").
  const before = await count(".bubble[data-routine]");
  execFileSync(cli.wsx, ["task", "post", "-p", "plans", "--title", "retrospect"], { env: cli.env, cwd: cli.cwd, input: "Since the last post: $0.10\n", stdio: "pipe" });
  await until(`document.querySelectorAll('.bubble[data-routine]').length === ${before + 1}`, "the retrospect's post has no routine mark", 30);
  const retro = await evaluate(`({ text: [...document.querySelectorAll('.bubble[data-routine]')].at(-1).textContent })`);
  if (!retro.text.includes("Since the last post")) await fail(`the retrospect post is ${JSON.stringify(retro)}`);
  // ^ `post` is the host's flag on what `post()` wrote, not a guess from the reply's fields.
  const replies = (await chatRows(plansArg)).filter((row) => row.author === "manager" && row.kind === "message");
  const posted = replies.filter((row) => row.post);
  if (!posted.at(-1)?.text.includes("Since the last post") || posted.length < 2 || posted.length === replies.length) await fail(`plans' post rows are ${JSON.stringify(posted.map((row) => row.text.slice(0, 40)))} of ${replies.length} replies`);
  await shot("routine-message-retrospect");
  // ^ A post with a level (`wsx task post --level warn|bad`) says it in its tag, in both schemes (docs/web-client-tasks.md "Task notifications").
  for (const [level, word] of [["warn", "Warn"], ["bad", "Bad"]]) {
    execFileSync(cli.wsx, ["task", "post", "-p", "plans", "--title", `guard ${level}`, "--level", level], { env: cli.env, cwd: cli.cwd, input: `memory over the limit (${level})\n`, stdio: "pipe" });
    await until(`!!document.querySelector('.bubble[data-level=${level}]')`, `the ${level} post has no level mark`, 30);
    for (const scheme of ["dark", "light"]) {
      await inScheme(scheme);
      const seen = await evaluate(`(() => { const bubble = document.querySelector('.bubble[data-level=${level}]');
        return { tag: bubble.querySelector('.bubble-tag').textContent, label: bubble.getAttribute('aria-label'), text: bubble.textContent }; })()`);
      if (seen.tag !== word || !seen.label.endsWith(`, ${word}`) || !seen.text.includes(`memory over the limit (${level})`)) await fail(`the ${level} post in the ${scheme} scheme: ${JSON.stringify(seen)}`);
    }
    await shot(`post-level-${level}`);
  }
  await inScheme("dark");
}

const defects = problems.filter((problem) => !/status of 401/.test(problem) && !/status of 404.*\/api\/tasks\/999999\/routines/.test(problem) && !/status of 400.*\/routines\/nightly\/explode/.test(problem) && !/status of 400.*\/chats\/tuning\/rename/.test(problem) && !/status of 403.*\/api\/files\?project=\d+&path=$/.test(problem));
// ^ The header-position block opens Files on a site without the files grant; its bar is what it checks.
if (defects.length) await fail(`console errors: ${defects.join(" | ")}`);
fs.writeFileSync(path.join(captures, "tasks-audits.json"), JSON.stringify(audits, null, 1));
// ^ Last: its 35 messages keep the manager busy for a while.
await resize([390, 844, 2]);
await go(chat);
await until("!!document.querySelector('.pill')", "the ui chat did not come back");
// A long chat renders its newest 60 rows; "Show N earlier" adds rows above and keeps the reader
// on the row they read (docs/web-client.md "Screens").
const named = "document.querySelectorAll('.log > [data-key]').length";
// ^ The messages go through the CLI: the web's send budget (20, then one every 3 s) would hold 15 of
// the 35, and each refused send is retried by `watchFetch` and counts against the page's 240 requests a minute.
{
  const cli = JSON.parse(fs.readFileSync(wsxCli));
  for (let n = 0; n < 35; n++) execFileSync(cli.wsx, ["chat", "say", `NOOP ${n}`, "--json", "-p", "ui"], { env: cli.env, cwd: cli.cwd, stdio: "pipe" });
}
await until(`!document.querySelector('.log .typing')`, "the manager did not answer the long chat", 120);
// ^ Read to the end and opened again: nothing unread, so the window is the newest 60 rows.
await toLatest("390 px");
await pause(500);
await reopen("390 px");
for (let n = 0; n < 50 && !(await count(".log-earlier")); n++) await pause(100);
if (!(await count(".log-earlier"))) await fail(`a long chat shows no Show earlier: ${await evaluate(`JSON.stringify({ named: ${named}, rows: document.querySelector('.log').children.length,
  last: [...document.querySelectorAll('.log > [data-key]')].slice(-3).map((node) => node.dataset.key), fresh: !!document.querySelector('.log-new'), note: document.querySelector('.log > .note')?.textContent ?? null })`)}`);
await pause(500);
const rendered = await evaluate(named);
if (rendered > 61) await fail(`a long chat renders ${rendered} rows`);
await evaluate("document.querySelector('.log').scrollTop = 0");
await pause(300);
const reading = await rowInView();
await click(".log-earlier");
await until(`${named} > ${rendered}`, "Show earlier added no rows");
await pause(300);
const shifted = (await rowAt(reading.key)) - reading.down;
if (Math.abs(shifted) > 2) await fail(`Show earlier moved the row in view by ${shifted} px`);
await toLatest("390 px");
await jumpRounds("390 px, long chat");
phase("The manager quotes an earlier message by id (docs/tasks.md M");
// --- The manager quotes an earlier message by id (docs/tasks.md "Chat host"): its reply shows the
// quote as one line over its words, and a tap goes to the quoted message.
const sayAgain = async (words) => {
  const status = await say(words);
  if (status !== 200) await fail(`the manager was not told ${JSON.stringify(words)}: ${status}`);
};
await sayAgain("the plan is on the overview");
await until("[...document.querySelectorAll('.log .bubble[data-side=out]')].some((node) => node.textContent.includes('the plan is on the overview'))", "the message to be quoted did not show");
const planId = (await chatRows()).filter((row) => row.kind === "message" && row.author === "owner" && row.text === "the plan is on the overview").at(-1).id;
await sayAgain(`QUOTE ${planId} still waiting on #8`);
await until("[...document.querySelectorAll('.log .bubble[data-side=in] button.quote')].at(-1)?.textContent === 'the plan is on the overview' && !document.querySelector('.log .typing')", "the manager's quote did not show", 120);
const quoted = await evaluate(`(() => { const button = [...document.querySelectorAll('.log .bubble[data-side=in] button.quote')].at(-1);
  return { quote: button.textContent, body: button.closest('.bubble-body').textContent.trim(), blockquote: !!button.closest('.bubble-body').querySelector('blockquote') }; })()`);
if (quoted.quote !== "the plan is on the overview" || !quoted.body.endsWith("still waiting on #8") || quoted.blockquote) await fail(`the manager's quote shows ${JSON.stringify(quoted)}`);
await shot("manager-quote", ".composer-send");
const jumped = await evaluate(`(() => { [...document.querySelectorAll('.log .bubble[data-side=in] button.quote')].at(-1).click();
  return document.querySelector('.log .bubble[data-found]')?.textContent.trim() ?? null; })()`);
if (!jumped?.includes("the plan is on the overview")) await fail(`a tap on the manager's quote marks ${JSON.stringify(jumped)}`);
// ^ The found mark goes after 2 s, also under reduced motion.
await until("!document.querySelector('.log > [data-found]')", "the found mark did not go after 2 s", 50);
await setMotion("reduce");
await evaluate(`[...document.querySelectorAll('.log .bubble[data-side=in] button.quote')].at(-1).click()`);
await until("!!document.querySelector('.log > [data-found]')", "a tap on the quote did not mark under reduced motion");
await shot("found-tint", ".composer-send");
await until("!document.querySelector('.log > [data-found]')", "the found mark did not go under reduced motion", 50);
await setMotion("no-preference");
// ^ One cut of a quote, by characters (wsx-core `quote_of`): a line of emoji past 120 characters
// is cut the same in the row, on the page and in the manager's quote, so a tap finds its message.
{
  const wide = `${"🦀".repeat(70)} ${"x".repeat(60)}`;
  const cut = `${[...wide].slice(0, 119).join("").trimEnd()}…`;
  await sayAgain(wide);
  await until(`[...document.querySelectorAll('.log .bubble[data-side=out]')].some((node) => node.textContent.includes(${JSON.stringify("x".repeat(60))}))`, "the emoji message did not show");
  const row = (await chatRows()).findLast((row) => row.kind === "message" && row.author === "owner" && row.text === wide);
  const shown = row && await evaluate(`document.querySelector('.log > .bubble[data-key=${JSON.stringify(row.key)}]')?.dataset.quote ?? null`);
  if (row?.quote !== cut || shown !== cut) await fail(`the emoji message's quote is ${JSON.stringify({ row: row?.quote, shown })}, not ${JSON.stringify(cut)}`);
  await sayAgain(`QUOTE ${row.id} about the crabs`);
  await until(`[...document.querySelectorAll('.log .bubble[data-side=in] button.quote')].at(-1)?.textContent === ${JSON.stringify(cut)} && !document.querySelector('.log .typing')`, "the manager's quote of the emoji message did not show", 120);
  const found = await evaluate(`(() => { [...document.querySelectorAll('.log .bubble[data-side=in] button.quote')].at(-1).click();
    return document.querySelector('.log .bubble[data-found]')?.dataset.key ?? null; })()`);
  if (found !== row.key) await fail(`a tap on the quote of the emoji message marks ${JSON.stringify(found)}, not ${row.key}`);
}
phase("A * next to punctuation is no emphasis (docs/web-client-chat");
// --- A `*` next to punctuation is no emphasis (docs/web-client-chat.md "Markdown"): file globs an agent
// wrote without backticks keep their stars; `*word*`, `**two words**` and `_x_` are still emphasis.
{
  if (await say("GLOBS") !== 200) await fail("the message for a reply with globs was not taken");
  await until("!![...document.querySelectorAll('.log .bubble[data-side=in] .markdown')].find((node) => node.textContent.startsWith('Globs:')) && !document.querySelector('.log .typing')", "the reply with globs did not arrive", 120);
  const marks = await evaluate(`(() => { const root = [...document.querySelectorAll('.log .bubble[data-side=in] .markdown')].findLast((node) => node.textContent.startsWith('Globs:'));
    const [globs, words] = [...root.children]; const text = (selector) => [...words.querySelectorAll(selector)].map((node) => node.textContent);
    return { globs: globs.textContent, emphasis: globs.querySelectorAll('em, strong').length, em: text('em'), strong: text('strong') }; })()`);
  const want = "Globs: scanned for *.gguf up to 4 folder levels deep. Keep a model's mmproj-*.gguf and mtp-*.gguf draft.";
  if (marks.globs !== want || marks.emphasis || marks.em.join() !== "word,x" || marks.strong.join() !== "two words,Note:") await fail(`the markdown with globs reads ${JSON.stringify(marks)}`);
}
await toLatest("390 px");
// A ready task the manager created, in a project that does not land by itself, is the owner's to land: under For
// you with wsx-core's words, as any ready task (docs/tasks.md "Review": only auto land with checks has a review job).
const asked = await say('RUN wsx task new "WORK z.txt" --files z.txt -p ui');
if (asked !== 200) await fail(`the manager was not asked for a task: ${asked}`);
await openReservoir("you");
await until(`!![...document.querySelectorAll('.reservoir-list[aria-label="For you"] .need')].find((row) => /z\\.txt/.test(row.textContent) && /then Land|and Land/.test(row.textContent))`, "a manager-created ready task is not under For you with the land words", 900);
// ^ The manager turn, the worker's build and its checks on a loaded CI runner took over 30 s once.
{
  const id = Number((await evaluate(`[...document.querySelectorAll('.reservoir-list[aria-label="For you"] .need')].find((row) => /z\\.txt/.test(row.textContent)).querySelector('.task-number').textContent.match(/#\\d+/)[0]`)).replace("#", ""));
  const json = await evaluate(`fetch('api/tasks/${project}/t/${id}').then((r) => r.json()).then((view) => view.status)`);
  if (json.kind !== "ready") await fail(`the manager-created ready task reads ${JSON.stringify(json)}`);
}
phase("An overview over the cap: the sheet cuts it to 60 lines and ");
// --- An overview over the cap: the sheet cuts it to 60 lines and 4,000 characters and says so.
// ^ The file is written in `plans`' task folder, where no manager runs: the page only reads it.
{
  const cli = JSON.parse(fs.readFileSync(wsxCli));
  const shown = JSON.parse(execFileSync(cli.wsx, ["task", "show", "1", "--json", "-p", "plans"], { env: cli.env, cwd: cli.cwd, stdio: "pipe" }));
  fs.writeFileSync(path.join(path.dirname(path.dirname(shown.log)), "overview.md"), "# plans\n" + "a line of the overview\n".repeat(69));
}
// ^ Opened from plans' chat: the close is history back, which from ui's chat would return there.
await go(plansChat);
await go(`#/p/${plansArg}/page`);
await until("!!document.querySelector('dialog.task-sheet[open] .project-overview .over-limit')", "the over-cap overview shows no note", 60);
const cut = await evaluate("({ lines: (document.querySelector('.project-overview .task-body').textContent.match(/a line of the overview/g) ?? []).length, note: document.querySelector('.over-limit').textContent })");
if (cut.lines > 59 || !/Over the size limit/.test(cut.note)) await fail(`the over-cap overview is not cut: ${JSON.stringify(cut)}`);
await closeSheet("the page", plansChat);

phase("A task mention of another project (docs/web-client-tasks.md ");
// --- A task mention of another project (docs/web-client-tasks.md "Project screen"): ui and plans
// both have a #1. "plans #1" in ui's own reply and a bare #1 in plans' manager's message open plans'
// #1 in plans' chat; a bare #1 in ui's reply opens ui's #1; a sender the site does not grant leaves a
// bare #1 as text.
{
  const cli = JSON.parse(fs.readFileSync(wsxCli));
  const plansMark = "Compare plans #1 with #1 here";
  execFileSync(cli.wsx, ["task", "post", "-p", "ui", "--title", "task mentions"], { env: cli.env, cwd: cli.cwd, input: plansMark, stdio: "pipe" });
  const fromPlans = "Peer note: #1 waits for you";
  // ^ The chip reads "plans #1" there, so the bubble is found by the words after it.
  const peerWords = "waits for you";
  const pageModule = (name) => `import(new URL(${JSON.stringify(name)}, [...document.scripts].find((script) => script.type === 'module').src))`;
  // ^ plans' manager says it to ui's.
  const asked = await say(`RUN wsx chat say -p ui --from-chat "${fromPlans}" --json`, plansArg);
  if (asked !== 200) await fail(`plans' manager was not asked to write to ui's: ${asked}`);
  // ^ ui's own chat billing (made by the fixture) writes to ui's first chat: `peer:chat:billing` is no project's.
  const fromBilling = "Chat note: #1 is ours";
  const billingAsked = await evaluate(`fetch('api/tasks/${project}/say', { method: 'POST', headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ text: ${JSON.stringify(`RUN wsx chat say -p ui --from-chat "${fromBilling}" --json`)}, chat: 'billing' }) }).then((response) => response.status)`);
  if (billingAsked !== 200) await fail(`ui's chat billing was not asked to write to the first chat: ${billingAsked}`);
  await go(chat);
  // ^ What another chat said shows in a folded "Talked to <chat>" row (TalkLine): the helper opens every talk, then finds the
  // post's bubble or the message under its writer's name.
  const said = ".log .bubble, .log [data-talk] .reply-open";
  // ^ A run of three or more muted rows is a closed "N updates" fold that holds its Talked to rows: open every fold.
  const openTalks = "document.querySelectorAll('.log .fold-toggle[aria-expanded=\"false\"]').forEach((node) => node.click())";
  const findSaid = (needle) => `(() => { ${openTalks}; return [...document.querySelectorAll(${JSON.stringify(said)})].find((node) => node.textContent.includes(${JSON.stringify(needle)})); })()`;
  const chipsIn = (needle) => evaluate(`(() => { const bubble = ${findSaid(needle)};
    return bubble && { text: bubble.textContent.trim().replace(/\\s+/g, ' '),
      chips: [...bubble.querySelectorAll('a.task-chip')].map((chip) => ({ href: chip.getAttribute('href'), text: chip.textContent.trim(), label: chip.getAttribute('aria-label') })) }; })()`);
  const billingRows = () => evaluate(`fetch('api/tasks/${project}/chat?chat=billing').then((r) => r.json()).then((data) => JSON.stringify(data.rows.slice(-3)).slice(0, 1500))`).catch((error) => String(error));
  for (const [what, needle] of [["the post of wsx task post", plansMark], ["plans' manager's note", peerWords], ["the billing chat's note", fromBilling]]) {
    await until(`!!${findSaid(needle)}`, async () => `${what} did not reach ui's chat; billing's last rows: ${await billingRows()}`, 1200); }
  const own = await chipsIn(plansMark);
  if (own.chips.length !== 2 || own.chips[0].href !== `#/p/${plansArg}/t/1` || !/^plans #1$/.test(own.chips[0].text)
    || own.chips[1].href !== `${chat}/task/1` || own.chips[1].text !== "#1") await fail(`ui's own reply reads ${JSON.stringify(own)}`);
  const theirs = await chipsIn(peerWords);
  if (theirs.chips.length !== 1 || theirs.chips[0].href !== `#/p/${plansArg}/t/1` || !/^plans #1$/.test(theirs.chips[0].text)) await fail(`plans' message reads ${JSON.stringify(theirs)}`);
  // ^ The billing chat's bare #1 is ui's #1, and its name over the message is plain text, no link.
  const ours = await chipsIn(fromBilling);
  const billingName = await evaluate(`(() => { const bubble = ${findSaid(fromBilling)};
    return bubble && { link: !!bubble.querySelector('a.bubble-author, a.talk-name'), name: bubble.querySelector('.bubble-author, .talk-name')?.textContent.trim() ?? null }; })()`);
  if (ours.chips.length !== 1 || ours.chips[0].href !== `${chat}/task/1` || ours.chips[0].text !== "#1" || billingName?.link !== false) {
    await fail(`the billing chat's message reads ${JSON.stringify({ ours, billingName })}`);
  }
  await evaluate(`[...document.querySelectorAll('.log .bubble')].find((node) => node.textContent.includes(${JSON.stringify(plansMark)})).scrollIntoView({ block: 'center' })`);
  // ^ Not `shot`: the long chat holds the manager's `"hold": null` JSON reply, which its raw-null audit refuses.
  await capture(`${size[0]}x${size[1]}-task-mentions`);
  // ^ plans' message is under its agent's name, plain text; the link to plans' chat (docs/web-client-tasks.md "Project screen") is the
  // chat's name on the head of its talk line: a named link, a tap lands on plans' chat (its title and route); Back returns to ui's chat.
  const headOf = "bubble?.closest('[data-talk]')?.querySelector('.talk-bar a.talk-name')";
  const nameOf = `(() => { const bubble = ${findSaid(peerWords)};
    const writer = bubble?.querySelector('.bubble-author, .talk-name'), head = ${headOf};
    return writer && head && { writer: { tag: writer.tagName, href: writer.getAttribute('href'), text: writer.textContent.trim() },
      head: { tag: head.tagName, href: head.getAttribute('href'), label: head.getAttribute('aria-label'), text: head.textContent.trim() } }; })()`;
  const nameLink = await evaluate(nameOf);
  if (nameLink?.writer.tag !== "SPAN" || nameLink.writer.href !== null || nameLink.writer.text !== plansLead
    || nameLink.head.tag !== "A" || nameLink.head.href !== plansChat || nameLink.head.label !== "Open chat plans" || nameLink.head.text !== "plans") {
    await fail(`plans' name over its message reads ${JSON.stringify(nameLink)}`);
  }
  await evaluate(`${findSaid(peerWords)}.scrollIntoView({ block: 'center' })`);
  await capture(`${size[0]}x${size[1]}-peer-name`);
  await evaluate(`(() => { const bubble = ${findSaid(peerWords)}; ${headOf}.click(); })()`);
  await until(`location.hash === '${plansChat}' && document.querySelector('.bar-label')?.textContent === 'plans'`, "plans' name did not open plans' manager chat", 60);
  await evaluate("history.back()");
  await until(`location.hash === '${chat}' && [...document.querySelectorAll('.log .bubble')].some((node) => node.textContent.includes(${JSON.stringify(plansMark)}))`, "Back did not return to ui's chat from plans'", 100);
  // ^ A tap moves to plans' chat with #1's sheet over it; Back returns to ui's chat.
  await evaluate(`[...document.querySelectorAll('.log .bubble')].find((node) => node.textContent.includes(${JSON.stringify(plansMark)})).querySelector('a.task-chip').click()`);
  await until(`location.hash.endsWith('/task/1') && !!document.querySelector('dialog.task-sheet[open]')`, "plans #1 did not open from ui's chat", 60);
  // ^ The sheet shows "#1" until the task's detail is read; plans' #1 is the one that mentions "jump between projects".
  await until("/jump between projects/.test(document.querySelector('dialog.task-sheet[open]')?.textContent ?? '')", "the sheet is not plans' #1", 100);
  await evaluate("history.back()");
  await until(`location.hash === '${chat}'`, "Back did not return to ui's chat", 60);
  // ^ The own project's bare #1 opens ui's #1.
  await until(`[...document.querySelectorAll('.log .bubble')].some((node) => node.textContent.includes(${JSON.stringify(plansMark)}))`, "ui's chat did not come back", 60);
  await evaluate(`[...document.querySelectorAll('.log .bubble')].find((node) => node.textContent.includes(${JSON.stringify(plansMark)})).querySelectorAll('a.task-chip')[1].click()`);
  await until(`location.hash.endsWith('/task/1') && !!document.querySelector('dialog.task-sheet[open]')`, "ui #1 did not open from a bare #1", 60);
  await closeSheet("ui #1", chat);
  // ^ plans is not granted (taken out of the live store): its manager's bare #1 is text, no link.
  await evaluate(`(async () => { const { state, update } = await ${pageModule("store.js")}; globalThis.mentionKept = state.projects;
    update({ projects: state.projects.filter((other) => other.name !== 'plans') }); })()`);
  await until(`(() => { const bubble = ${findSaid(peerWords)};
    return bubble && !bubble.querySelector('a.task-chip, a.bubble-author, a.talk-name') && bubble.textContent.includes('#1 waits for you'); })()`, async () => `an ungranted sender's bare #1 or name is not plain text: ${await evaluate(`JSON.stringify({ hash: location.hash, bubbles: document.querySelectorAll('.log .bubble').length, said: !!${findSaid(peerWords)}, links: !!${findSaid(peerWords)}?.querySelector('a.task-chip, a.bubble-author, a.talk-name'), page: document.querySelector('.page')?.className, dialogs: document.querySelectorAll('dialog[open]').length })`)}`, 60);
  await evaluate(`(async () => { const { update } = await ${pageModule("store.js")}; update({ projects: globalThis.mentionKept }); })()`);
}

phase("The bottom bar, Settings > UI and Settings > Usage (docs/web");
// --- The bottom bar, Settings > UI and Settings > Usage (docs/web-client.md "Screens", "Settings").
// ^ A tab hidden in Settings > UI leaves the bar, Settings cannot be hidden; Settings > Usage
// shows the sum of every project's usage, which the page reads from the overviews it already has.
{
  await resize([390, 844, 2]);
  await go("#/sessions");
  await until("document.querySelectorAll('.tabbar a').length === 3", "the bottom bar lacks its three tabs");
  const barShape = () => evaluate(`(() => { const tabs = [...document.querySelectorAll('.tabbar a')];
    return { names: tabs.map((tab) => tab.querySelector('.tab-label').textContent), current: tabs.filter((tab) => tab.getAttribute('aria-current') === 'page').map((tab) => tab.querySelector('.tab-label').textContent) }; })()`);
  let shape = await barShape();
  if (shape.current.join() !== "Sessions") await fail(`the bottom bar is ${JSON.stringify(shape)}`);
  await shot("tabbar");
  // ^ The bar floats (docs/web-client.md "Screens"): on a notched phone content scrolled under the gap beside the pill
  // is what a point there hits, the pill stays above the safe area, and a list scrolled to its end rests above the pill.
  await send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 47, bottom: 34 } });
  const floating = async (hash) => {
    await go(hash);
    await until("document.querySelectorAll('.tabbar a').length === 3", `${hash}: the bar is gone`);
    // A list long enough to scroll: copies of the screen's own first block, removed again after the measure.
    await evaluate(`(() => { const list = document.querySelector('.screen > .page > .scroll'); const first = list.firstElementChild;
      for (let copy = 0; copy < 40; copy += 1) {
        const clone = first.cloneNode(true);
        for (const node of [clone, ...clone.querySelectorAll('[id], [name]')]) { node.removeAttribute('id'); node.removeAttribute('name'); }
        clone.dataset.floatingCopy = '';
        list.append(clone);
      } })()`);
    const measure = (scroll) => evaluate(`(() => { const list = document.querySelector('.screen > .page > .scroll'); list.scrollTop = ${scroll};
      const nav = document.querySelector('.tabbar'); const pill = document.querySelector('.tabbar-pill').getBoundingClientRect();
      const gap = document.elementFromPoint(pill.left / 2, (pill.top + pill.bottom) / 2);
      const last = list.lastElementChild.getBoundingClientRect();
      return { overflow: list.scrollHeight > list.clientHeight, pillBottom: Math.round(pill.bottom), height: innerHeight,
        gapHits: gap && gap !== list && list.contains(gap) && !nav.contains(gap), lastBottom: Math.round(last.bottom), pillTop: Math.round(pill.top) }; })()`);
    const middle = await measure(300);
    const end = await measure(1e6);
    // ^ Preact keeps nodes it did not render, so the copies go before the next screen reuses this list.
    await evaluate("document.querySelectorAll('[data-floating-copy]').forEach((node) => node.remove())");
    if (!middle.overflow || !middle.gapHits || middle.pillBottom > middle.height - 34 || end.lastBottom > end.pillTop) await fail(`${hash}: the bar does not float: ${JSON.stringify({ middle, end })}`);
  };
  for (const hash of ["#/sessions", "#/settings", "#/settings/ui"]) await floating(hash);
  await evaluate("document.querySelector('.tab-icon').setAttribute('data-count', '2')");
  await evaluate("document.querySelector('.screen > .page > .scroll').scrollTop = 300");
  for (const scheme of ["light", "dark"]) { await inScheme(scheme); await shot(`tabbar-floating-${scheme}`); }
  await evaluate("document.querySelector('.tab-icon').removeAttribute('data-count')");
  await send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 0, bottom: 0 } });
  await go("#/settings/ui");
  await until("document.querySelectorAll('.options input[name^=tab-]').length === 3", "Settings > UI does not list the three tabs");
  if ((await text(".subtabs a")).join() !== "General,UI,Usage" || (await text(".subtabs a[aria-current=page]")).join() !== "UI") await fail(`the settings sections are ${await text(".subtabs a")}`);
  const tabSwitches = () => evaluate("Object.fromEntries([...document.querySelectorAll('.options input[name^=tab-]')].map((node) => [node.name, [node.checked, node.disabled]]))");
  if (JSON.stringify(await tabSwitches()) !== JSON.stringify({ "tab-home": [true, false], "tab-inbox": [true, false], "tab-settings": [true, true] })) await fail(`the tab switches are ${JSON.stringify(await tabSwitches())}`);
  const uiSections = await evaluate("[...document.querySelectorAll('.settings section')].map((section) => [section.getAttribute('aria-label'), section.querySelector('h2').textContent].join(':')).join()");
  if (uiSections !== "Appearance:Appearance,Header:Header,Bottom bar:Bottom bar" || (await text(".segmented .segment, .options .option")).join() !== "Dark,Light,Top,Bottom,Home,Sessions,SettingsAlways shown") await fail(`Settings > UI is ${uiSections}: ${await text(".segmented .segment, .options .option")}`);
  await shot("settings-ui");
  await click("input[name=tab-inbox]");
  await until("document.querySelectorAll('.tabbar a').length === 2", "hiding Sessions left it in the bar");
  shape = await barShape();
  if (shape.names.join() !== "Home,Settings") await fail(`the bar with Sessions hidden is ${JSON.stringify(shape)}`);
  await shot("tabbar-two");
  // ^ Settings cannot be hidden: the switch is off limits, and a stored list that names it is not obeyed.
  await evaluate("localStorage.setItem('wsx-tabs-hidden', JSON.stringify(['inbox', 'settings', 'home']))");
  await send("Page.reload");
  await until("!!document.querySelector('.tabbar a')", "the page did not come back after a reload");
  const kept = await text(".tabbar a");
  if (kept.join() !== "Settings") await fail(`the bar with a stored list naming Settings is ${kept}`);
  await evaluate("localStorage.removeItem('wsx-tabs-hidden')");
  await send("Page.reload");
  await until("document.querySelectorAll('.tabbar a').length === 3", "the bar did not return with every tab shown");
  // The header at the bottom (Settings > UI) keeps the tab bar.
  await go("#/settings/ui");
  await click("input[name=bar][value=bottom]");
  await go("#/sessions");
  await until("document.querySelectorAll('.tabbar a').length === 3", "the bar is gone with the header at the bottom");
  await shot("tabbar-header-bottom");
  await go("#/settings/ui");
  await click("input[name=bar][value=top]");

  // Usage: the all-projects total equals the sum of the projects' own usage.
  // ^ The manager may still log a turn between the fetch and the page's own read: a mismatch is read again
  // after a reload, up to five times, and fails when it stays.
  const usd = (micro) => `$${(micro / 1e6).toFixed(2)}`;
  // ^ A tab of Settings > Usage: click it, wait for its panel's first `selector`, read that.
  const openTab = async (name, selector) => {
    await evaluate(`[...document.querySelectorAll('.usage-view [role=tab]')].find((tab) => tab.textContent === ${JSON.stringify(name)}).click()`);
    await until(`!!document.querySelector(${JSON.stringify(selector)}) && document.querySelector('.usage-view [aria-selected=true]').textContent === ${JSON.stringify(name)}`, `the ${name} tab shows no ${selector}`);
    return text(selector);
  };
  let sums, shown;
  for (let attempt = 0; attempt < 5; attempt++) {
    sums = await evaluate(`fetch('api/tasks').then((r) => r.json())
      .then((all) => Promise.all(all.map((view) => fetch('api/tasks/' + view.project + '/usage').then((r) => r.json()))))
      .then((each) => ({ projects: each.filter((usage) => usage.total.cost_micro_usd > 0).length,
        week: each.reduce((sum, usage) => sum + usage.total.cost_micro_usd, 0), turns: each.reduce((sum, usage) => sum + usage.total.turns, 0) }))`);
    if (!(sums.week > 0) || sums.projects < 2) await fail(`the fixture projects have little usage: ${JSON.stringify(sums)}`);
    await go("#/settings");
    await go("#/settings/usage");
    await until("!!document.querySelector('.usage[data-scope=all] [data-chart=cost] .usage-total .usage-cost')", "Settings > Usage shows no total");
    if ((await text(".subtabs a[aria-current=page]")).join() !== "Usage") await fail("Usage is not the current section");
    shown = {
      cost: await text(".usage[data-scope=all] [data-chart=cost] .usage-total .usage-cost"),
      cells: await openTab("Tokens", "table[aria-label='Token use and cost'] tbody tr:first-child td"),
      turns: await text("table[aria-label='Token use and cost'] tbody tr:last-child td"),
    };
    if (shown.cost[0] === usd(sums.week) && shown.cells.join() === usd(sums.week) && Number(shown.turns[0]) === sums.turns) break;
    if (attempt === 4) await fail(`the usage total is ${shown.cost} ${shown.cells} ${shown.turns}, the projects' sum ${JSON.stringify(sums)}`);
    await new Promise((done) => setTimeout(done, 2000));
  }
  const perProject = await evaluate(`fetch('api/tasks/usage').then((r) => r.json()).then((usage) => ({ rows: usage.projects, days: usage.days.length }))`);
  const rowsWeek = perProject.rows.reduce((sum, row) => sum + row.cost_micro_usd, 0);
  const sorted = perProject.rows.every((row, index) => index === 0 || perProject.rows[index - 1].cost_micro_usd >= row.cost_micro_usd);
  if (rowsWeek !== sums.week || perProject.rows.length !== sums.projects || !sorted || perProject.days !== 7) await fail(`the per-project rows are ${JSON.stringify(perProject)} for ${JSON.stringify(sums)}`);
  // ^ Cost, Tokens and Projects are tabs of one panel: each shows its own content and no other's.
  const panels = () => evaluate(`({ tabs: [...document.querySelectorAll('.usage-view [role=tab]')].map((tab) => tab.textContent + ':' + tab.getAttribute('aria-selected')).join(),
    chart: document.querySelector('.usage-chart')?.dataset.chart ?? '', totals: !!document.querySelector('table[aria-label="Token use and cost"]'),
    projects: !!document.querySelector('table[aria-label="Cost per project"]'), panel: document.querySelectorAll('[role=tabpanel]').length })`);
  const same = (got, want) => JSON.stringify(got) === JSON.stringify(want);
  await go("#/settings");
  await go("#/settings/usage");
  await until("!!document.querySelector('.usage[data-scope=all] [data-chart=cost]')", "Settings > Usage shows no cost chart");
  let seen = await panels();
  if (!same(seen, { tabs: "Cost:true,Tokens:false,Projects:false", chart: "cost", totals: false, projects: false, panel: 1 })) await fail(`the Cost tab shows ${JSON.stringify(seen)}`);
  await shot("settings-usage");
  await openTab("Tokens", "[data-chart=tokens]");
  seen = await panels();
  if (!same(seen, { tabs: "Cost:false,Tokens:true,Projects:false", chart: "tokens", totals: true, projects: false, panel: 1 })) await fail(`the Tokens tab shows ${JSON.stringify(seen)}`);
  await shot("settings-usage-tokens");
  const shownRows = await openTab("Projects", "table[aria-label='Cost per project'] tbody tr");
  seen = await panels();
  if (!same(seen, { tabs: "Cost:false,Tokens:false,Projects:true", chart: "", totals: false, projects: true, panel: 1 })) await fail(`the Projects tab shows ${JSON.stringify(seen)}`);
  if (shownRows.length !== sums.projects) await fail(`Settings > Usage lists ${shownRows.length} projects, not ${sums.projects}`);
  await shot("settings-usage-projects");
  // ^ Claude's limit state from fake Claude's rate_limit_event, a meter per window above the filters: its
  // share, reset and tone. On a phone the strip ends inside the first screen with no scroll.
  const meters = () => evaluate(`[...document.querySelectorAll('.usage-limits [role=meter]')].map((meter) => [meter.getAttribute('aria-label'), meter.getAttribute('aria-valuenow'),
    meter.querySelector('.usage-meter-used').textContent.trim(), /^resets /.test(meter.querySelector('.usage-meter-resets').textContent), meter.dataset.tone ?? '',
    Math.round(meter.querySelector('.usage-meter-track i').getBoundingClientRect().width / meter.querySelector('.usage-meter-track').getBoundingClientRect().width * 100)].join('|'))`);
  const limits = await meters();
  if (limits.join() !== "Claude 5 hours|25|25%|true||25,Claude 7 days|47|47%|true||47") await fail(`the limit meters are ${limits}`);
  const order = await evaluate(`(() => { const top = (selector) => document.querySelector(selector).getBoundingClientRect();
    return { strip: top('.usage-limits').bottom, asOf: !!document.querySelector('.usage-limits .usage-as-of'), table: !!document.querySelector("table[aria-label='Claude limit']"), height: innerHeight }; })()`);
  if (!order.asOf || order.table) await fail(`the limit strip is wrong: ${JSON.stringify(order)}`);
  if (phone() && !(order.strip < order.height)) await fail(`the limit strip ends at ${order.strip}, below the first screen of ${order.height}`);
  // ^ A warning and a refused window: a read rewritten in the page (fake Claude only reports allowed) shows the
  // tone and the status word, not color alone.
  await evaluate(`(() => { const real = window.fetch; window.__realFetch = real; window.fetch = async (url, ...rest) => {
    const response = await real(url, ...rest);
    if (!String(url).includes('/api/tasks/usage')) return response;
    const body = await response.json();
    for (const limit of body.limits ?? []) { limit.windows[0].status = 'warning'; limit.windows[1].status = 'rejected'; }
    return new Response(JSON.stringify(body), { status: 200, headers: { 'content-type': 'application/json' } }); }; })()`);
  await evaluate(`(() => { const select = document.querySelector('select[name=who]'); select.value = 'workers'; select.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  await until("document.querySelector('.usage-meter[data-tone=danger]')", "a refused window shows no danger tone");
  const toned = await evaluate(`[...document.querySelectorAll('.usage-meter')].map((meter) => meter.dataset.tone + ':' + meter.querySelector('.usage-meter-used').textContent.trim() + ':' + meter.getAttribute('aria-valuetext')).join()`);
  if (toned !== "attention:25% warning:25% warning,danger:47% rejected:47% rejected") await fail(`the toned meters read ${toned}`);
  await shot("settings-usage-limit-tones");
  await evaluate("window.fetch = window.__realFetch");
  await evaluate(`(() => { const select = document.querySelector('select[name=who]'); select.value = ''; select.dispatchEvent(new Event('change', { bubbles: true })); })()`);
  // ^ The same tabs at the wide size, each for the owner's look.
  const usageSize = size;
  await resize([1280, 800, 1]);
  for (const [name, selector, capture] of [["Cost", "[data-chart=cost]", "settings-usage"], ["Tokens", "[data-chart=tokens]", "settings-usage-tokens"], ["Projects", "table[aria-label='Cost per project']", "settings-usage-projects"]]) {
    await openTab(name, selector);
    await shot(capture);
  }
  await resize(usageSize);
  await openTab("Cost", "[data-chart=cost]");
}
phase("Media a message names (docs/web-client-chat.md Markdown, doc");
// --- Media a message names (docs/web-client-chat.md "Markdown", docs/web-client.md "Media"): `![alt](files/<path>)`
// and a link to a media file of the main checkout, even in a dot-folder, are attachments of that bubble as the
// owner's uploads are (one picture large, several in a grid, a video tile with its length), opening the one
// viewer with swipe between them; the text keeps its words and shows no picture twice. A secret, a path off the
// checkout and a remote address stay alt text; a link to an HTML file opens its sandboxed view.
{
  const state = JSON.parse(fs.readFileSync(wsxCli)).env.XDG_STATE_HOME;
  // ^ The main chat's log is in the chat's folder, the repo's tasks and checks in the repo's own.
  const plansHome = await homeOf(plansArg);
  const files = fs.readdirSync(state, { recursive: true });
  const logFile = files.find((file) => file.endsWith(`chats/${plansHome}/log.jsonl`));
  const homeFile = files.find((file) => /(^|\/)plans-[0-9a-f]{8}\/home\.json$/.test(file));
  if (!logFile || !homeFile) await fail(`no main chat log or repo folder of plans under ${state}: ${JSON.stringify([plansHome, logFile, homeFile])}`);
  const base = ".studio-data/runs/one";
  const folder = path.join(plansCheckout, base);
  fs.mkdirSync(path.join(folder, "thumbs"), { recursive: true });
  // ^ Four different pictures (the server shows a message's files once by content); the files are named
  // for what a studio writes (jpg thumbnails), the server reads their bytes.
  const drawn = [];
  for (const color of ["#fac83c", "#468cdc", "#e0605b", "#5fb878"]) {
    // ^ Full-bleed pictures (a gradient and a disc), 4:3: a gap between a picture and its tile shows as the bubble's colour, not as part of the picture.
    const url = await evaluate(`(() => { const canvas = Object.assign(document.createElement('canvas'), { width: 320, height: 240 }); const pen = canvas.getContext('2d');
      const fill = pen.createLinearGradient(0, 0, 320, 240); fill.addColorStop(0, '${color}'); fill.addColorStop(1, '#282c34'); pen.fillStyle = fill; pen.fillRect(0, 0, 320, 240);
      pen.fillStyle = '#ffffff'; pen.beginPath(); pen.arc(160, 120, 50, 0, 7); pen.fill(); return canvas.toDataURL('image/png'); })()`);
    drawn.push(Buffer.from(url.split(",")[1], "base64"));
  }
  const names = ["thumbs/trend.jpg", "thumbs/b.jpg", "thumbs/c.jpg", "clip.jpg"];
  names.forEach((name, at) => fs.writeFileSync(path.join(folder, name), drawn[at]));
  fs.copyFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), "fixtures", "check-clip.mp4"), path.join(folder, "clip.mp4"));
  fs.writeFileSync(path.join(folder, "report.html"), "<!doctype html><title>studio report</title><p>report</p>\n");
  fs.writeFileSync(path.join(plansCheckout, ".env"), drawn[0]);
  const reply = (id, text) => fs.appendFileSync(path.join(state, logFile), `${JSON.stringify({ unix_ms: Date.now(), kind: "reply", id, to: [], text, quiet: false })}\n`);
  reply(9_500_000, `Thumbnail of the trend:\n\n![Trend](files/${base}/thumbs/trend.jpg)`);
  reply(9_500_001, `Three more:\n\n![One](files/${base}/thumbs/trend.jpg)\n\n![Two](files/${base}/thumbs/b.jpg)\n\n![Three](files/${base}/thumbs/c.jpg)`);
  reply(9_500_002, [`A clip: ![Clip](files/${base}/clip.mp4)`, "![Secret](files/.env)", "![Parent](files/../trend.jpg)", "![Remote](https://example.com/trend.jpg)",
    `See [the trend link](files/${base}/thumbs/trend.jpg) and [the report](files/${base}/report.html)`].join("\n\n"));
  const keys = {};
  const bubbleOf = (id) => `.log .bubble[data-key=${JSON.stringify(keys[id])}]`;
  const opened = () => evaluate("[...document.querySelectorAll('.viewer-bar .time')].find((node) => / of /.test(node.textContent))?.textContent ?? ''");
  for (const wide of [false, true]) {
    await resize(wide ? [1280, 800, 1] : [390, 844, 2]);
    await go(plansChat);
    // ^ What the server grants: the files of each message, once, with the path they were named by.
    const rows = await evaluate(`fetch('api/tasks/${plansArg}/chat').then((r) => r.json()).then((data) => data.rows.filter((row) => row.id >= 9500000 && row.id <= 9500002)
      .map((row) => [row.id, row.key, (row.attachments ?? []).map((file) => [file.src, file.mime, !!file.poster])]))`);
    for (const [id, key] of rows) keys[id] = key;
    const base1 = `${base}/thumbs/trend.jpg`;
    const expected = [[9500000, [[base1, "image/png", false]]], [9500001, [[base1, "image/png", false], [`${base}/thumbs/b.jpg`, "image/png", false], [`${base}/thumbs/c.jpg`, "image/png", false]]],
      [9500002, [[`${base}/clip.mp4`, "video/mp4", true], [base1, "image/png", false]]]];
    if (JSON.stringify(rows.map(([id, , files]) => [id, files])) !== JSON.stringify(expected)) await fail(`the rows grant ${JSON.stringify(rows)}`);
    for (const id of [9500000, 9500001, 9500002]) await until(`!!document.querySelector('${bubbleOf(id)} .attachments')`, `the message ${id} shows no attachments`, 60);
    await until("[...document.querySelectorAll('.log .attachments img')].every((image) => image.naturalWidth > 0)", "an attachment picture did not load");
    // ^ The text keeps its words and shows no picture of its own (nor an empty paragraph).
    const text = (id) => evaluate(`(() => { const bubble = document.querySelector('${bubbleOf(id)}'); const markdown = bubble.querySelector('.markdown');
      return { words: markdown.textContent.trim(), inline: markdown.querySelectorAll('img, video, .check-capture').length, empty: [...markdown.querySelectorAll('p')].filter((p) => !p.textContent.trim()).length,
        tiles: [...bubble.querySelectorAll('.attachments li')].length, grid: bubble.querySelector('.attachments').hasAttribute('data-grid') }; })()`);
    const [one, three, clip] = [await text(9500000), await text(9500001), await text(9500002)];
    if (one.words !== "Thumbnail of the trend:" || three.words !== "Three more:" || [one, three, clip].some((m) => m.inline || m.empty)
      || one.tiles !== 1 || one.grid || three.tiles !== 3 || !three.grid || clip.tiles !== 2 || !clip.grid) await fail(`the media messages at ${size[0]} px read ${JSON.stringify([one, three, clip])}`);
    await until(`[...document.querySelectorAll('${bubbleOf(9500000)} .attachments img')].every((image) => image.complete && image.naturalWidth)`, "the single picture did not load");
    await shot(`message-media-1${wide ? "-wide" : ""}`);
    await evaluate(`document.querySelector('${bubbleOf(9500001)}').scrollIntoView({ block: 'center' })`);
    await shot(`message-media-3${wide ? "-wide" : ""}`);
    // ^ A tap on the first picture of three opens the viewer; an arrow goes to the next of that bubble only.
    await click(`${bubbleOf(9500001)} .attachments a[data-view]`);
    await until("!!document.querySelector('dialog.viewer[open] .viewer-stage img:not([data-loading])')", "the picture of the message did not open in the viewer");
    if ((await opened()) !== "1 of 3") await fail(`the viewer of three pictures reads ${await opened()}`);
    await key("ArrowRight", 39);
    await until("[...document.querySelectorAll('.viewer-bar .time')].some((node) => node.textContent === '2 of 3')", async () => `the viewer did not go to the second picture: ${await opened()}`);
    await shot(`message-media-viewer${wide ? "-wide" : ""}`);
    await key("Escape", 27);
    await until("!document.querySelector('dialog.viewer')", "Escape did not close the viewer");
    // ^ The video tile: poster, play mark and its length; Range answers 206; the viewer plays it and swipes to the picture.
    await evaluate(`document.querySelector('${bubbleOf(9500002)}').scrollIntoView({ block: 'center' })`);
    await until(`/^\\d+:\\d\\d$/.test(document.querySelector('${bubbleOf(9500002)} .check-capture[data-video] .check-duration')?.textContent ?? '')`, "the video tile shows no length");
    const tile = await evaluate(`(async () => { const link = document.querySelector('${bubbleOf(9500002)} .check-capture[data-video]'); const got = await fetch(link.href, { headers: { Range: 'bytes=0-99' } });
      return { play: !!link.querySelector('.check-play svg'), poster: /\\/media\\/[0-9a-f]{64}\\.png$/.test(link.dataset.poster ?? ''), status: got.status, type: got.headers.get('content-type'),
        range: got.headers.get('content-range'), length: (await got.arrayBuffer()).byteLength,
        alts: [...document.querySelectorAll('${bubbleOf(9500002)} .markdown .image-alt')].map((node) => node.textContent),
        links: [...document.querySelectorAll('${bubbleOf(9500002)} .markdown a')].map((anchor) => anchor.textContent) }; })()`);
    if (!tile.play || !tile.poster || tile.status !== 206 || tile.type !== "video/mp4" || !/^bytes 0-99\/\d+$/.test(tile.range || "") || tile.length !== 100
      || tile.alts.join() !== "Secret,Parent,Remote" || tile.links.join() !== "the report") await fail(`the video message at ${size[0]} px reads ${JSON.stringify(tile)}`);
    await shot(`message-media-video${wide ? "-wide" : ""}`);
    await click(`${bubbleOf(9500002)} .check-capture[data-video]`);
    const player = "document.querySelector('dialog.viewer[open] .viewer-stage video')";
    await until(`${player}?.readyState >= 1`, "the message's video did not load in the viewer");
    const played = await evaluate(`(async () => { const video = ${player}; video.muted = true; await video.play(); return { poster: /\\/media\\/[0-9a-f]{64}\\.png$/.test(video.poster), playsinline: video.hasAttribute('playsinline'), size: [video.videoWidth, video.videoHeight] }; })()`);
    if (!played.poster || !played.playsinline || played.size.join() !== "160,90" || (await opened()) !== "1 of 2") await fail(`the message's video in the viewer reads ${JSON.stringify(played)} ${await opened()}`);
    await until(`${player}.currentTime > 0`, "the message's video did not play");
    await key("ArrowRight", 39);
    await until("!!document.querySelector('dialog.viewer[open] .viewer-stage img:not([data-loading])') && !document.querySelector('dialog.viewer .viewer-stage video')", "the viewer did not go from the video to the picture");
    await key("Escape", 27);
    await until("!document.querySelector('dialog.viewer')", "Escape did not close the video viewer");
    // ^ A link to an HTML file opens its sandboxed view (docs/web-client.md "Files").
    await click(`${bubbleOf(9500002)} .markdown a[href$="report.html"]`);
    await until(`location.hash === '#/p/${plansArg}/files/${base}/report.html' && /^view\\/[0-9a-f]{64}\\/report\\.html$/.test(document.querySelector('iframe.file-page')?.getAttribute('src') ?? '')`, "the report link did not open the page view");
    if ((await evaluate("document.querySelector('iframe.file-page').getAttribute('sandbox')")) !== "allow-popups allow-popups-to-escape-sandbox") await fail("the report page is not sandboxed");
  }
  // --- The Media sheet (docs/web-client-tasks.md "Media"): the project's captures (a passed image, a skipped
  // video with a poster, a failed item whose file the budget removed), the files the messages above link (a video
  // with no jpg beside it shows its first frame; a file gone from the checkout says so) and the owner's uploads (one
  // the store has, one it no longer has), newest first, with kind and task filters; a tile opens the viewer.
  const tasksDir = path.dirname(path.join(state, homeFile));
  const checksFile = path.join(tasksDir, "checks.jsonl");
  const checksBefore = fs.existsSync(checksFile) ? fs.readFileSync(checksFile) : null;
  const kept = path.join(tasksDir, "1", "captures");
  fs.mkdirSync(kept, { recursive: true });
  fs.writeFileSync(path.join(kept, "r1-1.png"), drawn[1]);
  fs.copyFileSync(path.join(folder, "clip.mp4"), path.join(kept, "r1-2.mp4"));
  fs.writeFileSync(path.join(kept, "r1-2.poster.png"), drawn[2]);
  // ^ A portrait capture (240 x 320).
  const tall = await evaluate(`(() => { const canvas = Object.assign(document.createElement('canvas'), { width: 240, height: 320 }); const pen = canvas.getContext('2d');
    pen.fillStyle = '#7a3d8c'; pen.fillRect(0, 0, 240, 320); pen.fillStyle = '#ffffff'; pen.fillRect(120, 220, 120, 100); return canvas.toDataURL('image/png'); })()`);
  fs.writeFileSync(path.join(kept, "r1-4.png"), Buffer.from(tall.split(",")[1], "base64"));
  const now = Date.now();
  const item = (id, check, state, capture, poster, at) => JSON.stringify({ id, task: 1, revision: 1, commit: "0".repeat(40), check, pass_if: "it reads well", state, captures: [capture], ...(poster && { poster }), unix_ms: at });
  fs.appendFileSync(checksFile, [item("c900", "the chart reads", "passed", "captures/r1-1.png", null, now - 5000), item("c901", "the clip plays", "skipped", "captures/r1-2.mp4", "captures/r1-2.poster.png", now - 4000),
    item("c902", "the old shot", "failed", "captures/r1-3.png", null, now - 3000), item("c903", "the tall shot", "passed", "captures/r1-4.png", null, now - 2000)].join("\n") + "\n");
  fs.copyFileSync(path.join(folder, "clip.mp4"), path.join(folder, "bare.mp4"));
  reply(9_500_003, `A clip with no picture beside it: ![Bare](files/${base}/bare.mp4)`);
  reply(9_500_004, `A shot that is gone: ![Gone](files/${base}/gone.jpg)`);
  const uploaded = await evaluate(`fetch('api/media?name=up.png', { method: 'PUT', body: Uint8Array.from(atob(${JSON.stringify(drawn[3].toString("base64"))}), (c) => c.charCodeAt(0)) }).then((r) => r.json())`);
  const mediaFile = fs.readdirSync(state, { recursive: true }).find((file) => file.endsWith(`/media/${uploaded.hash}.png`));
  if (!mediaFile) await fail(`the upload ${uploaded.hash} is in no media folder under ${state}`);
  const mediaDir = path.join(state, path.dirname(mediaFile));
  const owner = (id, text) => fs.appendFileSync(path.join(state, logFile), `${JSON.stringify({ unix_ms: Date.now(), kind: "message", id, from: "owner", text })}\n`);
  owner(9_500_005, `Look at this\n\n[attached files]\n${mediaDir}/${uploaded.hash}.png (up.png)`);
  owner(9_500_006, `And this\n\n[attached files]\n${mediaDir}/${"a".repeat(64)}.png (old.png)`);
  // ^ The loop above left the chat where the video message was (scrollIntoView); a chat is kept where the reader left it (lib.js useFollowEnd `keep`), so it would open there behind the sheet with Jump to latest drawn.
  await go(`#/p/${plansArg}`);
  await until("!!document.querySelector('.log .bubble')", "the chat did not open before the Media sheet");
  await toLatest("the chat before the Media sheet");
  const tiles = "document.querySelectorAll('dialog.task-sheet[open] .media-tile')";
  const sheetTiles = () => evaluate(`[...${tiles}].map((tile) => { const link = tile.querySelector('a.check-capture'); const media = tile.querySelector('img, video');
    return { name: tile.querySelector('.media-name').textContent, facts: tile.querySelector('.media-facts').textContent, task: tile.querySelector('.task-chip')?.textContent ?? '', video: !!link?.hasAttribute('data-video'),
      poster: link?.dataset.poster ?? '', frame: media?.tagName === 'VIDEO', gap: !link, shown: media ? (media.tagName === 'IMG' ? media.naturalWidth > 0 : media.readyState >= 1 && media.videoWidth > 0) : false,
      }; })`);
  for (const wide of [false, true]) {
    await resize(wide ? [1280, 800, 1] : [390, 844, 2]);
    await go(`#/p/${plansArg}/media`);
    await until(`${tiles}.length >= 13`, "the Media sheet did not list the fixtures", 60);
    await until(`[...document.querySelectorAll('.media-tile img')].every((image) => image.complete)`, "a media picture did not load", 60);
    await until(`[...document.querySelectorAll('.media-tile video')].every((video) => video.readyState >= 1)`, "a media video shows no first frame", 60);
    const all = await sheetTiles();
    const named = (name) => all.filter((tile) => tile.name === name);
    const [chart] = named("the chart reads"), [clip] = named("the clip plays"), [old] = named("the old shot"), [bare] = named("bare.mp4"), [gone] = named("gone.jpg"), [up] = named("up.png"), [expired] = named("old.png");
    if (!chart?.shown || !/^Passed/.test(chart.facts) || !/#1$/.test(chart.task) || chart.video) await fail(`the passed capture reads ${JSON.stringify(chart)}`);
    if (!clip?.video || !/\/checks\/c901\/poster$/.test(clip.poster) || !/^Skipped/.test(clip.facts)) await fail(`the skipped video reads ${JSON.stringify(clip)}`);
    if (!old?.gap || !/^Removed · Failed/.test(old.facts)) await fail(`the removed capture reads ${JSON.stringify(old)}`);
    if (!bare?.video || !bare.frame || bare.poster || !bare.shown) await fail(`the video with no poster reads ${JSON.stringify(bare)}`);
    if (!gone?.gap || !/^Removed/.test(gone.facts)) await fail(`the file gone from the checkout reads ${JSON.stringify(gone)}`);
    if (!up?.shown || !/^Upload/.test(up.facts) || !expired?.gap || !/^Expired/.test(expired.facts)) await fail(`the uploads read ${JSON.stringify([up, expired])}`);
    if (all.filter((tile) => tile.name === "trend.jpg").length !== 3 || all.some((tile) => /^\.\.|\.env/.test(tile.name))) await fail(`the linked files read ${JSON.stringify(all.map((tile) => tile.name))}`);
    // ^ Newest first: the two uploads, the gone shot and the bare clip come before the older replies.
    const order = all.map((tile) => tile.name);
    if (order.indexOf("old.png") > order.indexOf("up.png") || order.indexOf("up.png") > order.indexOf("gone.jpg") || order.indexOf("gone.jpg") > order.indexOf("bare.mp4") || order.indexOf("bare.mp4") > order.indexOf("the old shot")) await fail(`the Media sheet is not newest first: ${order}`);
    // ^ The chat behind the sheet is at its end with no Jump to latest (the lint measures a button hidden under the modal sheet as drawn over the picture): its rows come with their own read, after the sheet's.
    await until("!!document.querySelector('.log .attachments img')", "the chat behind the Media sheet shows no picture of the owner's message", 60);
    await until(`${atEnd} && !document.querySelector('.jump')`, async () => `the chat behind the Media sheet is not at its end at ${size[0]} px: ${await endState()}, kept ${await evaluate("localStorage.getItem('wsx-read')")}`, 60);
    await shot(wide ? "media-sheet-wide" : "media-sheet");
    // ^ Filters: Videos keeps only videos, Images none, the task keeps the three captures.
    const chip = (name) => evaluate(`[...document.querySelectorAll('.media-chip')].find((button) => button.textContent === ${JSON.stringify(name)}).click()`);
    await chip("Videos");
    await until(`${tiles}.length > 0 && [...${tiles}].every((tile) => tile.querySelector('[data-video]'))`, "the Videos filter shows a picture");
    await chip("Images");
    await until(`${tiles}.length > 0 && [...${tiles}].every((tile) => !tile.querySelector('[data-video]'))`, "the Images filter shows a video");
    await chip("All");
    await until(`${tiles}.length >= 13`, "All did not bring the list back");
    await evaluate(`(() => { const select = document.querySelector('.media-task select'); select.value = '1'; select.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await until(`${tiles}.length === 4 && [...${tiles}].every((tile) => /#1$/.test(tile.querySelector('.task-chip')?.textContent ?? ''))`, "the task filter does not keep the task's four captures");
    await evaluate(`(() => { const select = document.querySelector('.media-task select'); select.value = ''; select.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await until(`${tiles}.length >= 13`, "the task filter did not clear");
    // ^ A video tile opens the viewer and plays; the poster-less clip plays too.
    await click("dialog.task-sheet[open] .media-tile .check-capture[data-video]:not([data-poster])");
    const clipPlayer = "document.querySelector('dialog.viewer[open] .viewer-stage video')";
    await until(`${clipPlayer}?.readyState >= 1`, "the media video did not load in the viewer");
    await shot(wide ? "media-sheet-viewer-wide" : "media-sheet-viewer");
    await key("Escape", 27);
    await until("!document.querySelector('dialog.viewer')", "Escape did not close the viewer of the media video");
  }
  // --- An item with three captures (docs/web-client-tasks.md "To check"): the card shows three
  // pictures in one strip, each opens the viewer, and the viewer goes from one to the next.
  const three = ["r1-5-1.png", "r1-5-2.png", "r1-5-3.png"];
  three.forEach((name, n) => fs.writeFileSync(path.join(kept, name), drawn[n + 1]));
  fs.appendFileSync(checksFile, `${JSON.stringify({ id: "c904", task: 1, revision: 1, commit: "0".repeat(40), check: "the three sizes read", pass_if: "all three read well", state: "open", captures: three.map((name) => `captures/${name}`), unix_ms: Date.now() })}\n`);
  // ^ The item is also a bubble in the chat (the manager screen reads its list once the chat is in), so
  // `.check-item[data-check=c904]` can match two cards; the sheet's own card is the one measured.
  const card = "dialog.task-sheet[open] .check-item[data-check=c904]";
  // ^ The sheet reads the list when it opens, so the staged item shows without a reload.
  for (const [wide, scheme] of [[false, "light"], [false, "dark"], [true, "dark"]]) {
    await resize(wide ? [1280, 800, 1] : [390, 844, 2]);
    await inScheme(scheme);
    await go(plansChat);
    await until("!document.querySelector('dialog.task-sheet[open]')", "a sheet stayed open over the chat before the card of c904");
    await go(`#/p/${plansArg}/checks/c904`);
    await until(`document.querySelectorAll('${card} .check-strip .check-capture').length === 3`, async () => `the card of c904 does not show three captures at ${await evaluate("location.hash")}: dialogs ${await evaluate("document.querySelectorAll('dialog[open]').length")}, the list reads ${await evaluate(`fetch('api/tasks/${plansArg}/checks').then((r) => r.json()).then((list) => JSON.stringify(list.items.map((item) => [item.id, item.state, item.captures.length])))`)}, the page has ${await evaluate(`JSON.stringify([...document.querySelectorAll('.check-item')].map((node) => [node.dataset.check, node.querySelectorAll('.check-capture').length, node.closest('dialog')?.open ?? 'no dialog']))`)}`);
    await until(`[...document.querySelectorAll('${card} img')].every((image) => image.complete && image.naturalWidth)`, "a capture of c904 did not load", 60);
    // ^ The strip is read once the card is drawn (the sheet is on its way in, a read can still replace the card).
    const strip = `[...document.querySelectorAll('${card} .check-capture')].map((link) => link.getAttribute('href'))`;
    await until(`(${strip}).map((href) => href.split('/').slice(-2).join('/')).join() === 'capture/0,capture/1,capture/2'`,
      async () => `the strip of c904 reads ${JSON.stringify(await evaluate(strip))} at ${size[0]} px (${scheme}), in ${await evaluate("document.querySelector('" + card + "')?.closest('dialog, .log, .scroll')?.className")}`);
    await shot(`to-check-three-${scheme}`, ".composer-send");
  }
  await click(`${card} .check-capture:nth-child(2)`);
  await until("!!document.querySelector('dialog.viewer[open] .viewer-stage img:not([data-loading])')", "the second capture did not open in the viewer");
  await key("ArrowRight", 39);
  await until("/capture\\/2$/.test(document.querySelector('dialog.viewer[open] .viewer-stage img')?.getAttribute('src') ?? '')", "the viewer did not go to the third capture");
  await key("Escape", 27);
  await until("!document.querySelector('dialog.viewer')", "Escape did not close the viewer of c904");
  for (const [n, name] of three.entries()) {
    const copy = await evaluate(`fetch('api/tasks/${plansArg}/checks/c904/capture/${n}?download=1').then((r) => r.headers.get('content-disposition'))`);
    if (!/task-1-c904(-\d)?\.png/.test(copy ?? "")) await fail(`the saved copy of ${name} is named ${copy}`);
  }
  // ^ The fixtures go: the checks list as it was and the task's capture folder.
  if (checksBefore) fs.writeFileSync(checksFile, checksBefore); else fs.rmSync(checksFile);
  fs.rmSync(kept, { recursive: true });
  fs.rmSync(path.join(plansCheckout, ".studio-data"), { recursive: true });
  fs.rmSync(path.join(plansCheckout, ".env"));
  await go(plansChat);
}
// --- The chat's composer card: captures of the chat at both sizes and schemes.
{
  await go(`#/p/${project}`);
  for (const [width, height, scale] of [[390, 844, 2], [1280, 800, 1]]) {
    await resize([width, height, scale]);
    await until("document.querySelectorAll('.log .bubble').length > 0 && !!document.querySelector('.composer-send')", "the chat did not show");
    for (const scheme of ["dark", "light"]) {
      await inScheme(scheme);
      await shot(`chat-${width}-${scheme}`, ".composer-send");
    }
  }
  await inScheme("dark");
  await resize([390, 844, 2]);
}
// ^ The page's own request rate over the whole journey: its busiest 60 s must stay under REQUESTS_PER_MINUTE
// and the server must refuse none (`refused`), whatever the waits of this
// check ask for (`untilApi`). The by-path and by-caller counts name the cause when it fails.
const rates = requestRates(cdp);
if (rates.own > REQUESTS_PER_MINUTE || rates.refused) await fail(`the page asked ${rates.own} times in its busiest 60 s (limit ${REQUESTS_PER_MINUTE}) and the server refused ${rates.refused}: ${JSON.stringify(rates)}`);
phase("end");
console.log(`tasks page: home with the Sessions tab in the first screen and no Projects tab, the plain worktree on its project's worktree list and no Adopted list, since-you-left, bubbles (sides, authors, grouping, worker results as muted lines), no cards/tray/strip/Explain, the session rows (only working marks run), the reservoir and a typing manager, the reservoir (the closed line naming running #6 without \"Owner asked:\", rows with one action, Running, To check, no facts, Answer, Approve and Land cleared in place with the focus on the next row and the chat still), the ⋯ menu, the project overview (facts, markdown, mermaid, its edit by the manager, the reply's link), typing while a turn runs, short chips, the task sheet (a row and a chip open it without a chat scroll, Escape, Back, swipe, draft kept, three stages, one sentence with More, folds with their notes, no steps, verdict, Review or revision, Land, the item live after landing, History, approval in the sentence, Deny, an answer, Shared files only in a conflict), done lines out of the reservoir, To check (its row, Fail closing the item and its reply kept as the note, Pass in a bubble that stays in place, Skip), the manager chat's attach, plans' run of events folded into one row (its chips, count, last event under it, a tap to open and to fold, an owner message ending the run), the other manager's bubbles the # picker, the deep link (one read of the tasks), a waiting task (reservoir row with Answer, its story and field, the answer as a bubble, Land and Land cleared until the reservoir goes and the focus is on the composer), the wide panel and page, Settings > Notifications (empty, refused permission, saved, failed save kept, a session muted from its menu and unmuted, all off), Chats (a Home row under its project with its unread dot, none in the ⋯ menu, its chat at #/p/<project>/c/<chat> without the reservoir, a message answered, Back), the new-version pill and its reload with the route and the draft; ${audits.length} captures; the page's own API requests in its busiest 60 s: ${rates.own} (limit ${REQUESTS_PER_MINUTE}; ${rates.busiest} with this check's reads, of ${rates.total} in ${rates.minutes} min)`);
await linter.finish(fail);
await cleanup();
process.exit(0);
