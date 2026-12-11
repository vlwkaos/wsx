// The browser half of capture.py: `<site-url> <pairing code> <out dir>` captures the chat at 390 px as it is today (real
// presses) and with the proposal drawn over it with the chat's own classes.
import path from "node:path";
import { launch, pair, pause } from "../../../scripts/web-cdp.mjs";

const args = process.argv.slice(2);
const out = path.resolve(args[2]);
const page = await launch({ captures: out, prefix: "", timeoutSeconds: 240 });
const shot = (name) => page.capture(name); // writes <name>.png into `out`
const [url, code] = args;

const INSTALL = "Approve run: ./serve.sh install";
const CHECK = "Approve run: ./serve.sh check";
// The last element of `selector` that holds `text`, in the open thread sheet when there is one.
const find = (selector, text) => `[...(document.querySelector('.thread-page') ?? document.querySelector('.log')).querySelectorAll(${JSON.stringify(selector)})].filter((node) => node.textContent.includes(${JSON.stringify(text)})).at(-1)`;
const show = async (selector, text) => {
  await page.evaluate(`${find(selector, text)}.scrollIntoView({ block: "center" })`);
  await pause(300);
};
// Draw the proposal into one bubble: `html` takes the place of its tag or buttons.
const draw = async (selector, text, html, drop = ".bubble-need, .ask-options") => {
  await page.evaluate(`(() => { const bubble = ${find(selector, text)}; bubble.querySelectorAll(${JSON.stringify(drop)} + ", [data-mock]").forEach((node) => node.remove());
    const at = bubble.querySelector('.bubble-box') ?? bubble; const mock = document.createElement('div'); mock.dataset.mock = ""; mock.innerHTML = ${JSON.stringify(html)}; at.append(mock);
    mock.querySelectorAll('[data-failed]').forEach((node) => { node.style.color = 'var(--color-danger)'; }); })()`);
  await show(selector, text);
};
const button = (words, tone, off) => `<button class="button button-sm" type="button"${tone ? ` data-tone="${tone}"` : ""}${off ? " disabled" : ""}>${words}</button>`;
const asks = (label) => `<p class="status-line">${label}</p><div class="ask-options">${button("Deny", "danger")}${button("Approve", "accent")}</div>`;
const pressed = (label, words) => `<p class="status-line">${label}</p><div class="ask-options">${button(words, "accent", true)}</div>`;
const decided = (words, failed, note) => `<p class="status-line"${failed ? " data-failed" : ""}>${words}${note ? ` <span class="status-note">${note}</span>` : ""}</p>`;
const press = (selector, text, verb) => page.evaluate(`[...${find(selector, text)}.querySelectorAll('button')].find((node) => node.textContent === ${JSON.stringify(verb)}).click()`);
const post = (path) => page.evaluate(`fetch(${JSON.stringify(path)}, { method: "POST", headers: { "content-type": "application/json" }, body: "{}" }).then((answer) => answer.text())`);

await page.viewport(390, 844, 2);
await pair(page, url, code);
// ^ No chat agent starts inside a task's boundary: the host's line that says so is not part of the screen.
await page.evaluate(`new MutationObserver(() => document.querySelectorAll('.note').forEach((node) => { if (node.textContent.includes('cannot start the chat agent')) node.style.display = 'none'; })).observe(document.body, { subtree: true, childList: true, characterData: true })`);
await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
const open = async (hash, ready) => {
  await page.go("#/");
  await page.go(hash);
  await page.until(`!!document.querySelector(${JSON.stringify(ready)})`, `${hash}: no ${ready}`, 30);
  await pause(900);
};
const clock = await page.evaluate("new Date().toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })");

// A task's thread with its state on top: the task page's own story, without the buttons that answer an ask.
const story = async () => {
  await open("#/c/lead/task/1", ".task-page .story");
  return page.evaluate("document.querySelector('.task-page .story').outerHTML");
};
// `where`: the card's state line; the open thread gets the card as its first row and the ask below keeps only what it asks.
const onTop = (card, where, tone) => page.evaluate(`(() => { const sheet = document.querySelector('.thread-page'); const log = sheet.querySelector('.thread-log');
  const holder = document.createElement('div'); holder.dataset.mock = ""; holder.innerHTML = ${JSON.stringify(card)};
  const state = holder.querySelector('.story-state'); state.querySelector('.mark').dataset.tone = ${JSON.stringify(tone)}; const words = state.querySelector('.progress-health'); words.dataset.tone = ${JSON.stringify(tone)}; words.textContent = ${JSON.stringify(where)};
  holder.querySelectorAll(${tone === "muted" ? "'.task-next'" : "'.task-next button'"}).forEach((node) => { if (/^(Land|)$/.test(node.textContent) || node.matches('.task-next')) node.remove(); });
  log.prepend(holder);
  sheet.querySelector('.bar-label').outerHTML = '<span class="bar-label">#1</span><span class="bar-state" data-tone="${tone}">${tone === "muted" ? "Live" : "Your turn"}</span>';
  const ask = log.querySelector('.ask-bubble .bubble-body'); if (ask) [...ask.querySelectorAll('p')].filter((node) => /^(Lands|Search now)/.test(node.textContent)).forEach((node) => node.remove());
  log.scrollTop = 0; })()`);
