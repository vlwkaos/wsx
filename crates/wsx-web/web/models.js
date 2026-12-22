// The owner's favorite models (docs/web-client-tasks.md "Models"): Settings > Models edits them and
// the harness sign-ins, and every model picker of the Front and its chats lists them in order.
// Favorites are the global `[[agents]]` entries; `PUT api/models/favorites` saves the whole list.
import { api, ApiError, messageOf } from "./api.js";
import { html, Icon, useEffect, useRef, useState } from "./lib.js";
import { can, state } from "./store.js";
import { confirmDialog, useOverlay } from "./ui.js";

/** @typedef {import("../web-types/replies").ModelsReply} ModelsReply */
/** @typedef {import("../web-types/replies").FavoriteModel} FavoriteModel */
/** @typedef {{ key: string, label: string, adapter: string, model: string, effort: string, level: number | null, tags: string[], hint: string, signed_in: boolean | null }} ModelPick */

export const DEFAULT_TAGS = [["plan", "Smart, for planning and Front"], ["work", "Worker level"], ["fast", "Quick answers"], ["local", "Runs on this Mac"]];

// The jobs of a workstream project (`[roles]`, docs/design/unified-workstreams.md "Roles"): the
// first three are the path a request takes, the last two help along it. `none` is what the job
// does when no favorite is set.
const ROLES = [
  { role: "front", name: "Front", job: "Talks with you and routes work", none: "Each project's own", step: 1 },
  { role: "planner", name: "Planner", job: "Reads the code and the project's memory, then writes the plan", none: "Off: the worker plans", step: 2 },
  { role: "worker", name: "Worker", job: "Builds, checks and proposes", none: "Same as the Front", step: 3 },
  { role: "advisor", name: "Advisor", job: "Answers a stuck worker, at most 3 times a batch", none: "Off" },
  { role: "stand_in", name: "Stand-in", job: "Answers you while a model waits on its limit", none: "Off: messages wait" },
];

// A favorite's level as five bars, the owner's own rating (never a benchmark score).
const Level = ({ level }) => level ? html`
  <span class="level-bars" role="img" aria-label=${`Level ${level} of 5`} title=${`Level ${level}`}>
    ${[1, 2, 3, 4, 5].map((at) => html`<span key=${at} data-on=${at <= level ? "" : null}></span>`)}
  </span>` : null;

// The sheet that picks one role's favorite: the job's own default first, then the favorites.
function RolePicker({ spec, current, favorites, onPick, onClose }) {
  const dialog = useRef();
  const { close, cancel } = useOverlay(dialog, onClose);
  const pick = async (name) => { await close(); onPick(name); };
  return html`
    <dialog class="sheet" ref=${dialog} aria-labelledby="role-title" onCancel=${cancel} onClose=${close}>
      <div class="dialog-form">
        <h2 class="sheet-title" id="role-title">${spec.name}</h2>
        <p class="note">${spec.job}</p>
        <div class="model-list" role="group" aria-label=${`${spec.name} model`}>
          <button class="model-option" type="button" aria-pressed=${!current} onClick=${() => pick(null)}>
            <span class="model-option-top"><span>${spec.none}</span></span>
          </button>
          ${favorites.map((favorite) => html`
            <button key=${favorite.name} class="model-option" type="button" aria-pressed=${current === favorite.name}
              data-signed-out=${favorite.signed_in === false ? "" : null} onClick=${() => pick(favorite.name)}>
              <span class="model-option-top"><span>${favorite.name}</span><${Level} level=${favorite.level} /><span class="muted">${favorite.hint}</span></span>
              <span class="model-option-model">${favorite.adapter}/${favorite.model}${favorite.effort ? ` · ${favorite.effort}` : ""}</span>
            </button>`)}
        </div>
        <div class="actions sheet-actions"><button class="button" type="button" onClick=${() => close()}>Close</button></div>
      </div>
    </dialog>`;
}

