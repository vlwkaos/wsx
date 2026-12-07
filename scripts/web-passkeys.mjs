#!/usr/bin/env node
// Settings > Secrets in a real page (docs/secrets.md "Proof", "The web journey"), run by
// scripts/web_passkeys.py with --browser. Chrome's virtual authenticator (CDP `WebAuthn`) is the
// device's passkey, its user verified. Captures the screens of the agreed mockups.
// Usage: node web-passkeys.mjs <site-url> <pair-code> <passkey-code> <Global GITHUB_TOKEN> <capture-dir>
import { launch, pair } from "./web-cdp.mjs";

const [siteUrl, pairCode, passkeyCode, globalValue, captures] = process.argv.slice(2);
const cdp = await launch({ captures, prefix: "secrets-", timeoutSeconds: 150 });
const { send, evaluate, until, viewport, capture, fail, cleanup, go, text, count, key } = cdp;
let steps = 0;
const step = () => { steps += 1; };
const section = (label) => `document.querySelector('section[aria-label=${JSON.stringify(label)}]')`;
const click = (expression) => evaluate(`(${expression}).click()`);
// The client's confirmation dialog: confirm it, which asks the virtual authenticator.
const confirm = async () => {
  await until("!!document.querySelector('dialog[open] .button-primary, dialog[open] .button-danger')", "the gate dialog did not open");
  await click("document.querySelector('dialog[open] .button-primary, dialog[open] .button-danger')");
};
// Narrow and wide are two trees: a resize across them mounts the page again. Wait for the new one.
const resize = async (width, height, scale) => {
  await evaluate("document.querySelector('.settings').dataset.before = 'resize'");
  await viewport(width, height, scale);
  await until(`!document.querySelector('.settings[data-before]') && !!${section("Global")}`, `the page at ${width} did not load`);
};
// A stored row's button: Show and Hide by their text, the icon buttons by their label.
const rowButton = (list, name, label) => `[...${section(list)}.querySelectorAll('.secret:not([data-pending])')].find((row) => row.querySelector('.secret-name')?.textContent === ${JSON.stringify(name)})
  .querySelector(${JSON.stringify(label === "Show" || label === "Hide" ? "button.button-sm" : `[aria-label="${label} ${name}"]`)})`;

