// The options of README.md "Rename, three options": the real build's screens, changed in the page
// only (no product code). render.mjs runs it over its fixture (`render.mjs rename`).
// A: the bottom sheet (`.task-sheet`, as Usage and To check). B: the card New chat uses
// (`.sheet`), tidied. C: the bottom sheet, one menu item and one field per name.
import fs from "node:fs";
import path from "node:path";
import { animationsEnded, pause } from "../../../scripts/web-cdp.mjs";

// ^ One focus mark, as the composer's: the field's own border in the accent, no outline outside it.
// A value reads in the text color; today it takes the label's muted one, like a placeholder.
const CSS = ".input:focus-visible { outline: none; border-color: var(--color-accent); } .field .input { color: var(--color-text); }";
const MAIN = { chat: "wsx", lead: "Juniper" };
const OTHER = { chat: "lead-set-limits", lead: "Otter", name: "Disk limits" };

const field = (label, value, note) => `<label class="field">${label}<input class="input" type="text" value="${value}"><span class="field-note">${note}</span></label>`;
const nameField = field("Name", OTHER.name, `Links keep the id ${OTHER.chat}`);
const leadField = (lead) => field("Lead's name", lead, "Empty: the word it was given");

// Each screen of an option: its caption, the chat, the menu's items, and the sheet's title and fields.
const OPTIONS = {
  a: {
    bottom: true,
    screens: [
      ["Main chat: the menu", MAIN, ["Rename lead"]],
      ["Main chat: the sheet", MAIN, ["Rename lead"], "Rename lead", leadField(MAIN.lead)],
      ["Other chat: the menu", OTHER, ["Rename chat and lead"]],
      ["Other chat: the sheet", OTHER, ["Rename chat and lead"], "Rename chat and lead", nameField + leadField(OTHER.lead)],
    ],
  },
  b: {
    bottom: false,
    screens: [
      ["Main chat: the menu", MAIN, ["Rename lead"]],
      ["Main chat: the card", MAIN, ["Rename lead"], "Rename lead", leadField(MAIN.lead)],
      ["Other chat: the menu", OTHER, ["Rename chat and lead"]],
      ["Other chat: the card", OTHER, ["Rename chat and lead"], "Rename chat and lead", nameField + leadField(OTHER.lead)],
    ],
  },
  c: {
    bottom: true,
    screens: [
      ["Other chat: two items", OTHER, ["Rename chat", "Rename lead"]],
      ["Rename chat", OTHER, [], "Rename chat", nameField],
      ["Rename lead", OTHER, [], "Rename lead", leadField(OTHER.lead)],
      ["Main chat: the sheet", MAIN, [], "Rename lead", leadField(MAIN.lead)],
    ],
  },
};

const menuItem = (text) => `[...document.querySelectorAll('[role=menuitem]')].find((node) => node.textContent === ${JSON.stringify(text)})`;

