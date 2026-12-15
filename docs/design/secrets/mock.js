// Mockups of docs/design/secrets.md: Settings > Secrets as one page of env-like lists (Global, then
// each project), with the client's own classes and components.
// ?screen=list|shown|paste|gate|save, &wide for the rail layout. Run by render.mjs.
// docs/design/secrets-access reuses this page: ?screen=approve|grants|scan|values|remove (below).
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
// docs/design/secrets-access: each row carries a lock that makes its name ask first.
const askMode = screen === "values" || screen === "remove";
const SENSITIVE = new Set(["CLOUDFLARE_API_TOKEN", "CARGO_REGISTRY_TOKEN", "NPM_TOKEN"]);
const asks = (name) => askMode && SENSITIVE.has(name);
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
    <span class="option-hint">${shown(name) ? "hides in 0:24" : asks(name) ? "asks first" : html`<span aria-label="hidden">${MASK}</span>`}</span>
    <span class="secret-acts">
      <button class="button button-sm" type="button">${shown(name) ? "Hide" : "Show"}</button>
      <button class="icon-button" type="button" title="Copy" aria-label=${`Copy ${name}`}><${Icon} name="copy" /></button>
      ${askMode && html`<button class="icon-button" type="button" title="Ask first" aria-label=${`Ask first for ${name}`} aria-pressed=${asks(name)}><${Icon} name="lock" /></button>`}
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


// docs/design/secrets-access: a command asks for secrets (approve), the grants and running commands
// (grants), and the .env files found in projects (scan). The same Settings shell and classes.
const Tabs = (current) => html`
  <nav class="subtabs segmented" aria-label="Secrets sections">
    ${["Values", "Access", "Files"].map((label) => html`
      <a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === current ? "page" : null}>${label}</a>`)}
  </nav>`;

const Approve = () => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Approve</h1></div>
    <div class="scroll settings">
      <section aria-label="Request">
        <h2 class="label">pnpm dev wants 2 secrets</h2>
        <div class="options">
          <div class="option option-row"><span class="option-text">Command</span><code class="secret-name">pnpm dev</code></div>
          <div class="option option-row"><span class="option-text">Folder</span><code class="secret-name">pyt · web/pyt</code></div>
          <div class="option option-row"><span class="option-text">Asked from</span><span class="option-hint">Terminal on this Mac</span></div>
          <div class="option option-row"><span class="option-text">History</span><span class="option-hint">package.json changed since Mon</span></div>
        </div>
      </section>
      <section aria-label="Names">
        <h2 class="label">Needs your approval</h2>
        <div class="options">
          ${["STRIPE_SECRET_KEY", "SUPABASE_SERVICE_KEY"].map((name) => html`
            <label class="option option-row" key=${name}><code class="secret-name">${name}</code>
              <input type="checkbox" role="switch" checked=${true} aria-label=${`Allow ${name}`} /></label>`)}
        </div>
        <ul class="secret-log muted"><li>Also given without asking: DATABASE_URL, NEXT_PUBLIC_API</li></ul>
      </section>
      <section aria-label="For how long">
        <h2 class="label">For how long</h2>
        <nav class="segmented segmented-fill" aria-label="Lifetime">
          <a class="button button-sm" href="#" aria-current="true">12 hours</a>
          <a class="button button-quiet button-sm" href="#">30 days</a>
        </nav>
        <ul class="secret-log muted"><li>Ends sooner if the command's file or program changes.</li></ul>
      </section>
      <div class="actions"><button class="button" type="button">Deny</button>
        <button class="button button-primary" type="button">Allow with passkey</button></div>
    </div>
  </div>`;

const Grant = ([command, where, names, left]) => html`
  <div class="option option-row" key=${command + where}>
    <span class="option-text"><code class="secret-name">${command}</code>
      <span class="option-hint">${where} · ${names}</span><span class="option-hint">${left}</span></span>
    <button class="button button-sm button-danger" type="button" aria-label=${`Revoke ${command}`}>Revoke</button>
  </div>`;

const Access = () => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Settings</h1></div>
    <nav class="subtabs segmented" aria-label="Settings sections">
      ${["General", "UI", "Usage", "Secrets"].map((label) => html`
        <a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === "Secrets" ? "page" : null}>${label}</a>`)}
    </nav>
    <div class="scroll settings">
      ${Tabs("Access")}
      <section aria-label="Running now">
        <h2 class="label">Running now</h2>
        <div class="options">
          <div class="option option-row"><span class="option-text"><code class="secret-name">pnpm dev</code>
            <span class="option-hint">pyt · 2 secrets · since 09:12</span></span>
            <button class="button button-sm button-danger" type="button">Stop</button></div>
        </div>
      </section>
      <section aria-label="Allowed">
        <h2 class="label">Allowed</h2>
        <div class="options">
          ${[["pnpm dev", "pyt", "STRIPE_SECRET_KEY, SUPABASE_SERVICE_KEY", "11 h left"],
             ["wrangler deploy", "wsx", "CLOUDFLARE_API_TOKEN", "until Jan 14"],
             ["python sync.py", "blog", "NETLIFY_AUTH_TOKEN", "3 h left · changed file, asks again"]].map(Grant)}
        </div>
      </section>
      <section aria-label="Recent">
        <h2 class="label">Recent</h2>
        <ul class="secret-log muted">
          <li>09:12 · allowed pnpm dev, 2 names (pyt) · iPhone</li>
          <li>09:12 · refused cat .env (pyt), sandboxed</li>
          <li>Mon 17:40 · revoked node sync.js (blog) · iPhone</li>
        </ul>
      </section>
    </div>
  </div>`;