try {
  await viewport(390, 844, 2);
  await send("WebAuthn.enable", { enableUI: false });
  await send("WebAuthn.addVirtualAuthenticator", {
    options: { protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  const origin = new URL(siteUrl).origin;
  await send("Browser.grantPermissions", { origin, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await pair(cdp, siteUrl, pairCode);
  await go("#/settings/secrets");
  await until("!!document.querySelector('[aria-label=\"Passkey code\"]')", "no Set up passkey on a device without one");
  await evaluate(`(() => { const input = document.querySelector('[aria-label="Passkey code"]'); input.value = ${JSON.stringify(passkeyCode)};
    input.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await until("!document.querySelector('form.field button').disabled", "the passkey form did not take the code");
  await click("document.querySelector('form.field button')");
  await until("!document.querySelector('[aria-label=\"Passkey code\"]') && !!" + section("Global"), "the passkey was not set up");
  step();

  // The lists: Global first, then the project; every value hidden.
  const labels = await text("section .secret-head h2");
  if (labels[0] !== "Global · every project" || !labels.includes("project")) await fail(`lists: ${labels}`);
  if (await count(".secret-value")) await fail("a value shows before Show");
  if (!(await text(".secret .option-hint")).every((hint) => hint.includes("••••••••"))) await fail("a row is not masked");
  await capture("list-390");
  await resize(1280, 800, 1);
  await capture("list-1280");
  await resize(390, 844, 2);
  step();

  // Show, then Hide.
  await click(rowButton("Global", "GITHUB_TOKEN", "Show"));
  await until("!!document.querySelector('dialog[open]')", "no gate for Show");
  await capture("gate-390");
  await confirm();
  await until(`document.querySelector('.secret-value')?.textContent === ${JSON.stringify(globalValue)}`, async () => `Show did not reveal the value (toast: ${await evaluate("document.querySelector('.notice-text')?.textContent ?? 'none'")})`);
  await until("[...document.querySelectorAll('.secret .option-hint')].some((hint) => /hides in 0:[0-9]{2}/.test(hint.textContent))", "no hides-in clock");
  await capture("shown-390");
  await click(rowButton("Global", "GITHUB_TOKEN", "Hide"));
  await until("!document.querySelector('.secret-value')", "Hide did not drop the value");
  step();

  // Copy: the clipboard holds it and a toast names it.
  await click(rowButton("Global", "GITHUB_TOKEN", "Copy"));
  await confirm();
  await until("document.querySelector('.notice-text')?.textContent === 'Copied GITHUB_TOKEN'", "no Copied toast");
  const copied = await evaluate("navigator.clipboard.readText()");
  if (copied !== globalValue) await fail("the clipboard does not hold the copied value");
  step();

  // A pasted .env in the project's list: new, replaces, overrides Global, a bad line by number.
  const paste = async () => {
    await click(`${section("project")}.querySelector('[aria-label="Add to project"]')`);
    await until(`!!${section("project")}.querySelector('textarea')`, "Add opened no field");
    const pasted = "GITHUB_TOKEN=ghp_paste_override_1234\nPROJECT_KEY=pk_paste_replace_5678\nSTRIPE_SECRET_KEY=sk_paste_new_9012\nnot a pair\n";
    await evaluate(`(() => { const field = ${section("project")}.querySelector('textarea'); field.focus();
      const data = new DataTransfer(); data.setData('text/plain', ${JSON.stringify(pasted)});
      field.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true })); })()`);
    await until("document.querySelectorAll('[data-pending]').length === 3", "the paste listed no 3 pending rows");
    const notes = (await text("[data-pending] .option-hint")).map((hint) => hint.split(" · ")[0]);
    if (notes.join("|") !== "overrides Global|replaces|new") await fail(`pending notes: ${notes}`);
    if (!(await text(".field-note")).includes("Line 4 skipped: not NAME=value")) await fail("the bad line is not reported by number");
    if ((await text("[data-pending]")).some((row) => row.includes("paste_"))) await fail("a pending value shows");
  };
  await paste();
  await capture("paste-390");
  await resize(1280, 800, 1);
  await paste();
  await capture("paste-1280");
  await resize(390, 844, 2);
  await paste();
  step();

  // An open double quote takes Enter as a newline; the closing quote's Enter parses.
  await evaluate(`${section("project")}.querySelector('textarea').focus()`);
  await send("Input.insertText", { text: 'PEM_KEY="-----BEGIN KEY-----' });
  await key("Enter", 13, { text: "\r" });
  if (!(await evaluate(`${section("project")}.querySelector('textarea').value.includes('\\n')`))) await fail("Enter in an open quote did not insert a newline");
  if (await count("[data-pending]") !== 3) await fail("Enter in an open quote parsed");
  await send("Input.insertText", { text: 'abc-----END KEY-----"' });
  await key("Enter", 13, { text: "\r" });
  await until("document.querySelectorAll('[data-pending]').length === 4", "the closed quote's Enter did not parse");
  step();

  // The page goes hidden (a password manager) and comes back: the pending rows stay, a shown value goes.
  await click(rowButton("Global", "GITHUB_TOKEN", "Show"));
  await confirm();
  await until("!!document.querySelector('.secret-value')", async () => `Show did not reveal the value (toast: ${await evaluate("document.querySelector('.notice-text')?.textContent ?? 'none'")})`);
  // ^ Headless Chrome keeps a page visible: this sets what the page reads, then tells it.
  await evaluate(`(() => { Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
    Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
    document.dispatchEvent(new Event('visibilitychange'));
    delete document.hidden; delete document.visibilityState; document.dispatchEvent(new Event('visibilitychange')); })()`);
  await until("!document.querySelector('.secret-value')", "the shown value stayed when the page was hidden");
  if (await count("[data-pending]") !== 4) await fail("the pending rows went when the page was hidden");
  step();

  // Save: one passkey check for all, then the names listed masked.
  await click("[...document.querySelectorAll('button.button-primary')].find((button) => button.textContent.startsWith('Save'))");
  await until("!!document.querySelector('dialog[open]')", "no gate for Save");
  await capture("save-390");
  await confirm();
  await until("!document.querySelector('[data-pending]')", "Save did not end");
  await until(`[...${section("project")}.querySelectorAll('.secret-name')].map((name) => name.textContent).join() .includes('STRIPE_SECRET_KEY')`, "the saved names are not listed");
  if (await count(".secret-value")) await fail("a value shows after Save");
  if ((await evaluate("document.body.innerText")).includes("paste_")) await fail("a saved value is on the page");
  step();
  // ^ The boot before pairing reads the session unpaired; a 401 of the secrets API is a defect.
  const defects = cdp.problems.filter((problem) => !/status of 401 .*\/api\/session$/.test(problem));
  if (defects.length) await fail(`the page logged problems:\n${defects.join("\n")}`);
  console.log(`secrets page: ${steps} steps`);
} catch (error) {
  await fail(String(error?.stack ?? error));
} finally {
  await cleanup();
}