// No Tasks pill: the Threads list is the one list.
const onePill = () => page.evaluate("document.querySelector('.pill[data-kind=tasks]')?.remove()");
// The main chat's marker of an ask: one bar that opens the thread at the asking bubble, in place of the tag and the buttons.
const marker = (text, words) => page.evaluate(`(() => { const row = ${find(".bubble", text)}; row.querySelectorAll('.bubble-need').forEach((node) => node.remove());
  const bar = row.querySelector('.thread-bar'); bar.querySelector('.thread-count').textContent = 'Your turn'; bar.querySelector('.thread-newest').textContent = ${JSON.stringify(words)}; })()`);

// The two lists and the task page as they are, then the one list and the task's thread with its state on top.
if (args[3] === "lists") {
  await open("#/c/lead", ".pill[data-kind=tasks]");
  const pill = (kind) => page.evaluate(`document.querySelector('.pill[data-kind=${kind}]').click()`);
  await pill("tasks");
  await pause(900);
  await shot("g-today-tasks-390");
  await pill("threads");
  await pause(900);
  await page.evaluate(`[...document.querySelectorAll('.reservoir-head .link-action')].find((node) => node.textContent === 'All')?.click()`);
  await pause(600);
  await shot("g-today-threads-390");
  console.log(await page.evaluate("document.querySelector('.reservoir').outerHTML"));
  const chip = await page.evaluate("document.querySelector('.log .task-chip')?.getAttribute('href') ?? ''");
  console.log("chip", chip);
  await open("#/c/lead/task/1", ".task-page .scroll");
  await shot("h-today-390");

  await open("#/c/lead", ".pill[data-kind=threads]");
  await marker("needs your approval", INSTALL);
  await pill("threads");
  await pause(900);
  const age = (words) => `<span class="row-context">${words}</span>`;
  const task = (title, number, words) => [`<span class="row-title"><span class="row-label">${title}</span><span class="task-number">#${number}</span></span>`, words];
  const said = (title, words) => [`<span class="row-title"><span class="row-icon" data-tone="attention">ICON</span><span class="row-label">${title}</span></span>`, words];
  const rows = [
    said("The install registers a login item, so it needs your approval.", "Your turn · Approve run: ./serve.sh install · 1m ago"),
    task("Search finds a chat by its title", 1, "Your turn · check 2 things, then Land · 3m ago"),
    task("Web push reaches the phone", 3, "Stopped · it failed · 6m ago"),
    task("Chat titles keep their emoji", 2, "In progress · waiting for #1 to land · 8m ago"),
    task("Home sorts chats by last message", 4, "Live · 2h ago"),
  ].map(([title, words]) => [title, age(words)]);
  await page.evaluate(`(() => { document.querySelector('.pill[data-kind=tasks]').remove(); document.querySelector('.pill[data-kind=threads] .pill-count').textContent = '5';
    const list = document.querySelector('.reservoir-list'); const first = list.querySelector('li'); const icon = first.querySelector('.row-icon').innerHTML;
    const made = ${JSON.stringify(rows)}.map(([title, context]) => { const row = first.cloneNode(true); row.querySelector('.row-main').innerHTML = title.replace('ICON', icon) + context; return row; });
    list.replaceChildren(...made);
    document.querySelector('.reservoir-close').insertAdjacentHTML('beforebegin', '<button class="link-action" type="button">Your turn</button>');
    document.querySelector('.reservoir-title').textContent = 'Threads'; })()`);
  await pause(300);
  await shot("g-new-390");

  const card = await story();
  await open("#/c/lead/thread/task-1", ".thread-page .ask-bubble");
  await onTop(card, "Ready: check 2 things, then Land", "attention");
  await pause(300);
  await shot("h-new-390");
  await page.cleanup();
  process.exit(0);
}

// (a) an approval asked in the main chat
await open("#/c/lead", ".log .bubble-need");
await show(".bubble", "needs your approval");
await shot("a-today-390");
await press(".bubble", "needs your approval", `Your turn: ${INSTALL}`);
await pause(900);
await shot("a-today-tap-390");
await open("#/c/lead", ".log .bubble-need");
await page.evaluate(`[...${find(".bubble", "needs your approval")}.querySelectorAll('button')].find((node) => node.textContent.includes('1 reply')).click()`);
await page.until("!!document.querySelector('.thread-page .bubble')", "the reply's thread did not open", 30);
await pause(900);
await shot("a-today-thread-390");
await open("#/c/lead", ".log .bubble-need");
await marker("outside my sandbox", CHECK);
await marker("needs your approval", INSTALL);
await onePill();
await show(".bubble", "needs your approval");
await shot("a-new-390");

