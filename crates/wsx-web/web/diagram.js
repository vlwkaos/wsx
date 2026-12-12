// Mermaid diagrams in agent messages (docs/web-client-chat.md "Diagrams").
// ^ The page's CSP has no 'unsafe-inline' and stays that way. Mermaid draws into the
// page to measure text, so while it draws, a `style` attribute it sets goes through
// the CSSOM, and its CSS is adopted as a constructed style sheet. The finished SVG is
// shown only as an image from a blob: URL: no script, link or request can come from it.
import { html, useEffect, useLayoutEffect, useRef, useState } from "./lib.js";
import { openViewer } from "./viewer.js";

// scripts/vendor-mermaid.sh checks this name against the version it writes.
const LIBRARY = "./mermaid-11.17.2.js";
const MAX_SOURCE_CHARS = 20_000;
const MAX_KEPT = 40;

/** @type {Promise<unknown> | null} */
let library = null;
/** @typedef {{ url?: string, width?: number, height?: number, failed?: boolean }} Drawn */
/** @type {Promise<Drawn>} */
let turn = Promise.resolve({});
let serial = 0;
// Drawn diagrams by scheme and source, so a timeline refresh does not draw again.
/** @type {Map<string, Promise<Drawn>>} */
const kept = new Map();

const token = (name) => getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim();
const currentScheme = () => document.documentElement.dataset.scheme === "light" ? "light" : "dark";

// The diagram's colors are the theme's roles. Mermaid derives the rest from them.
function theme() {
  const [bg, surface, raised, text, muted, faint, attention] = ["bg", "surface", "raised", "text", "muted", "faint", "attention"].map((role) => token(`color-${role}`));
  return {
    darkMode: currentScheme() === "dark", fontFamily: token("font-body"), fontSize: token("font-size-md"),
    background: bg, primaryColor: raised, primaryTextColor: text, primaryBorderColor: faint,
    secondaryColor: surface, secondaryTextColor: text, secondaryBorderColor: faint,
    tertiaryColor: surface, tertiaryTextColor: text, tertiaryBorderColor: faint,
    lineColor: muted, textColor: text, mainBkg: raised, nodeBorder: faint, clusterBkg: surface, clusterBorder: faint,
    edgeLabelBackground: bg, titleColor: text,
    actorBkg: raised, actorBorder: faint, actorTextColor: text, actorLineColor: faint, signalColor: muted, signalTextColor: text,
    labelBoxBkgColor: surface, labelBoxBorderColor: faint, labelTextColor: text, loopTextColor: text,
    noteBkgColor: surface, noteTextColor: text, noteBorderColor: attention, activationBkgColor: raised, activationBorderColor: faint,
  };
}

// One drawing at a time: Mermaid's configuration and the two hooks below are global.
/** @returns {Promise<Drawn>} */
async function draw(source) {
  library ??= import(LIBRARY);
  await library;
  const mermaid = globalThis.mermaid;
  mermaid.initialize({
    startOnLoad: false, securityLevel: "strict", suppressErrorRendering: true, htmlLabels: false,
    flowchart: { htmlLabels: false }, theme: "base", themeVariables: theme(),
  });
  const setAttribute = Element.prototype.setAttribute;
  /** @type {CSSStyleSheet | null} */
  let sheet = null;
  globalThis.__wsxDiagramStyle = (css) => {
    const made = new CSSStyleSheet();
    sheet = made;
    made.replaceSync(css);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, made];
  };
  Element.prototype.setAttribute = function (name, value) {
    if (name === "style" && (this instanceof HTMLElement || this instanceof SVGElement)) this.style.cssText = value;
    else setAttribute.call(this, name, value);
  };
  let svg;
  try {
    ({ svg } = await mermaid.render(`wsx-diagram-${++serial}`, source));
  } finally {
    Element.prototype.setAttribute = setAttribute;
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((other) => other !== sheet);
  }
  // The text is HTML-serialized SVG: make it a complete XML document with a real size.
  const box = /viewBox="[-\d.]+ [-\d.]+ ([\d.]+) ([\d.]+)"/.exec(svg);
  if (!box) throw new Error("no viewBox");
  const [width, height] = [Math.ceil(Number(box[1])), Math.ceil(Number(box[2]))];
  svg = svg.replace("<metadata>", "<style>").replace("</metadata>", "</style>").replaceAll("&nbsp;", "&#160;")
    .replace(/^<svg [^>]*>/, (tag) => tag.replace(/ (width|height|style|xmlns:xlink)="[^"]*"/g, "")
      .replace("<svg ", `<svg xmlns:xlink="http://www.w3.org/1999/xlink" width="${width}" height="${height}" `));
  const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  const image = new Image();
  image.src = url;
  try {
    await image.decode();
  } catch (error) {
    URL.revokeObjectURL(url);
    throw error;
  }
  return { url, width, height };
}