// Settings > Models' first section: which favorite does each job. The path a request takes reads
// top to bottom (Front, Planner, Worker); the helpers sit under it.
function Roles({ models, act, onSaved }) {
  const [picking, setPicking] = useState(/** @type {any} */ (null));
  const [error, setError] = useState("");
  const roles = models.roles ?? {};
  const byName = new Map(models.favorites.map((favorite) => [favorite.name, favorite]));
  const save = async (role, name) => {
    setError("");
    try {
      onSaved(await api("api/models/roles", { method: "PUT", json: { role, name } }));
    } catch (failure) {
      setError(messageOf(failure));
    }
  };
  const row = (spec) => {
    const favorite = roles[spec.role] ? byName.get(roles[spec.role]) : null;
    const body = html`
      ${spec.step ? html`<span class="role-step" aria-hidden="true">${spec.step}</span>` : html`<span class="role-step role-helper" aria-hidden="true"><${Icon} name="reply" /></span>`}
      <span class="role-text"><span class="role-name">${spec.name}</span><span class="role-job">${spec.job}</span></span>
      <span class="role-model" data-off=${favorite ? null : ""} data-signed-out=${favorite?.signed_in === false ? "" : null}>
        ${favorite ? html`<span class="role-model-name">${favorite.name}</span><${Level} level=${favorite.level} />` : spec.none}
      </span>`;
    return act && models.favorites.length
      ? html`<li key=${spec.role} data-step=${spec.step ? "" : null}><button class="role-row" type="button" aria-label=${`${spec.name}: ${favorite?.name ?? spec.none}. Change`} onClick=${() => setPicking(spec)}>${body}<${Icon} name="chevron" /></button></li>`
      : html`<li key=${spec.role} data-step=${spec.step ? "" : null}><div class="role-row">${body}</div></li>`;
  };
  return html`
    <section aria-label="Roles">
      <h2 class="label">Roles</h2>
      <ol class="roles">${ROLES.filter((spec) => spec.step).map(row)}</ol>
      <ul class="roles roles-helpers">${ROLES.filter((spec) => !spec.step).map(row)}</ul>
      ${models.favorites.length === 0 && html`<p class="option-hint model-line">Add favorites below, then give each job one of them</p>`}
      ${error && html`<p class="error model-line" role="alert">${error}</p>`}
      ${picking && html`<${RolePicker} spec=${picking} current=${roles[picking.role] ?? null} favorites=${models.favorites}
        onPick=${(name) => save(picking.role, name)} onClose=${() => setPicking(null)} />`}
    </section>`;
}
const ADAPTERS = ["claude", "opencode", "pi"];
// ^ Only a prefill: the level is the owner's own rating.
export const levelFor = (model) => /opus/i.test(model) ? 5 : /sonnet/i.test(model) ? 4 : 3;
const EMPTY = /** @type {ModelsReply} */ ({ favorites: [], suggestions: [], harnesses: [], roles: { front: null, planner: null, worker: null, advisor: null, stand_in: null } });

// A failed read lists nothing and is no list to save over: `error` says so.
/** @returns {[ModelsReply | null, (next: ModelsReply) => void, string, () => void]} */
export function useModels() {
  const [models, setModels] = useState(/** @type {ModelsReply | null} */ (null));
  const [error, setError] = useState("");
  const load = () => api("api/models").then((answer) => { setModels(answer); setError(""); }, (failure) => { setModels(EMPTY); setError(messageOf(failure)); });
  useEffect(() => { load(); }, []);
  return [models, setModels, error, load];
}

/** The pickers' rows: the favorites in order, else the suggestions. @returns {ModelPick[]} */
export function pickerOptions(models) {
  if (models?.favorites.length) {
    return models.favorites.map((favorite) => ({ ...favorite, key: favorite.name, label: favorite.name, effort: favorite.effort ?? "" }));
  }
  return (models?.suggestions ?? []).map((suggestion) => ({ ...suggestion, key: suggestion.name, effort: "", level: null, tags: [] }));
}

/** The row an agent runs on: same effort first, else the same adapter and model. */
export function pickedKey(options, agent) {
  if (!agent?.adapter) return "";
  const same = options.filter((option) => option.adapter === agent.adapter && option.model === agent.model);
  return (same.find((option) => option.effort === (agent.effort ?? "")) ?? same[0])?.key ?? "";
}

