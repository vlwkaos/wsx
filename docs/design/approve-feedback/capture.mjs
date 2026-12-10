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
await draw(".bubble", "outside my sandbox", asks(CHECK), ".bubble-need, .thread-bar");
await draw(".bubble", "needs your approval", asks(INSTALL), ".bubble-need, .thread-bar");
await shot("a-new-390");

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
await draw(".bubble", "outside my sandbox", decided(`Approved run: ./serve.sh check · ${clock} · failed (exit 1)`, true, "port 4699 is in use"), ".bubble-need, .thread-bar");
await shot("c-new-390");
console.log(await post(`api/tasks/${project}/approvals/a1/approve`));
await pause(6000);
await open("#/c/lead", ".log .bubble");
await show(".bubble", "outside my sandbox");
await shot("c-today-390");

// (d) Land on a task thread
await open("#/c/lead/thread/task-1", ".thread-page .ask-bubble");
await show(".ask-bubble", "Land");
await shot("d-today-before-390");
await draw(".ask-bubble", "Land", `<div class="ask-options">${button("Landing…", "accent", true)}</div>`);
await shot("d-new-pending-390");
await draw(".ask-bubble", "Search", decided(`Landed #1 · ${clock}`), ".ask-options, .bubble-tag, .bubble-body strong");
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

// (e) a To check Pass
await open(thread, ".thread-page .check-bubble");
await show(".check-bubble", "long chat title");
await draw(".check-bubble", "long chat title", `<p class="status-line">Passed · ${clock}</p>`, ".check-acts, .check-state");
await shot("e-thread-new-390");
await open(thread, ".thread-page .check-bubble");
await page.evaluate(`document.querySelector('.thread-page .check-bubble [aria-label^="Pass:"]').click()`);
await pause(5000);
await shot("e-thread-today-390");

// (e) the same in the To check sheet
const sheet = "#/c/lead/checks";
const row = (text) => `[...document.querySelectorAll('.check-list .check-item')].find((node) => node.textContent.includes(${JSON.stringify(text)}))`;
await open(sheet, ".check-list .check-item");
await shot("e-sheet-today-before-390");
await page.evaluate(`(() => { const row = ${row("matched words")}; row.querySelector('.check-acts').remove(); document.querySelector('dialog[open] .check-all').remove(); row.querySelector('.check-words').insertAdjacentHTML('beforeend', '<p class="check-state">Passed · ${clock}</p>'); row.dataset.state = 'passed'; document.querySelector('dialog[open] .bar-state').textContent = 'nothing open'; })()`);
await shot("e-sheet-new-390");
await open(sheet, ".check-list .check-item");
await page.evaluate(`${row("matched words")}.querySelector('[aria-label^="Pass:"]').click()`);
await pause(4000);
await shot("e-sheet-today-390");

await page.cleanup();
process.exit(0);