/** @returns {Promise<Drawn>} */
function drawn(source, scheme) {
  const key = `${scheme}\n${source}`;
  if (!kept.has(key)) {
    const result = source.length > MAX_SOURCE_CHARS ? Promise.resolve({ failed: true })
      : (turn = turn.then(() => draw(source)).catch(() => ({ failed: true })));
    kept.set(key, result);
    if (kept.size > MAX_KEPT) {
      for (const [oldest, gone] of kept) {
        kept.delete(oldest);
        gone.then((entry) => entry.url && URL.revokeObjectURL(entry.url));
        break;
      }
    }
  }
  return kept.get(key) ?? Promise.resolve({ failed: true });
}

// The device's scheme choice, followed while a diagram is on the screen.
function useScheme() {
  const [scheme, setScheme] = useState(currentScheme());
  useEffect(() => {
    const observer = new MutationObserver(() => setScheme(currentScheme()));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-scheme"] });
    return () => observer.disconnect();
  }, []);
  return scheme;
}

// Diagram text is drawn at the body size; shown smaller than this it is hard to read.
const MIN_TEXT_PX = 10;
// A left-to-right flowchart's header, which can be drawn top to bottom instead.
const SIDEWAYS = /^(\s*(?:flowchart|graph)\s+)(LR|RL)\b/m;

// `fallback` is the diagram's source as a code block, shown when it cannot be drawn.
export function Diagram({ source, fallback }) {
  const scheme = useScheme();
  /** @type {State<Drawn | null>} */
  const [diagram, setDiagram] = useState(null);
  /** @type {State<Drawn | null>} */
  const [turned, setTurned] = useState(null);
  useEffect(() => {
    let current = true;
    setDiagram(null);
    setTurned(null);
    drawn(source, scheme).then((result) => { if (current) setDiagram(result); });
    return () => { current = false; };
  }, [source, scheme]);
  // The whole diagram shows first: it is scaled down to the column, never up. Only when
  // that would make its text smaller than MIN_TEXT_PX does it stay larger and scroll
  // sideways in its own block, with a fade on the side that holds more. Before that, a
  // sideways flowchart is drawn top to bottom, and shown so when that fits (as Projp does).
  const frame = useRef();
  // Safari does not focus a tapped button, so the way back is kept here (viewer.js).
  const opener = useRef();
  /** @type {State<number | null>} */
  const [width, setWidth] = useState(null);
  const [more, setMore] = useState("");
  const readable = Math.min(1, MIN_TEXT_PX / parseFloat(token("font-size-md")));
  const narrow = (drawing) => width != null && drawing.width * readable > width;
  const sideways = diagram?.width && narrow(diagram) && SIDEWAYS.test(source);
  useEffect(() => {
    if (!sideways || turned) return undefined;
    let current = true;
    drawn(source.replace(SIDEWAYS, "$1TD"), scheme).then((result) => { if (current) setTurned(result); });
    return () => { current = false; };
  }, [sideways, turned, source, scheme]);
  const upright = sideways && turned?.width && !narrow(turned);
  const shown = upright ? turned : diagram;
  const scale = width == null || !shown?.width ? null : Math.min(1, Math.max(width / shown.width, readable));
  const edges = () => {
    const node = frame.current;
    if (!node) return;
    setMore([node.scrollLeft > 1 && "start", node.scrollLeft + node.clientWidth < node.scrollWidth - 1 && "end"].filter(Boolean).join(" "));
  };
  useLayoutEffect(() => {
    if (!frame.current || !diagram?.width) return undefined;
    const fit = () => setWidth(frame.current.clientWidth);
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(frame.current);
    return () => observer.disconnect();
  }, [diagram]);
  useLayoutEffect(edges, [scale]);
  if (!diagram) return html`<p class="note" role="status">Drawing the diagram…</p>`;
  if (diagram.failed || !shown?.url) return html`<div class="diagram-failed">${fallback}<p class="note">Diagram could not be drawn</p></div>`;
  return html`
    <div class="diagram">
      <div class="diagram-scroll" ref=${frame} data-more=${more || null} onScroll=${edges}>
        <button class="diagram-open" type="button" ref=${opener} aria-label="Open the diagram full screen" onClick=${() => openViewer([{ src: shown.url, alt: "Diagram", width: shown.width, height: shown.height }], 0, opener.current, { dark: false })}>
          <img src=${shown.url} alt="Diagram"
            width=${Math.round((shown.width ?? 0) * (scale ?? 1))} height=${Math.round((shown.height ?? 0) * (scale ?? 1))} />
        </button>
      </div>
      ${upright && html`<p class="note">Drawn top to bottom to fit this screen</p>`}
    </div>`;
}