/** What a pick sends: adapter, model, and the favorite's effort and level when it has them. */
export const pickBody = (option) => ({
  adapter: option.adapter, model: option.model,
  ...(option.effort ? { effort: option.effort } : {}),
  ...(option.level ? { level: option.level } : {}),
});

export function ModelOptions({ options, picked, disabled = false, label = "Model", onPick, children = null }) {
  return html`
    <div class="model-list" role="group" aria-label=${label}>
      ${children}
      ${options.map((option) => html`
        <button key=${option.key} class="model-option" type="button" aria-pressed=${picked === option.key} disabled=${disabled}
          data-signed-out=${option.signed_in === false ? "" : null} onClick=${() => onPick(option)}>
          <span class="model-option-top"><span>${option.label}</span><span class="muted">${option.hint}</span></span>
          <span class="model-option-model">${option.adapter}/${option.model}${option.effort ? ` · ${option.effort}` : ""}</span>
          ${(option.tags.length > 0 || option.level) && html`
            <span class="model-tags">${option.level && html`<span class="tag">Level ${option.level}</span>`}${option.tags.map((tag) => html`<span class="tag" key=${tag}>${tag}</span>`)}</span>`}
        </button>`)}
    </div>`;
}

// A sheet's way to Settings > Models; `close` ends the sheet first, so its overlay is gone.
export const ManageModels = ({ close }) => html`
  <a class="button button-quiet button-sm model-manage" href="#/settings/models"
    onClick=${async (event) => { event.preventDefault(); await close(); location.hash = "#/settings/models"; }}>Manage models</a>`;

const slug = (text) => text.toLowerCase().replace(/[^a-z0-9._-]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 48) || "model";

function OpenCodeSignIn({ onDone }) {
  const [login, setLogin] = useState(/** @type {import("../web-types/replies").HarnessLoginReply | null} */ (null));
  const [error, setError] = useState("");
  useEffect(() => {
    if (login?.state !== "waiting") return undefined;
    const timer = setInterval(() => {
      api("api/harness/login/opencode").then((answer) => {
        setLogin(answer);
        if (answer.state === "done") onDone();
      }, () => {});
    }, 2000);
    return () => clearInterval(timer);
  }, [login?.state]);
  const act = async (cancel) => {
    setError("");
    try {
      setLogin(cancel
        ? await api("api/harness/login/opencode/cancel", { method: "POST", json: {} })
        : await api("api/harness/login/opencode", { method: "POST", json: {} }));
    } catch (failure) { setError(messageOf(failure)); }
  };
  return html`
    ${login?.state === "waiting"
      ? html`<button class="button button-sm" type="button" onClick=${() => act(true)}>Cancel</button>`
      : html`<button class="button button-sm" type="button" onClick=${() => act(false)}>Sign in</button>`}
    ${login?.state === "waiting" && html`<p class="option-hint model-line">Open ${login.url ? html`<a href=${login.url} target="_blank" rel="noreferrer">${login.url}</a>` : "the OpenCode link"}${login.code ? html` and enter <b>${login.code}</b>` : ""}</p>`}
    ${(error || login?.state === "failed") && html`<p class="error model-line" role="alert">${error || login?.error || "Sign-in failed"}</p>`}`;
}

function Harnesses({ harnesses, act, onSignedIn }) {
  return html`
    <section aria-label="Harnesses">
      <h2 class="label">Harnesses</h2>
      <div class="options">
        ${harnesses.map((harness) => html`
          <div class="option option-row" key=${harness.adapter}>
            <span class="option-text">${harness.label}
              <span class="option-hint">${harness.signed_in === true ? "Signed in" : harness.signed_in === false ? "No sign-in found" : "Checked per model"} · ${harness.sign_in}</span></span>
            ${act && harness.adapter === "opencode" && html`<${OpenCodeSignIn} onDone=${onSignedIn} />`}
          </div>`)}
      </div>
    </section>`;
}

