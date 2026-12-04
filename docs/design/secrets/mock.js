// Mockups of docs/design/secrets.md: Settings > Secrets with the client's own classes and components.
// ?screen=list|shown|copied|add|gate|replace|wire, &wide for the rail layout. Run by render.mjs.
import { html, Icon, render, useEffect, useRef } from "../../../crates/wsx-web/web/lib.js";
import { update } from "../../../crates/wsx-web/web/store.js";
import { Notices, toast } from "../../../crates/wsx-web/web/ui.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "list";
const wide = query.has("wide");

update({ site: { name: "wsx", capabilities: ["task_view", "secrets_read", "secrets_write"], panels: ["chat"] }, online: true });

// name, scope, the uses it is wired to
const SECRETS = [
  ["CLOUDFLARE_API_TOKEN", "wsx", "deploy"],
  ["CARGO_REGISTRY_TOKEN", "wsx", "release"],
  ["GITHUB_TOKEN", "All projects", "routine nightly"],
];
const SHOWN = "cf_9vQ2xL7mTz4RkP0aWnE3sYb8HcJd1UfG";
const shown = (name) => (screen === "shown" || screen === "copied") && name === "CLOUDFLARE_API_TOKEN";

const Secret = ([name, , uses]) => html`
  <div class="option option-row secret" key=${name} data-shown=${shown(name) ? "" : null}>
    <a class="option-text secret-open" href="#" aria-label=${`${name}, given to ${uses}`}><code class="secret-name">${name}</code>
      <span class="option-hint">${uses} · ${shown(name) ? "hides in 0:24" : html`<span aria-label="hidden">••••••••</span>`}</span></a>
    <span class="secret-acts">
      <button class="button button-sm" type="button">${shown(name) ? "Hide" : "Show"}</button>
      <button class="icon-button" type="button" title="Copy" aria-label=${`Copy ${name}`}><${Icon} name="copy" /></button>
    </span>
    ${shown(name) && html`<code class="secret-value" aria-label=${`${name} value`}>${SHOWN}</code>`}
  </div>`;

const Scope = ({ scope }) => html`
  <section aria-label=${scope}>
    <h2 class="label">${scope}</h2>
    <div class="options">${SECRETS.filter(([, of]) => of === scope).map(Secret)}</div>
  </section>`;

const Settings = () => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Settings</h1>
      <button class="icon-button" type="button" title="Add secret" aria-label="Add secret"><${Icon} name="plus" /></button></div>
    <nav class="subtabs segmented" aria-label="Settings sections">
      ${["General", "UI", "Usage", "Secrets"].map((label) => html`
        <a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === "Secrets" ? "page" : null}>${label}</a>`)}
    </nav>
    <div class="scroll settings">
      <${Scope} scope="wsx" /><${Scope} scope="All projects" />
      <section aria-label="Recent">
        <h2 class="label">Recent</h2>
        <ul class="secret-log muted">
          <li>13:52 · copied CLOUDFLARE_API_TOKEN · iPhone</li>
          <li>13:41 · wired CLOUDFLARE_API_TOKEN to deploy · iPhone</li>
          <li>13:40 · deploy got CLOUDFLARE_API_TOKEN</li>
        </ul>
      </section>
    </div>
  </div>`;

// The uses one project offers: each names the command that would get the value, so the owner
// sees what runs with it. A wired command that changed since it was wired is paused.
const USES = [
  ["Deploy", "scripts/deploy-web-live.sh", true],
  ["Release", "scripts/release.sh", false],
  ["Routine nightly", "scripts/nightly.sh --report", true, "changed since wired · paused"],
  ["Panel status", "scripts/status-panel.sh", false],
  ["My sessions", "agents started there get it too", false],
];
const Uses = ({ only }) => html`
  <div class="options secret-uses" role="group" aria-label="Given to">
    ${USES.slice(0, only).map(([label, command, on, paused]) => {
      const text = html`<span class="option-text">${label}<span class="option-hint">${label === "My sessions" ? command : html`<code>${command}</code>`}</span>
        ${paused && html`<span class="option-hint secret-paused">${paused}</span>`}</span>`;
      // ^ A paused use waits on Confirm in place of its switch.
      return paused
        ? html`<div class="option option-row" key=${label}>${text}<button class="button button-sm" type="button">Confirm</button></div>`
        : html`<label class="option option-row" key=${label}>${text}<input type="checkbox" role="switch" checked=${on} /></label>`;
    })}
  </div>`;

// A secret's own page: what gets it, then its value's actions.
const Wire = () => html`
  <div class="page">
    <header class="bar">
      <button class="icon-button" type="button" aria-label="Back to Secrets"><${Icon} name="back" /></button>
      <div class="bar-title"><span class="bar-label">CLOUDFLARE_API_TOKEN</span><span class="bar-model">wsx</span></div>
      <div class="bar-tools"><button class="button button-primary button-sm" type="button">Save</button></div>
    </header>
    <div class="scroll settings">
      <section aria-label="Given to"><h2 class="label">Given to</h2><${Uses} /></section>
      <section aria-label="Value">
        <h2 class="label">Value</h2>
        <div class="actions"><button class="button" type="button">Replace</button><button class="button button-danger" type="button">Remove</button></div>
      </section>
    </div>
  </div>`;

// A modal sheet on the native <dialog>, as confirmDialog draws it (ui.js).
const Dialog = ({ label, children }) => {
  const dialog = useRef();
  useEffect(() => { dialog.current.showModal(); document.activeElement.blur(); }, []);
  return html`<dialog class="sheet" ref=${dialog} aria-label=${label}>${children}</dialog>`;
};
const Buttons = ({ confirm }) => html`
  <div class="actions sheet-actions"><button class="button" type="button">Cancel</button><button class="button button-primary" type="button">${confirm}</button></div>`;

const Gate = () => html`
  <${Dialog} label="Show CLOUDFLARE_API_TOKEN">
    <h2 class="sheet-title">Show CLOUDFLARE_API_TOKEN</h2>
    <p class="muted">Confirm with this device's passkey.</p>
    <${Buttons} confirm="Use passkey" />
  <//>`;

