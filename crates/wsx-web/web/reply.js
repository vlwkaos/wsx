// Reply to one message in the session chat and the project chat (docs/web-client-chat.md
// "Replies"): a double tap on a message (a double click with a mouse) opens a menu, and Reply puts
// a one-line quote above the composer. A session chat sends it as `> <that line>` ahead of the
// words; the project chat sends the quoted entry's id (or the To check item's) as `quote`, and its
// host draws the line. A tap on a quote goes to what it quotes (`Quote`). A row that can be quoted
// has `data-quote`, its first line as the server cuts it (sent as `quote`).
import { html, Icon, useLayoutEffect, useRef, useState } from "./lib.js";
import { sheetHash } from "./store.js";
import { toast } from "./ui.js";
import { useDismiss, useGesture } from "./interact.js";

// The text after a leading quote line, and that line (or null).
export function splitQuote(text) {
  const quoted = /^> (.*)\n\n?/.exec(text ?? "");
  return quoted ? [quoted[1], text.slice(quoted[0].length)] : [null, text ?? ""];
}

export const withQuote = (quote, body) => quote ? `> ${quote}\n\n${body}` : body;

// Words that open with a quote line as `quoted`, that line, and `text`, the rest.
export function quoteSplit(text) {
  const [quoted, rest] = splitQuote(text);
  return { quoted, text: rest.trim() };
}

// A message of the log marked as found for two seconds.
export function markFound(target) {
  target.dataset.found = "";
  setTimeout(() => delete target.dataset.found, 2000);
}

// A quote as a button that goes to what it quotes. `id`: the quoted entry's id; the bubble with
// that `data-id` in this log shows it, else the page goes to its place (`thread`, none for the
// main chat) and reads the chat around it there (`quote-jump`, tasks.js). `check`: the To check
// item (`c<n>`) quoted; its bubble has that `data-id`, and when the log lacks it the To check list
// opens at it. `thread` with no `id`: the thread of the task whose ask is quoted. None of these:
// a session chat's quoted words, shown at the newest message above with that first line.
export function Quote({ quote, id = null, check = null, thread = null, project = null }) {
  const go = (event) => {
    const button = event.currentTarget;
    const log = button.closest("[role=log]");
    const above = (other) => other.dataset.quote === quote && (other.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING)
      && !other.contains(button);
    const target = check != null || id != null ? log?.querySelector(`[data-id="${check ?? id}"]`)
      : thread == null ? [...(log?.querySelectorAll("[data-quote]") ?? [])].filter(above).at(-1) : null;
    if (!target && check != null && thread != null) {
      location.hash = sheetHash(project, "thread", thread);
      return;
    }
    if (!target && (id != null || thread != null)) {
      dispatchEvent(new CustomEvent("quote-jump", { detail: { id, thread } }));
      return;
    }
    if (!target) {
      toast("That message is no longer in the conversation shown here.");
      return;
    }
    // ^ The log owns its scroll (`useFollowEnd`, lib.js `reveal`): it moves there and leaves the end in the same task.
    dispatchEvent(new CustomEvent("quote-show", { detail: target }));
    markFound(target);
  };
  return html`<button class="quote" type="button" aria-label=${`Go to the quoted message: ${quote}`} onClick=${go}>${quote}</button>`;
}

// A sent message: its quote, then its words.
export function Quoted({ text, words }) {
  const [quote, rest] = splitQuote(text);
  return html`
    ${quote != null && html`<${Quote} quote=${quote} />`}
    ${rest && html`<p class="prose">${words ? words(rest) : rest}</p>`}`;
}

// The quote inside the composer box, over the field: a reply mark, the quoted line, its remove (×).
export const QuoteChip = ({ quote, onRemove }) => quote ? html`
  <div class="reply-quote">
    <span class="reply-quote-mark" aria-hidden="true"><${Icon} name="reply" /></span>
    <span class="reply-quote-text"><span class="visually-hidden">Replying to: </span>${quote}</span>
    <button class="icon-button" type="button" title="Remove" aria-label="Remove the quote" onClick=${onRemove}><${Icon} name="fail" /></button>
  </div>` : null;

// The log's double tap and its menu. `onReply(quote, id, key)` takes a row's quote, its id (a
// string, or undefined) and its key (`data-key`). Returns the ref for the log element (it also fills `ref`) and the menu
// to render beside it.
export function useReply(onReply, ref) {
  const [menu, setMenu] = useState(null);
  const gestures = useGesture({ over: "[data-quote]", doubleTap: (row, point) => { if (row.dataset.quote) setMenu({ row, ...point }); } }, ref);
  return [gestures, menu && html`<${Menu} menu=${menu} onReply=${onReply} onClose=${() => setMenu(null)} />`];
}

// Reply and Copy where the message was tapped. A tap outside, Escape or a scroll closes it.
function Menu({ menu, onReply, onClose }) {
  const node = useRef();
  useLayoutEffect(() => {
    const box = node.current.getBoundingClientRect();
    node.current.style.left = `${Math.max(0, Math.min(menu.x, innerWidth - box.width))}px`;
    node.current.style.top = `${Math.max(0, Math.min(menu.y, innerHeight - box.height))}px`;
    node.current.querySelector("button").focus({ preventScroll: true });
  }, [menu]);
  useDismiss(true, node, onClose, { scroll: true });
  const copy = async () => {
    onClose();
    const words = menu.row.querySelector(".prose, .markdown")?.innerText ?? menu.row.dataset.quote;
    try {
      await navigator.clipboard.writeText(words);
      toast("Copied");
    } catch {
      toast("Copy failed");
    }
  };
  return html`
    <div class="reply-menu" role="menu" aria-label="Message" ref=${node}>
      <button role="menuitem" type="button" onClick=${() => { onClose(); onReply(menu.row.dataset.quote, menu.row.dataset.id, menu.row.dataset.key); }}><${Icon} name="reply" />Reply</button>
      <button role="menuitem" type="button" onClick=${copy}><${Icon} name="copy" />Copy</button>
    </div>`;
}