function TagEditor({ favorite, onSave, onCancel }) {
  const [tags, setTags] = useState(favorite.tags);
  const [text, setText] = useState("");
  const [level, setLevel] = useState(favorite.level ?? levelFor(favorite.model));
  const flip = (tag) => setTags(tags.includes(tag) ? tags.filter((other) => other !== tag) : [...tags, tag]);
  const typed = text.split(/[\s,]+/).map((tag) => tag.trim().toLowerCase()).filter(Boolean);
  const own = tags.filter((tag) => !DEFAULT_TAGS.some(([name]) => name === tag));
  return html`
    <div class="model-edit">
      <div class="model-tags" role="group" aria-label=${`Tags of ${favorite.name}`}>
        ${[...DEFAULT_TAGS.map(([name]) => name), ...own].map((tag) => html`
          <button class="button button-quiet button-sm" type="button" key=${tag} aria-pressed=${tags.includes(tag)} title=${DEFAULT_TAGS.find(([name]) => name === tag)?.[1]} onClick=${() => flip(tag)}>${tag}</button>`)}
      </div>
      <label class="field">More tags
        <input class="input" type="text" value=${text} placeholder="review, cheap" autocomplete="off" autocapitalize="off" spellcheck=${false}
          onInput=${(event) => setText(event.target.value)} />
      </label>
      <label class="field">Level
        <select class="input" value=${String(level)} onChange=${(event) => setLevel(Number(event.target.value))}>
          ${[5, 4, 3, 2, 1].map((value) => html`<option key=${value} value=${value}>${value}</option>`)}
        </select>
      </label>
      <p class="option-hint">Your own rating, not a benchmark score. Work by a lower level than its chat started on waits for your review</p>
      <div class="actions">
        <button class="button" type="button" onClick=${onCancel}>Cancel</button>
        <button class="button button-primary" type="button" onClick=${() => onSave({ tags: [...new Set([...tags, ...typed])].slice(0, 8), level })}>Save</button>
      </div>
    </div>`;
}

function Custom({ onAdd, busy }) {
  const [value, setValue] = useState({ adapter: "claude", model: "", effort: "" });
  const set = (patch) => setValue({ ...value, ...patch });
  return html`
    <form class="model-edit" onSubmit=${(event) => { event.preventDefault(); if (value.model) onAdd({ name: slug(`${value.adapter}-${value.model.split("/").pop()}`), ...value }); }}>
      <label class="field">Harness
        <select class="input" value=${value.adapter} onChange=${(event) => set({ adapter: event.target.value })}>
          ${ADAPTERS.map((adapter) => html`<option key=${adapter} value=${adapter}>${adapter}</option>`)}
        </select>
      </label>
      <label class="field">Model
        <input class="input" type="text" value=${value.model} placeholder="opencode-go/deepseek-v4.1-flash" autocomplete="off" autocapitalize="off" spellcheck=${false}
          onInput=${(event) => set({ model: event.target.value.trim() })} />
      </label>
      <label class="field">Effort (optional)
        <input class="input" type="text" value=${value.effort} placeholder="high" autocomplete="off" autocapitalize="off" spellcheck=${false}
          onInput=${(event) => set({ effort: event.target.value.trim() })} />
      </label>
      <div class="actions"><button class="button" type="submit" disabled=${busy || !value.model}>Add</button></div>
    </form>`;
}