const Add = () => html`
  <${Dialog} label="Add secret">
    <h2 class="sheet-title">Add secret</h2>
    <p class="muted secret-asked">wsx lead asked: deploy needs it.</p>
    <label class="field">Name<input class="input secret-name" value="GITHUB_TOKEN" autocapitalize="off" spellcheck="false" /></label>
    <label class="field">Value<input class="input" type="password" value="ghp_example_value_0000" autocomplete="off" /></label>
    <div class="field" role="group" aria-label="For">For
      <div class="segmented" role="radiogroup" aria-label="Scope">
        <label class="button button-quiet button-sm segment"><input type="radio" name="scope" checked />wsx</label>
        <label class="button button-quiet button-sm segment"><input type="radio" name="scope" />All projects</label>
      </div>
    </div>
    <${Uses} only=${2} />
    <${Buttons} confirm="Add" />
  <//>`;

const Replace = () => html`
  <${Dialog} label="Replace CLOUDFLARE_API_TOKEN">
    <h2 class="sheet-title">Replace CLOUDFLARE_API_TOKEN</h2>
    <label class="field">New value<input class="input" type="password" value="cf_new_value_example_0000" autocomplete="off" /></label>
    <p class="muted secret-asked">Deploy gets it at its next start.</p>
    <${Buttons} confirm="Replace" />
  <//>`;

const Rail = () => html`
  <aside class="rail">
    <div class="rail-head"><span class="rail-name">wsx</span>
      <nav class="rail-tabs segmented segmented-fill" aria-label="Screens">
        ${["Home", "Sessions", "Settings"].map((label) => html`<a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === "Settings" ? "page" : null}>${label}</a>`)}
      </nav></div>
    <div class="rail-body"><ul class="reservoir-list" aria-label="Home">
      ${[["wsx", "Deploy finished 13:40"], ["wsx-ui", "Quiet since 11:20"]].map(([name, words]) => html`
        <li class="need" key=${name}><div class="row-link list-row"><span class="row-main"><span class="row-title"><span class="row-label">${name}</span></span><span class="row-context">${words}</span></span></div></li>`)}
    </ul></div>
  </aside>`;

const SHEETS = { gate: Gate, add: Add, replace: Replace };
const App = () => {
  useEffect(() => {
    if (screen === "copied") toast("Copied CLOUDFLARE_API_TOKEN");
    window.mockReady = true;
  }, []);
  const Sheet = SHEETS[screen];
  const body = html`<${Notices} /><main class="screen" id="main">${screen === "wire" || screen === "replace" ? html`<${Wire} />` : html`<${Settings} />`}</main>${Sheet && html`<${Sheet} />`}`;
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body}</div></div>` : html`<div class="app">${body}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