const Found = ([project, file, names, note]) => html`
  <div class="option option-row" key=${project + file}>
    <span class="option-text"><code class="secret-name">${project} / ${file}</code>
      <span class="option-hint">${names}</span><span class="option-hint">${note}</span></span>
    <button class="button button-sm" type="button" aria-label=${`Import ${project} ${file}`}>${note === "names only, no values stored" ? "Ignore" : "Import"}</button>
  </div>`;

const Files = () => html`
  <div class="page">
    <div class="home-top"><h1 class="title">Settings</h1></div>
    <nav class="subtabs segmented" aria-label="Settings sections">
      ${["General", "UI", "Usage", "Secrets"].map((label) => html`
        <a class="button button-quiet button-sm" key=${label} href="#" aria-current=${label === "Secrets" ? "page" : null}>${label}</a>`)}
    </nav>
    <div class="scroll settings">
      ${Tabs("Files")}
      <section aria-label="Env files in projects">
        <h2 class="label">Env files in projects</h2>
        <div class="options">
          ${[["pyt", ".env", "6 names: DATABASE_URL, STRIPE_SECRET_KEY, +4", "last changed 3 days ago"],
             ["kakaotechcurriculum", ".env", "4 names: OPENAI_API_KEY, +3", "last changed 40 days ago"],
             ["pizzahouse", "matrix-channel/.env", "3 names: MATRIX_TOKEN, +2", "last changed 12 days ago"],
             ["polyedger", ".env.example", "5 names: RPC_URL, +4", "names only, no values stored"]].map(Found)}
        </div>
        <ul class="secret-log muted"><li>Import saves with one passkey check. Then <code>wsx secret retire</code> deletes the file once its values are in the store.</li></ul>
      </section>
    </div>
  </div>`;

const SCREENS = { approve: Approve, grants: Access, scan: Files };

const App = () => {
  useEffect(() => {
    // ^ Both gates are the client's own confirmation dialog, then the device's passkey, over the wsx list.
    if (screen === "gate" || screen === "save") document.querySelector('[aria-label="wsx"]').scrollIntoView();
    if (screen === "remove") {
      document.querySelector('[aria-label="wsx"]').scrollIntoView();
      confirmDialog({
        title: "Remove CLOUDFLARE_API_TOKEN",
        text: "wsx · 1 grant ends with it. Use your passkey.",
        confirm: "Remove",
        danger: true,
      }).then(() => {});
    }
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
  const body = html`<${Notices} /><main class="screen" id="main"><${SCREENS[screen] ?? Settings} /></main>`;
  return wide ? html`<div class="app" data-wide><${Rail} /><div class="stage">${body}</div></div>` : html`<div class="app">${body}</div>`;
};
render(html`<${App} />`, document.getElementById("app"));