// Settings > Models. Each change saves the whole list at once; a refused one keeps the list shown.
export function Models() {
  const [models, setModels, failed, reload] = useModels();
  const [editing, setEditing] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // ^ The `[[agents]]` are every profile's: only a site that manages projects writes them.
  const act = can("task_act") && !!state.site?.manage_projects && !failed;
  if (!models) return html`<p class="muted">Loading…</p>`;
  const save = async (favorites) => {
    setBusy(true);
    setError("");
    try {
      const body = favorites.map(({ name, adapter, model, effort, tags, level }) => ({ name, adapter, model, ...(effort ? { effort } : {}), tags, ...(level ? { level } : {}) }));
      setModels(await api("api/models/favorites", { method: "PUT", json: { expected: models.favorites.map((favorite) => favorite.name), favorites: body } }));
      setEditing("");
    } catch (failure) {
      setError(messageOf(failure));
      // ^ Another page changed them: show the list as it is now.
      if (failure instanceof ApiError && failure.code === "favorites_changed") reload();
    }
    setBusy(false);
  };
  const list = models.favorites;
  const move = (at, by) => { const next = [...list]; [next[at], next[at + by]] = [next[at + by], next[at]]; save(next); };
  const remove = async (favorite) => {
    const sure = await confirmDialog({ title: `Remove ${favorite.name}?`, text: "Its [[agents]] entry leaves the config, with any task settings it has.", confirm: "Remove", danger: true });
    if (sure) save(list.filter((other) => other !== favorite));
  };
  const add = ({ name, adapter, model, effort = "" }) => {
    let unique = name;
    for (let n = 2; list.some((favorite) => favorite.name === unique); n += 1) unique = `${name}-${n}`;
    save([...list, { name: unique, adapter, model, effort, tags: [], level: levelFor(model) }]);
  };
  return html`
    ${failed && html`<p class="error model-line" role="alert">${failed}</p>`}
    <${Roles} models=${models} act=${act} onSaved=${setModels} />
    <section aria-label="Favorites">
      <h2 class="label">Favorites</h2>
      ${list.length === 0 && html`<p class="option-hint model-line">None yet. Pickers show the suggestions until you add one</p>`}
      ${!act && !failed && can("task_act") && html`<p class="option-hint model-line">Only a site that manages projects changes them</p>`}
      <div class="options">
        ${list.map((favorite, at) => html`
          <div class="option option-row model-favorite" key=${favorite.name} data-signed-out=${favorite.signed_in === false ? "" : null}>
            <span class="option-text">${favorite.name}
              <span class="option-hint">${favorite.model}${favorite.effort ? ` · ${favorite.effort}` : ""} · ${favorite.hint}</span>
              <span class="model-tags">${favorite.level && html`<span class="tag">Level ${favorite.level}</span>`}${favorite.tags.map((tag) => html`<span class="tag" key=${tag}>${tag}</span>`)}</span></span>
            ${act && html`
              <span class="secret-acts">
                <button class="icon-button" type="button" title="Move up" aria-label=${`Move ${favorite.name} up`} disabled=${busy || at === 0} onClick=${() => move(at, -1)}><${Icon} name="up" /></button>
                <button class="icon-button" type="button" title="Move down" aria-label=${`Move ${favorite.name} down`} disabled=${busy || at === list.length - 1} onClick=${() => move(at, 1)}><${Icon} name="down" /></button>
                <button class="button button-sm" type="button" disabled=${busy} aria-expanded=${editing === favorite.name} onClick=${() => setEditing(editing === favorite.name ? "" : favorite.name)}>Edit</button>
                <button class="icon-button" type="button" title="Remove" aria-label=${`Remove ${favorite.name}`} disabled=${busy} onClick=${() => remove(favorite)}><${Icon} name="fail" /></button>
              </span>`}
            ${editing === favorite.name && html`<${TagEditor} favorite=${favorite} onCancel=${() => setEditing("")}
              onSave=${(patch) => save(list.map((other) => other === favorite ? { ...other, ...patch } : other))} />`}
          </div>`)}
      </div>
      ${error && html`<p class="error model-line" role="alert">${error}</p>`}
    </section>
    ${act && html`
      <section aria-label="Add a model">
        <h2 class="label">Add</h2>
        <div class="options">
          ${models.suggestions.map((suggestion) => html`
            <div class="option option-row" key=${suggestion.name} data-signed-out=${suggestion.signed_in === false ? "" : null}>
              <span class="option-text">${suggestion.label}<span class="option-hint">${suggestion.model} · ${suggestion.hint}</span></span>
              <button class="button button-sm" type="button" disabled=${busy} aria-label=${`Add ${suggestion.label}`} onClick=${() => add(suggestion)}>Add</button>
            </div>`)}
        </div>
        <${Custom} busy=${busy} onAdd=${add} />
      </section>`}
    <${Harnesses} harnesses=${models.harnesses} act=${can("task_act")} onSignedIn=${reload} />`;
}