export async function renameOptions({ page, work }) {
  // ^ A load of its own for each screen, so no change made to the page is left for the next one.
  const open = async (chat, mocked = true) => {
    await page.send("Page.reload");
    await pause(400);
    await page.go("#/");
    await page.go(`#/c/${chat}`);
    await page.until("!!document.querySelector('.bar .more-button') && !!document.querySelector('.log .bubble')", "the chat did not open");
    // ^ A constructed sheet: the site's content security policy drops a <style> element.
    if (mocked) await page.evaluate(`(() => { const sheet = new CSSStyleSheet(); sheet.replaceSync(${JSON.stringify(CSS)}); document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet]; })()`);
  };
  const openMenu = async () => {
    await page.evaluate("document.querySelector('.bar .more-button').click()");
    await page.until(`!!${menuItem("Rename chat")}`, "the menu did not open");
  };
  const shoot = async (name) => {
    await animationsEnded(page.until);
    await pause(500);
    const file = path.join(work, `${name}.png`);
    fs.writeFileSync(file, Buffer.from((await page.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    return file;
  };
  // The caret after the name, nothing selected.
  const focusLast = "(() => { const input = [...document.querySelectorAll('dialog[open] input')].at(-1); input.focus(); input.setSelectionRange(input.value.length, input.value.length); })()";

  const screen = async (option, index) => {
    const [, chat, items, title, fields] = OPTIONS[option].screens[index];
    await open(chat.chat);
    if (!title) {
      await openMenu();
      await page.evaluate(`(() => { const item = ${menuItem("Rename chat")};
        for (const text of ${JSON.stringify(items)}) item.before(Object.assign(item.cloneNode(), { textContent: text }));
        item.remove(); })()`);
    } else if (!OPTIONS[option].bottom) {
      await openMenu();
      await page.evaluate(`${menuItem("Rename chat")}.click()`);
      await page.until("!!document.querySelector('dialog.sheet[open] form')", "the card did not open");
      await page.evaluate(`(() => { const form = document.querySelector('dialog.sheet[open] form');
        form.querySelector('.sheet-title').textContent = ${JSON.stringify(title)};
        form.querySelectorAll('.field').forEach((node) => node.remove());
        form.querySelector('.sheet-title').insertAdjacentHTML('afterend', ${JSON.stringify(fields)}); })()`);
      await page.evaluate(focusLast);
    } else {
      // ^ The Usage sheet's own parts (grip, bar with Back, scroll), as high as its content.
      await page.go(`#/c/${chat.chat}/usage`);
      await page.until("!!document.querySelector('dialog.task-sheet[open] .bar-title')", "the Usage sheet did not open");
      await pause(800);
      await page.evaluate(`(() => { const sheet = document.querySelector('dialog.task-sheet[open]'); sheet.dataset.fit = 'true';
        sheet.querySelector('.bar-title').innerHTML = '<span class="bar-label">' + ${JSON.stringify(title)} + '</span>';
        sheet.querySelectorAll('.bar > :not(.bar-title):not(:first-child)').forEach((node) => node.remove());
        const body = sheet.querySelector('.scroll'); body.style.padding = 'var(--space-2) var(--space-4) var(--space-4)';
        body.innerHTML = '<form class="sheet-form">' + ${JSON.stringify(fields)} + '<div class="actions sheet-actions"><button class="button button-primary" type="button">Save</button></div></form>';
        body.querySelectorAll('.field + .field').forEach((node) => { node.style.marginTop = 'var(--space-3)'; }); })()`);
      await page.evaluate(focusLast);
    }
    if (title) {
      const mark = await page.evaluate("(() => { const input = document.activeElement, style = getComputedStyle(input); return [input.tagName, style.outlineStyle, input.selectionStart === input.selectionEnd]; })()");
      if (mark.join() !== "INPUT,none,true") throw new Error(`${option}-${index}: the focused field is ${mark}, not one mark with no selection`);
    }
    return shoot(`${option}-${index}`);
  };

  // Phones side by side under their captions, on the picture's page.
  const strip = async (name, shots) => {
    const html = path.join(work, `${name}.html`);
    fs.writeFileSync(html, `<!doctype html><meta charset="utf-8"><body style="margin:0;background:#3a3a40;font:16px -apple-system,sans-serif;color:#fff">
<div id="all" style="display:inline-flex;gap:20px;padding:20px">${shots.map(([caption, file]) =>
      `<figure style="margin:0"><figcaption style="padding:0 0 8px">${caption}</figcaption><img src="data:image/png;base64,${fs.readFileSync(file).toString("base64")}" style="display:block;width:390px"></figure>`).join("")}</div>`);
    await page.viewport(20 + 410 * shots.length, 900, 2);
    await page.send("Page.navigate", { url: `file://${html}` });
    await page.until(`location.href.endsWith("${name}.html") && [...document.images].length === ${shots.length} && [...document.images].every((image) => image.complete)`, "the strip did not load");
    const box = await page.evaluate("(({ width, height }) => ({ width, height }))(document.getElementById('all').getBoundingClientRect())");
    await page.capture(name, { x: 0, y: 0, ...box, scale: 1 });
  };

  const strips = [];
  await page.viewport(390, 844, 2);
  // ^ For comparison, as the build is: the rename card, New chat, and a bottom sheet.
  const today = [];
  await open(OTHER.chat, false);
  await openMenu();
  await page.evaluate(`${menuItem("Rename chat")}.click()`);
  await page.until("!!document.querySelector('dialog.sheet[open] input')", "the sheet did not open");
  today.push(["Today: Rename chat", await shoot("now-0")]);
  await open(MAIN.chat, false);
  await page.go("#/");
  await page.until("!!document.querySelector('.new-chat')", "Home has no New chat");
  await page.evaluate("document.querySelector('.new-chat').click()");
  await page.until("!!document.querySelector('dialog.sheet[open] input[name=name]')", "New chat did not open");
  today.push(["Today: New chat (same card)", await shoot("now-1")]);
  await open(MAIN.chat, false);
  await page.go(`#/c/${MAIN.chat}/usage`);
  await page.until("!!document.querySelector('dialog.task-sheet[open]')", "Usage did not open");
  await pause(800);
  today.push(["Today: Usage (bottom sheet)", await shoot("now-2")]);
  strips.push(["rename-today", today]);

  for (const option of Object.keys(OPTIONS)) {
    await page.viewport(390, 844, 2);
    const shots = [];
    for (let index = 0; index < OPTIONS[option].screens.length; index += 1) shots.push([OPTIONS[option].screens[index][0], await screen(option, index)]);
    strips.push([`rename-option-${option}`, shots]);
  }
  for (const [name, shots] of strips) {
    await strip(name, shots);
    console.log(`${name}.png`);
  }
}
