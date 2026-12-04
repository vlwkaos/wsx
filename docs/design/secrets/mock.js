// Mockups of docs/design/secrets.md: Settings > Secrets as one page, with the client's own classes and components.
// ?screen=list|shown|copied|gate|paste|open, &wide for the rail layout. Run by render.mjs.
import { html, Icon, render, useEffect } from "../../../crates/wsx-web/web/lib.js";
import { update } from "../../../crates/wsx-web/web/store.js";
import { confirmDialog, Notices, toast } from "../../../crates/wsx-web/web/ui.js";

const query = new URLSearchParams(location.search);
const screen = query.get("screen") ?? "list";
const wide = query.has("wide");

update({ site: { name: "wsx", capabilities: ["task_view", "secrets_read", "secrets_write"], panels: ["chat"] }, online: true });

const MASK = "••••••••";
// name, scope, the uses it is wired to
const SECRETS = [
  ["CLOUDFLARE_API_TOKEN", "wsx", "deploy"],
  ["CARGO_REGISTRY_TOKEN", "wsx", "release"],
  ["GITHUB_TOKEN", "All projects", "routine nightly"],
];
const SHOWN = "cf_9vQ2xL7mTz4RkP0aWnE3sYb8HcJd1UfG";
const shown = (name) => (screen === "shown" || screen === "copied") && name === "CLOUDFLARE_API_TOKEN";
const opened = (name) => screen === "open" && name === "CLOUDFLARE_API_TOKEN";

// The uses one project offers, each with the command that would get the value. A wired command
// that changed since it was wired is paused.
const USES = [
  ["Deploy", "scripts/deploy-web-live.sh", true],
  ["Release", "scripts/release.sh", false],
  ["Routine nightly", "scripts/nightly.sh --report", true, "changed since wired · paused"],
  ["Panel status", "scripts/status-panel.sh", false],
  ["My sessions", "agents started there get it too", false],
];

const ScopeToggle = ({ name, on }) => html`
  <div class="segmented" role="radiogroup" aria-label=${`${name} scope`}>
    ${["wsx", "All projects"].map((label) => html`
      <label class="button button-quiet button-sm segment" key=${label}><input type="radio" name=${`${name}-scope`} checked=${label === on} />${label}</label>`)}
  </div>`;

// An opened row: scope, what gets it (with each command), a masked field that replaces the value, Remove.
const Opened = ({ name }) => html`
  <div class="secret-body">
    <${ScopeToggle} name=${name} on="wsx" />
    <div class="options secret-uses" role="group" aria-label=${`${name} given to`}>
      ${USES.map(([label, command, on, paused]) => {
        const text = html`<span class="option-text">${label}<span class="option-hint">${label === "My sessions" ? command : html`<code>${command}</code>`}</span>
          ${paused && html`<span class="option-hint secret-paused">${paused}</span>`}</span>`;
        // ^ A paused use waits on Confirm in place of its switch.
        return paused
          ? html`<div class="option option-row" key=${label}>${text}<button class="button button-sm" type="button">Confirm</button></div>`
          : html`<label class="option option-row" key=${label}>${text}<input type="checkbox" role="switch" checked=${on} /></label>`;
      })}
    </div>
    <label class="field">New value<input class="input" type="password" value="cf_new_value_example_0000" autocomplete="off" aria-describedby="replaces" />
      <span class="field-note" id="replaces">Replaces the value on Save.</span></label>
    <div class="actions secret-remove"><button class="button button-danger" type="button">Remove</button></div>
  </div>`;

const Secret = ([name, , uses]) => html`
  <div class="option option-row secret" key=${name} data-open=${opened(name) ? "" : null}>
    <button class="option-text secret-open" type="button" aria-expanded=${opened(name)}><code class="secret-name">${name}</code>
      <span class="option-hint">${uses} · ${shown(name) ? "hides in 0:24" : html`<span aria-label="hidden">${MASK}</span>`}${opened(name) ? " · new value" : ""}</span></button>
    <span class="secret-acts">
      <button class="button button-sm" type="button">${shown(name) ? "Hide" : "Show"}</button>
      <button class="icon-button" type="button" title="Copy" aria-label=${`Copy ${name}`}><${Icon} name="copy" /></button>
    </span>
    ${shown(name) && html`<code class="secret-value" aria-label=${`${name} value`}>${SHOWN}</code>`}
    ${opened(name) && html`<${Opened} name=${name} />`}
  </div>`;

// A parsed line waiting for Save: its name, the value masked, scope and uses as toggles.
const PENDING = [
  ["GITHUB_TOKEN", "replaces · asked by wsx lead", "All projects", ["Deploy"]],
  ["SENTRY_DSN", "new", "wsx", []],
  ["STRIPE_SECRET_KEY", "new", "wsx", []],
];
const Pending = ([name, note, scope, on]) => html`
  <div class="option option-row secret" key=${name} data-pending="">
    <span class="option-text"><code class="secret-name">${name}</code><span class="option-hint">${note} · <span aria-label="hidden">${MASK}</span></span></span>
    <button class="icon-button" type="button" title="Drop" aria-label=${`Drop ${name}`}><${Icon} name="fail" /></button>
    <div class="secret-body">
      <${ScopeToggle} name=${name} on=${scope} />
      <div class="secret-chips" role="group" aria-label=${`${name} given to`}>
        ${USES.map(([label, command]) => html`
          <button class="button button-quiet button-sm" type="button" key=${label} title=${command} aria-pressed=${on.includes(label)}>${label}</button>`)}
      </div>
    </div>
  </div>`;

const Scope = ({ scope }) => html`
  <section aria-label=${scope}>
    <h2 class="label">${scope}</h2>
    <div class="options">${SECRETS.filter(([, of]) => of === scope).map(Secret)}</div>
  </section>`;

const pending = screen === "paste" ? PENDING.length : screen === "open" ? 1 : 0;
const Settings = () => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Settings</h1>
      ${pending > 0 && html`<button class="button button-primary button-sm" type="button">Save ${pending}</button>`}</div>
    <nav class="subtabs segmented" aria-label="Settings sections">
      ${["General", "UI", "Usage", "Secrets"].map((label) => html`
        <a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === "Secrets" ? "page" : null}>${label}</a>`)}
    </nav>
    <div class="scroll settings">
      <section aria-label="Add">
        <label class="field secret-add">
          <textarea class="input secret-input" rows="2" autocomplete="off" autocapitalize="off" spellcheck="false"
            placeholder="NAME=value, or paste a .env"></textarea>
          ${screen === "paste" && html`<span class="field-note" data-tone="danger">Line 4 skipped: not NAME=value</span>`}
        </label>
        ${screen === "paste" && html`<h2 class="label">To save</h2><div class="options">${PENDING.map(Pending)}</div>`}
      </section>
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

const App = () => {
  useEffect(() => {
    if (screen === "copied") toast("Copied CLOUDFLARE_API_TOKEN");
    // ^ The gate is the client's own confirmation dialog.
    if (screen === "gate") confirmDialog({ title: "Show CLOUDFLARE_API_TOKEN", text: "Confirm with this device's passkey.", confirm: "Use passkey" }).then(() => {});
    window.mockReady = true;
  }, []);
  const body = html`<${Notices} /><main class="screen" id="main"><${Settings} /></main>`;
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body}</div></div>` : html`<div class="app">${body}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