// The thread a marker opens: the asking bubble with its buttons, and no second copy of the ask.
const thread_of = async (said) => {
  await open("#/c/lead", ".log .bubble");
  await page.evaluate(`[...${find(".bubble", said)}.querySelectorAll('button')].find((node) => node.classList.contains('thread-bar')).click()`);
  await page.until("!!document.querySelector('.thread-page .ask-bubble')", "the reply's thread did not open", 30);
  await pause(900);
  await page.evaluate("[...document.querySelector('.thread-log').children].filter((node) => node.matches('.ask-bubble') || node.querySelector('.ask-bubble')).forEach((node) => node.remove())");
};
await thread_of("needs your approval");
await draw(".bubble", "needs your approval", asks(INSTALL));
await shot("a-new-thread-390");

// (b) the same after Approve
await draw(".bubble", "needs your approval", pressed(INSTALL, "Approving…"));
await shot("b-new-pending-390");
await draw(".bubble", "needs your approval", decided(`Approved run: ./serve.sh install · ${clock}`));
await shot("b-new-done-390");
const project = await page.evaluate("fetch('api/tasks').then((answer) => answer.json()).then((all) => all[0].project)");
console.log(await post(`api/tasks/${project}/approvals/a2/approve`));
await pause(6000);
await open("#/c/lead", ".log .bubble");
await show(".bubble", "needs your approval");
await shot("b-today-390");

// (c) a failed approved run
await thread_of("outside my sandbox");
await draw(".bubble", "outside my sandbox", decided(`Approved run: ./serve.sh check · ${clock} · failed (exit 1)`, true, "port 4699 is in use"));
await shot("c-new-390");
console.log(await post(`api/tasks/${project}/approvals/a1/approve`));
await pause(6000);
await open("#/c/lead", ".log .bubble");
await show(".bubble", "outside my sandbox");
await shot("c-today-390");
const card = await story();

// (d) Land on a task thread
await open("#/c/lead/thread/task-1", ".thread-page .ask-bubble");
await show(".ask-bubble", "Land");
await shot("d-today-before-390");
await onTop(card, "Ready: check 2 things, then Land", "attention");
await draw(".ask-bubble", "Land", `<div class="ask-options">${button("Landing…", "accent", true)}</div>`);
await page.evaluate("document.querySelector('.thread-log').scrollTop = 0");
await shot("d-new-pending-390");
await open("#/c/lead/thread/task-1", ".thread-page .ask-bubble");
await onTop(card, "Live", "muted");
await draw(".ask-bubble", "", decided(`Landed #1 · ${clock}`), ".ask-options, .bubble-tag, .bubble-body strong");
await page.evaluate("document.querySelector('.thread-log').scrollTop = 0");
await shot("d-new-done-390");
await open("#/c/lead/thread/task-1", ".thread-page .ask-bubble");
await press(".ask-bubble", "Land", "Land");
await pause(8000);
await shot("d-today-390");

// (f) Reply on a To check item in a thread: as it is, then the same press with the button's own `dialog.close()`
// held back, which is the whole change (checks.js `CheckRow` `reply`)
const thread = "#/c/lead/thread/task-1";
const reply = `${find(".check-bubble", "matched words")}.querySelector('[aria-label^="Reply:"]').click()`;
await open(thread, ".thread-page .check-bubble");
await show(".check-bubble", "matched words");
await page.evaluate(reply);
await pause(1500);
console.log("reply today ->", await page.evaluate("location.hash"));
await shot("f-today-390");
await open(thread, ".thread-page .check-bubble");
await page.evaluate(`(() => { const close = HTMLDialogElement.prototype.close; HTMLDialogElement.prototype.close = () => {}; ${reply}; HTMLDialogElement.prototype.close = close; })()`);
await pause(1500);
console.log("reply without close ->", await page.evaluate("location.hash"), await page.evaluate("document.querySelector('.thread-page .reply-quote-text')?.textContent ?? 'no quote'"));
await shot("f-new-390");

// (e) a To check Pass: an item lives only in its thread, so the To check sheet has no "after"
await open(thread, ".thread-page .check-bubble");
await onTop(card, "Ready: check 1 thing, then Land", "attention");
await show(".check-bubble", "long chat title");
await draw(".check-bubble", "long chat title", `<p class="status-line">Passed · ${clock}</p>`, ".check-acts, .check-state");
await shot("e-new-390");
await open(thread, ".thread-page .check-bubble");
await page.evaluate(`document.querySelector('.thread-page .check-bubble [aria-label^="Pass:"]').click()`);
await pause(5000);
await shot("e-today-390");

await page.cleanup();
process.exit(0);
