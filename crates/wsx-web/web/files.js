// Files: browse one granted project; edit text when the site allows it.
import { api, messageOf, resolve } from "./api.js";
import { settle, unshown } from "./file-read.js";
import { bytes, html, Loading, useEffect, useState } from "./lib.js";
import { FileText, isMarkdown } from "./reader.js";
import { can, useStore } from "./store.js";
import { Back, toast } from "./ui.js";
import { AudioTile } from "./viewer.js";

function Editor({ project, path, text, onSaved }) {
  const [original, setOriginal] = useState(text);
  const [value, setValue] = useState(text);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  if (!can("files_write")) return html`<pre class="code" tabindex="0">${text}</pre>`;
  const save = async () => {
    setBusy(true);
    try {
      await api("api/file", { method: "PUT", json: { project, path, original, content: value } });
      setOriginal(value);
      onSaved?.(value);
      setError("");
      toast(`Saved ${path}.`);
    } catch (failure) {
      // The edited text stays in the editor so nothing typed is lost.
      setError(messageOf(failure));
    }
    setBusy(false);
  };
  return html`
    <textarea class="code" aria-label=${path} spellcheck=${false} value=${value} onInput=${(event) => setValue(event.target.value)}></textarea>
    <div class="actions">
      <button class="button button-primary" type="button" disabled=${busy} onClick=${save}>Save</button>
      ${error && html`<span class="error" role="alert">${error}</span>`}
    </div>`;
}

// A file the page does not show as text (not text, or too long): its size and the way to keep it. "Save to
// Files" is a download (`file/raw`, by byte ranges, `Content-Disposition: attachment`); a picture, video or
// sound also opens or plays from the same address.
function FileCard({ project, path, size, kind, tooLong }) {
  const raw = resolve(`api/file/raw?project=${project}&path=${encodeURIComponent(path)}`);
  const name = path.split("/").pop();
  return html`
    <div class="file-card">
      ${kind !== "audio" && html`<p class="file-facts">${kind ? `${bytes(size)} · ${kind} file` : unshown({ size, too_long: tooLong }, bytes)}</p>`}
      ${kind === "audio" && html`<${AudioTile} src=${raw} name=${name} size=${size} />`}
      <div class="file-actions">
        <a class="button button-primary" href=${`${raw}&download=1`} download=${name}>Save to Files</a>
        ${kind && kind !== "audio" && html`<a class="button" href=${raw} target="_blank" rel="noopener">Open</a>`}
      </div>
    </div>`;
}

const isPage = (path) => /\.html?$/i.test(path);

// A file opens to read: markdown rendered, an HTML file as a page, any other text as colored
// code (reader.js `FileText`). Source (Edit for code) shows the text and the editor, which stays
// mounted so a draft survives the switch (docs/web-client.md "Files"). An HTML page is in a
// frame with no script and an opaque origin, so it never reaches the site or its API.
function FileView({ project, path, text, pageToken, sourceError, source }) {
  const [saved, setSaved] = useState(text);
  const name = path.split("/").pop();
  return html`
    ${!source && (pageToken
      ? html`<iframe class="file-page" src=${`view/${pageToken}/${encodeURIComponent(name)}`} title=${name}
          sandbox="allow-popups allow-popups-to-escape-sandbox" referrerpolicy="no-referrer"></iframe>`
      : html`<div class="file-markdown"><${FileText} name=${name} text=${saved} /></div>`)}
    <div class="file-source" hidden=${!source}>${sourceError ? html`<p class="error" role="alert">${sourceError}</p>`
      : html`<${Editor} project=${project} path=${path} text=${text} onSaved=${setSaved} />`}</div>`;
}

// The route of `path` in a project's files: a folder's ends in `/` (store.js `parseRoute`).
const filesHash = (project, path, folder) => path
  ? `#/p/${project}/files/${path.split("/").map(encodeURIComponent).join("/")}${folder ? "/" : ""}`
  : `#/p/${project}/files`;

// ^ Each folder and file is its own route and App keys this screen by it, so the system's back
// goes back one of them, as Back does.
export function Files({ project, file: linked = "" }) {
  const store = useStore();
  const file = linked !== "" && !linked.endsWith("/");
  const path = linked.replace(/\/$/, "");
  /** @type {State<(Partial<import("../web-types/replies").FileList> & { file?: boolean, pageToken?: string | null, error?: string, text?: string, binary?: boolean, too_long?: boolean, size?: number, kind?: import("../web-types/replies").Kind | null, sourceError?: string }) | null>} */
  const [view, setView] = useState(null);
  const [rendered, setRendered] = useState(true);
  const name = store.projects.find((candidate) => candidate.id === project)?.name ?? "Project";

  const read = async () => {
    try {
      const query = { project, path };
      const content = api(file ? "api/file" : "api/files", { query });
      // ^ A page over the 1 MiB text limit still shows; only its Source says why it cannot.
      const asPage = file && isPage(path);
      const [data, token] = await Promise.all([
        asPage ? content.catch((failure) => ({ sourceError: messageOf(failure) })) : content,
        asPage ? api("api/file/page", { query }).then((answer) => answer.token) : null,
      ]);
      setView(settle(file, data, token, bytes));
    } catch (failure) {
      setView({ error: messageOf(failure) });
    }
  };
  useEffect(() => { read(); }, []);

  const parts = path ? path.split("/") : [];
  let body = html`<${Loading} />`;
  // ^ Code has no rendered form: its toggle exists only where the editor does.
  const prose = isMarkdown(path) || Boolean(view?.pageToken);
  const rendering = Boolean(view?.file && !view.binary && (prose || can("files_write")));
  if (view?.error) body = html`<p class="error" role="alert">${view.error}</p>`;
  else if (view?.file) {
    body = view.binary ? html`<${FileCard} project=${project} path=${path} size=${view.size} kind=${view.kind} tooLong=${view.too_long} />`
      : html`<${FileView} key=${path} project=${project} path=${path} text=${view.text} pageToken=${view.pageToken} sourceError=${view.sourceError} source=${rendering && !rendered} />`;
  } else if (view) {
    body = html`
      ${view.entries?.length ? html`
        <ul class="rows">
          ${(view.entries ?? []).map((entry) => {
            const target = path ? `${path}/${entry.name}` : entry.name;
            return html`
              <li class="row" key=${entry.name}>
                <a class="row-link" href=${filesHash(project, target, entry.directory)}>
                  <span class="row-main"><span class="row-label path">${entry.directory ? `${entry.name}/` : entry.name}</span></span>
                </a>
              </li>`;
          })}
        </ul>` : html`<p class="empty">This folder is empty.</p>`}
      ${view.truncated && html`<p class="note">Only the first 512 entries are shown.</p>`}`;
  }
  return html`
    <div class="page files">
      <header class="bar">
        <${Back} fallback=${`#/p/${project}`} />
        <nav class="crumbs" aria-label="Folder path">
          <a class="link-action" href=${filesHash(project, "")}>${name}</a>
          ${parts.map((part, index) => {
            const last = index === parts.length - 1;
            return html`<span class="crumb-mark" aria-hidden="true">/</span>
              ${last && view?.file ? html`<strong class="path">${part}</strong>`
                : html`<a class="link-action path" href=${filesHash(project, parts.slice(0, index + 1).join("/"), true)}>${part}</a>`}`;
          })}
        </nav>
        ${rendering && html`<button class="link-action" type="button" onClick=${() => setRendered(!rendered)}>${prose ? (rendered ? "Source" : "Rendered") : (rendered ? "Edit" : "Read")}</button>`}
      </header>
      <div class="scroll file-body">${body}</div>
    </div>`;
}
