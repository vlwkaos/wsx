// Mockups of docs/design/secrets.md: Settings > Secrets as one page of env-like lists (Global, then
// each project), with the client's own classes and components.
// ?screen=list|shown|paste|gate|save, &wide for the rail layout. Run by render.mjs.
import { html, Icon, render, useEffect } from "../../../crates/wsx-web/web/lib.js";
import { update } from "../../../crates/wsx-web/web/store.js";
import { confirmDialog, Notices } from "../../../crates/wsx-web/web/ui.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "list";
const wide = query.has("wide");

update({ site: { name: "wsx", capabilities: ["task_view", "secrets_read", "secrets_write"], panels: ["chat"] }, online: true });

const MASK = "••••••••";
// A list: its label, its names, and (a project) whether new owner sessions get its values.
const LISTS = [
  ["Global", ["GITHUB_TOKEN", "NPM_TOKEN"]],
  ["wsx", ["CLOUDFLARE_API_TOKEN", "CARGO_REGISTRY_TOKEN"], false],
  ["wsx-ui", ["SENTRY_DSN"], false],
  ["blog", ["NETLIFY_AUTH_TOKEN"], true],
];
const SHOWN = "cf_9vQ2xL7mTz4RkP0aWnE3sYb8HcJd1UfG";
const shown = (name) => screen === "shown" && name === "CLOUDFLARE_API_TOKEN";
const pasting = (list) => (screen === "paste" || screen === "save") && list === "wsx";

// Parsed lines waiting for Save in the wsx list: the name and what Save does with it.
const PENDING = [
  ["GITHUB_TOKEN", "overrides Global"],
  ["CARGO_REGISTRY_TOKEN", "replaces"],
  ["STRIPE_SECRET_KEY", "new"],
];

// A stored secret: its name on one line, then the masked value and its actions.
const Row = (name) => html`
  <div class="option option-row secret" key=${name}>
    <code class="secret-name secret-line">${name}</code>
    <span class="option-hint">${shown(name) ? "hides in 0:24" : html`<span aria-label="hidden">${MASK}</span>`}</span>
    <span class="secret-acts">
      <button class="button button-sm" type="button">${shown(name) ? "Hide" : "Show"}</button>
      <button class="icon-button" type="button" title="Copy" aria-label=${`Copy ${name}`}><${Icon} name="copy" /></button>
      <button class="icon-button" type="button" title="Replace" aria-label=${`Replace ${name}`}><${Icon} name="retry" /></button>
      <button class="icon-button" type="button" title="Remove" aria-label=${`Remove ${name}`}><${Icon} name="fail" /></button>
    </span>
    ${shown(name) && html`<code class="secret-value" aria-label=${`${name} value`}>${SHOWN}</code>`}
  </div>`;

const Pending = ([name, note]) => html`
  <div class="option option-row secret" key=${name} data-pending="">
    <span class="option-text"><code class="secret-name">${name}</code>
      <span class="option-hint">${note} · <span aria-label="hidden">${MASK}</span></span></span>
    <button class="icon-button" type="button" title="Drop" aria-label=${`Drop ${name}`}><${Icon} name="fail" /></button>
  </div>`;

// The masked NAME=value field at the top of the list it adds to, and what it parsed.
const Field = () => html`
  <label class="field secret-add">
    <textarea class="input secret-input" rows="2" aria-label="NAME=value lines for wsx" autocomplete="off" autocorrect="off"
      autocapitalize="off" spellcheck="false" placeholder="NAME=value, or paste a .env"></textarea>
    <span class="field-note" data-tone="danger">Line 4 skipped: not NAME=value</span>
  </label>
  <div class="options">${PENDING.map(Pending)}</div>
  <div class="actions"><button class="button" type="button">Cancel</button>
    <button class="button button-primary" type="button">Save ${PENDING.length}</button></div>`;

const List = ([label, names, sessions]) => html`
  <section aria-label=${label} key=${label}>
    <div class="secret-head"><h2 class="label">${label === "Global" ? "Global · every project" : label}</h2>
      <button class="button button-quiet button-sm" type="button" aria-label=${`Add to ${label}`}><${Icon} name="plus" />Add</button></div>
    ${pasting(label) && html`<${Field} />`}
    <div class="options">
      ${names.map(Row)}
      ${sessions !== undefined && html`<label class="option option-row"><span class="option-text">My new sessions get these</span>
        <input type="checkbox" role="switch" checked=${sessions} /></label>`}
    </div>
  </section>`;

const Settings = () => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Settings</h1></div>
    <nav class="subtabs segmented" aria-label="Settings sections">
      ${["General", "UI", "Usage", "Secrets"].map((label) => html`
        <a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === "Secrets" ? "page" : null}>${label}</a>`)}
    </nav>
    <div class="scroll settings">
      ${LISTS.map(List)}
      <section aria-label="Add to a project">
        <label class="field secret-add">Add to a project
          <select class="input"><option>Choose a project</option><option>notes</option><option>infra</option></select></label>
      </section>
      <section aria-label="Recent">
        <h2 class="label">Recent</h2>
        <ul class="secret-log muted">
          <li>13:52 · copied CLOUDFLARE_API_TOKEN (wsx) · iPhone</li>
          <li>13:41 · set NETLIFY_AUTH_TOKEN (blog) · iPhone</li>
          <li>13:40 · removed OLD_DEPLOY_KEY (wsx) · cli</li>
        </ul>
      </section>
    </div>
  </div>`;

const Rail = () => html`
  <aside class="rail">
    <div class="rail-head"><span class="rail-name">wsx</span>
      <nav class="rail-tabs segmented segmented-fill" aria-label="Screens">
        ${["Home", "Sessions", "Settings"].map((label) => html`<a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === "Settings" ? "page" : null}>${label}</a>`)}
      </nav></div>
    <div class="rail-body"><ul class="reservoir-list" aria-label="Home">
      ${[["wsx", "Deploy finished 13:40"], ["wsx-ui", "Quiet since 11:20"], ["blog", "Routine nightly ran 06:00"]].map(([name, words]) => html`
        <li class="need" key=${name}><div class="row-link list-row"><span class="row-main"><span class="row-title"><span class="row-label">${name}</span></span><span class="row-context">${words}</span></span></div></li>`)}
    </ul></div>
  </aside>`;

const App = () => {
  useEffect(() => {
    // ^ Both gates are the client's own confirmation dialog, then the device's passkey, over the wsx list.
    if (screen === "gate" || screen === "save") document.querySelector('[aria-label="wsx"]').scrollIntoView();
    if (screen === "gate") confirmDialog({ title: "Show CLOUDFLARE_API_TOKEN", text: "wsx · Confirm with this device's passkey.", confirm: "Use passkey" }).then(() => {});
    if (screen === "save") {
      confirmDialog({
        title: "Save 3 to wsx",
        text: "New: STRIPE_SECRET_KEY. Replaced: CARGO_REGISTRY_TOKEN. Overrides Global: GITHUB_TOKEN. Confirm with this device's passkey.",
        confirm: "Use passkey",
      }).then(() => {});
    }
    window.mockReady = true;
  }, []);
  const body = html`<${Notices} /><main class="screen" id="main"><${Settings} /></main>`;
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body}</div></div>` : html`<div class="app">${body}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
