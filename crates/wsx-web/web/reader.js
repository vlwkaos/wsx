// A text file full screen over the page (docs/web-client.md "Text reader"): a markdown file
// rendered as an answer is, any other file as one code block colored by its extension. A text
// file a message carries opens here instead of leaving the page (chat.js `Attachments`); the
// files page reads with the same parts (files.js).
import { html, Icon, Loading, render, useEffect, useRef, useState } from "./lib.js";
import { Code, Markdown } from "./markdown.js";
import { useOverlay } from "./ui.js";
import { coarse } from "./viewer.js";

// ^ Above this a file is shown without colors: each token is a node, and a phone lays out
// every node of the block at once.
export const FILE_COLOR_LIMIT = 400_000;
export const isMarkdown = (name) => /\.(md|markdown)$/i.test(name);
// The extension, the language a code block names and colors by.
export const extensionOf = (name) => (/\.([^./]+)$/.exec(name)?.[1] ?? "text").toLowerCase();

// A file's text as a reader shows it. An HTML file is code here, never a page.
export function FileText({ name, text }) {
  if (isMarkdown(name)) return html`<div class="reader-markdown"><${Markdown} text=${text} /></div>`;
  return html`
    ${text.length > FILE_COLOR_LIMIT && html`<p class="note">Over ${Math.round(FILE_COLOR_LIMIT / 1000)} KB: shown without colors.</p>`}
    <${Code} source=${text} language=${extensionOf(name)} limit=${FILE_COLOR_LIMIT} />`;
}

// Open `file` ({ src, name }); the focus goes back to `opener`.
export function openText(file, opener) {
  const host = document.body.appendChild(document.createElement("div"));
  const closed = () => {
    render(null, host);
    host.remove();
    opener?.focus({ preventScroll: true });
  };
  render(html`<${TextReader} file=${file} onClosed=${closed} />`, host);
}

// A plain tap on a text file's link opens the reader; with a modifier key the link opens as a link does.
export function openTextLink(event, file) {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  openText(file, event.currentTarget);
}

function TextReader({ file, onClosed }) {
  const dialog = useRef();
  const { close, closed, cancel } = useOverlay(dialog, onClosed);
  /** @type {State<string | null>} */
  const [text, setText] = useState(null);
  const [failure, setFailure] = useState("");
  const [source, setSource] = useState(false);
  useEffect(() => {
    const reading = new AbortController();
    fetch(file.src, { credentials: "same-origin", signal: reading.signal })
      .then((response) => response.ok ? response.text() : Promise.reject(new Error(String(response.status))))
      .then(setText)
      .catch((error) => { if (!(error instanceof Error && error.name === "AbortError")) setFailure("The file could not be read."); });
    return () => reading.abort();
  }, []);
  // ^ iPhone: a download link leaves the home-screen app for a page with no way back, so a
  // touch screen shares the text it already has; elsewhere the link's own `download` runs.
  const save = async (event) => {
    if (!coarse()) return;
    event.preventDefault();
    if (text === null) return;
    const shared = new File([text], file.name, { type: "text/plain" });
    try {
      if (!navigator.canShare?.({ files: [shared] })) throw new Error("cannot share");
      await navigator.share({ files: [shared] });
    } catch (error) {
      if (!(error instanceof Error && error.name === "AbortError")) setFailure("This device cannot share the file.");
    }
  };
  const saveLabel = coarse() ? "Share" : "Download";
  const markdown = isMarkdown(file.name);
  const body = text === null ? (failure ? null : html`<${Loading} />`)
    : source ? html`<${Code} source=${text} language=${extensionOf(file.name)} limit=${FILE_COLOR_LIMIT} />`
    : html`<${FileText} name=${file.name} text=${text} />`;
  return html`
    <dialog class="viewer reader" ref=${dialog} aria-label=${file.name} onCancel=${cancel} onClose=${closed}>
      <div class="viewer-bar">
        <strong class="reader-name path">${file.name}</strong>
        ${markdown && text !== null && html`<button class="link-action" type="button" onClick=${() => setSource(!source)}>${source ? "Rendered" : "Source"}</button>`}
        <a class="icon-button" href=${file.src} download=${file.name} aria-label=${saveLabel} title=${saveLabel} onClick=${save}><${Icon} name="share" /></a>
        <button class="icon-button" type="button" aria-label="Close" autofocus onClick=${close}><${Icon} name="fail" /></button>
      </div>
      <div class="reader-body" tabindex="-1">
        ${failure && html`<p class="error" role="alert">${failure}</p>`}
        ${body}
      </div>
    </dialog>`;
}
