// Find in a chat: a bar under the top row that marks each match of the typed text in the
// conversation, case-insensitive, and scrolls to the current one. It starts at the newest
// match; Enter and ↑ go to the older one, Shift+Enter and ↓ to the newer one, Esc closes.
// A page may read more history for the typed words (`onQuery`, docs/web-client-chat.md "Find").
import { html, Icon, useEffect, useLayoutEffect, useRef, useState } from "./lib.js";

// ^ CSS Custom Highlight API: the marks paint over the rendered text, so the conversation's
// DOM stays as Preact and the markdown renderer wrote it. A browser without it still counts
// and scrolls.
const marks = globalThis.CSS?.highlights && globalThis.Highlight ? CSS.highlights : null;

export const FindButton = ({ open, onClick }) => html`
  <button class="icon-button" type="button" aria-label="Find in chat" title="Find" aria-pressed=${open} onClick=${onClick}><${Icon} name="search" /></button>`;

// The text ranges in `log` that match `query`, in reading order. Text in a closed
// <details>, other than its summary, is not on the screen and does not count.
function find(log, query) {
  const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
  const walker = document.createTreeWalker(log, NodeFilter.SHOW_TEXT);
  const ranges = [];
  for (let node = walker.nextNode(); node instanceof Text; node = walker.nextNode()) {
    const parent = node.parentElement;
    if (!parent) continue;
    const closed = parent.closest("details:not([open])");
    if (closed && !parent.closest("summary")) continue;
    for (const match of node.data.matchAll(pattern)) {
      const range = new Range();
      range.setStart(node, match.index);
      range.setEnd(node, match.index + match[0].length);
      ranges.push(range);
    }
  }
  return ranges;
}

// The typed words reach `onQuery` once typing pauses this long.
const QUERY_MS = 250;

// `log`: the conversation's node. `reveal`: scrolls a node of it into view (lib.js
// `useFollowEnd`). `loading`: the history for the query is not in yet. `onQuery`: the typed
// words, after a pause.
export function FindBar({ log, reveal, loading, onQuery, onClose }) {
  const [query, setQuery] = useState("");
  // ^ The current match from the oldest; null starts at the newest.
  /** @type {State<number | null>} */
  const [at, setAt] = useState(null);
  /** @type {Range[]} */
  const noRanges = [];
  const [ranges, setRanges] = useState(noRanges);
  const count = ranges.length;
  const field = useRef(null);
  const before = useRef(null);
  const current = at == null ? count - 1 : Math.min(at, count - 1);

  useLayoutEffect(() => {
    before.current = document.activeElement;
    field.current?.focus();
    // ^ Closing gives the focus back to what had it, as a menu does.
    return () => {
      marks?.delete("find");
      marks?.delete("find-current");
      if (document.activeElement === document.body || !document.activeElement?.isConnected) before.current?.focus?.();
    };
  }, []);

  useEffect(() => {
    if (!onQuery) return undefined;
    const timer = setTimeout(() => onQuery(query), QUERY_MS);
    return () => clearTimeout(timer);
  }, [query]);

  // Marks again when the query changes and when rows arrive or open (a fold, Show earlier).
  useEffect(() => {
    const node = log.current;
    if (!node) return undefined;
    let frame = 0;
    // ^ A query scrolls to its newest match once, as soon as there is one: rows that arrive
    // later do not move the reader.
    let shown = false;
    const mark = () => {
      frame = 0;
      const found = query ? find(node, query) : [];
      setRanges(found);
      marks?.set("find", new Highlight(...found));
      if (!shown && found.length) {
        shown = true;
        reveal(found.at(-1).startContainer.parentElement);
      }
    };
    mark();
    const observer = new MutationObserver(() => { frame ||= requestAnimationFrame(mark); });
    observer.observe(node, { childList: true, subtree: true, characterData: true });
    return () => { observer.disconnect(); cancelAnimationFrame(frame); };
  }, [query, log.current]);

  // The current match has its own mark, set in the same frame as the count and again on
  // each re-mark, because a re-render can replace the text node of the old range.
  useLayoutEffect(() => {
    const range = ranges[current];
    if (range) marks?.set("find-current", new Highlight(range));
    else marks?.delete("find-current");
  }, [ranges, current]);
  // ^ A step to another match scrolls to it, in the middle of the log.
  useLayoutEffect(() => {
    if (at != null) reveal(ranges[current]?.startContainer.parentElement);
  }, [at]);

  // ^ Not while rows still go in above: the count from the oldest would move under the reader.
  const step = (delta) => count && !loading && setAt((current + delta + count) % count);
  const key = (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
    } else if (event.key === "Enter" || event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      step(event.key === "ArrowDown" || (event.key === "Enter" && event.shiftKey) ? 1 : -1);
    }
  };
  const words = !query ? "" : loading ? "…" : `${count ? current + 1 : 0}/${count}`;
  return html`
    <div class="find" role="search">
      <input class="input find-field" ref=${field} type="search" aria-label="Find in chat" placeholder="Find"
        autocomplete="off" enterkeyhint="search" value=${query} onKeyDown=${key}
        onInput=${(event) => { setQuery(event.currentTarget.value); setAt(null); }} />
      <span class="find-count" aria-live="polite">${words}</span>
      <button class="icon-button" type="button" aria-label="Previous match" disabled=${!count || loading} onClick=${() => step(-1)}><${Icon} name="up" /></button>
      <button class="icon-button" type="button" aria-label="Next match" disabled=${!count || loading} onClick=${() => step(1)}><${Icon} name="down" /></button>
      <button class="icon-button" type="button" aria-label="Close find" onClick=${onClose}><${Icon} name="fail" /></button>
    </div>`;
}
