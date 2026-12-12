// Settings > Secrets (docs/secrets.md "Web"): Global, then each project's list, as env files.
// Names come from wsxd; a value only after this device's passkey, per Show, Copy and Save. A value
// lives in this component's state only: never storage, the URL or a push, and it is dropped on
// Hide, after the site's hide_after, when the page goes hidden and when the route changes.
import { api } from "./api.js";
import { html, Icon, useEffect, useNow, useState } from "./lib.js";
import { state } from "./store.js";
import { confirmDialog, toast } from "./ui.js";

const MASK = "••••••••";
const GLOBAL = "global";
const NAME = /^[A-Z_][A-Z0-9_]{0,63}$/;
const utf8 = (text) => new TextEncoder().encode(text);
const b64url = (buffer) => btoa(String.fromCharCode(...new Uint8Array(buffer))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const unb64url = (text) => Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
const masked = () => CSS.supports("-webkit-text-security", "disc");

// The rules of crates/wsx-core/src/secret/dotenv.rs: `export `, `#` and blank lines, one pair of
// quotes, a double-quoted value over lines, the last of a repeated name. Bad lines by number.
export function parseEnv(text) {
  const lines = text.split("\n");
  const pairs = new Map();
  const skipped = [];
  for (let index = 0; index < lines.length;) {
    const number = index + 1;
    const line = lines[index++].replace(/\r$/, "").trim();
    if (!line || line.startsWith("#")) continue;
    const body = line.startsWith("export ") ? line.slice(7) : line;
    const at = body.indexOf("=");
    if (at < 0) { skipped.push(number); continue; }
    const name = body.slice(0, at).trim();
    const rest = body.slice(at + 1).trimStart();
    /** @type {string | null} */
    let value = null;
    if (rest.startsWith('"')) {
      let part = rest.slice(1);
      let collected = "";
      for (;;) {
        const end = part.indexOf('"');
        if (end >= 0) { value = collected + part.slice(0, end); break; }
        collected += part;
        if (index >= lines.length) break;
        collected += "\n";
        part = lines[index++].replace(/\r$/, "");
      }
    } else if (rest.startsWith("'")) {
      const inner = rest.slice(1).trimEnd();
      value = inner.endsWith("'") ? inner.slice(0, -1) : null;
    } else {
      value = rest.trimEnd();
    }
    if (value && NAME.test(name)) { pairs.delete(name); pairs.set(name, value); } else skipped.push(number);
  }
  return { pairs: [...pairs], skipped };
}

// Whether `text` ends inside an open double quote: Enter then inserts a newline.
const openQuote = (text) => {
  const line = text.split("\n").reduce((open, row) => {
    if (open) return (row.match(/"/g) ?? []).length % 2 === 1 ? null : open;
    const at = row.indexOf("=");
    const rest = at < 0 ? "" : row.slice(at + 1).trimStart();
    return rest.startsWith('"') && (rest.slice(1).match(/"/g) ?? []).length % 2 === 0 ? row : null;
  }, null);
  return line !== null;
};

// crates/wsx-core/src/secret/mod.rs `save_digest`: what a Save's challenge confirms.
async function saveDigest(list, changes, sessions) {
  const parts = [utf8(list)];
  for (const change of changes) {
    parts.push(new Uint8Array([0]), utf8(change.name));
    if (change.remove) parts.push(utf8("\0remove"));
    else parts.push(new Uint8Array(await crypto.subtle.digest("SHA-256", utf8(change.value))));
  }
  parts.push(utf8(sessions === undefined ? "\0-" : sessions ? "\0on" : "\0off"));
  const all = new Uint8Array(parts.reduce((size, part) => size + part.length, 0));
  parts.reduce((at, part) => { all.set(part, at); return at + part.length; }, 0);
  return [...new Uint8Array(await crypto.subtle.digest("SHA-256", all))].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

// The gate: the client's confirmation dialog, then the device's passkey over a one-use challenge
// from wsxd. Null when the owner cancels.
async function confirmWithPasskey({ title, text, confirm = "Use passkey", danger = false, purpose, list }) {
  if (!await confirmDialog({ title, text: `${text} Confirm with this device's passkey.`, confirm, danger })) return null;
  const { challenge, credential_id, rp_id } = await api("api/secrets/challenge", { method: "POST", json: { purpose, list } });
  const credential = await navigator.credentials.get({
    publicKey: {
      challenge: unb64url(challenge),
      rpId: rp_id,
      allowCredentials: [{ type: "public-key", id: unb64url(credential_id) }],
      userVerification: "required",
      timeout: 60_000,
    },
  });
  if (!(credential instanceof PublicKeyCredential) || !(credential.response instanceof AuthenticatorAssertionResponse)) throw new Error("The passkey did not answer.");
  return {
    credential_id: b64url(credential.rawId),
    client_data_json: b64url(credential.response.clientDataJSON),
    authenticator_data: b64url(credential.response.authenticatorData),
    signature: b64url(credential.response.signature),
  };
}

const failed = (error) => {
  if (error?.name === "NotAllowedError" || error?.name === "AbortError") return;
  toast(error?.message ?? String(error), { failure: true });
};

const listLabel = (list) => list.list === GLOBAL ? "Global" : list.project;
const ACTIONS = { set: "set", replace: "replaced", remove: "removed", show: "showed", copy: "copied", sessions: "sessions", refused: "refused", passkey: "passkey of" };
const hm = (ms) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });

// A paired device without a passkey: a code from the Mac, then a WebAuthn registration.
function SetUpPasskey({ done }) {
  const [code, setCode] = useState("");
  const submit = async (event) => {
    event.preventDefault();
    try {
      const credential = await navigator.credentials.create({
        publicKey: {
          challenge: utf8(code.trim()),
          rp: { id: location.hostname, name: state.site?.name ?? "" },
          user: { id: utf8(state.device?.id ?? ""), name: state.device?.name ?? "", displayName: state.device?.name ?? "" },
          pubKeyCredParams: [{ type: "public-key", alg: -7 }],
          authenticatorSelection: { userVerification: "required", residentKey: "preferred" },
          attestation: "none",
          timeout: 60_000,
        },
      });
      if (!(credential instanceof PublicKeyCredential) || !(credential.response instanceof AuthenticatorAttestationResponse)) throw new Error("The passkey was not made.");
      await api("api/secrets/passkey", {
        method: "POST",
        json: {
          code: code.trim(),
          registration: {
            credential_id: b64url(credential.rawId),
            client_data_json: b64url(credential.response.clientDataJSON),
            authenticator_data: b64url(credential.response.getAuthenticatorData()),
            public_key: b64url(credential.response.getPublicKey()),
          },
        },
      });
      toast("Passkey set up");
      done();
    } catch (error) {
      failed(error);
    }
  };
  return html`
    <section aria-label="Passkey">
      <h2 class="label">Passkey</h2>
      <p class="muted option-hint secret-add">Each Show, Copy and Save asks this device's passkey. Run <code>wsx web pair --passkey</code> on the Mac for a code.</p>
      <form class="field secret-add" onSubmit=${submit}>
        <input class="input" aria-label="Passkey code" autocomplete="one-time-code" autocapitalize="characters" spellcheck="false" value=${code} onInput=${(event) => setCode(event.target.value)} />
        <div class="actions"><button class="button button-primary" type="submit" disabled=${!code.trim()}>Set up passkey</button></div>
      </form>
    </section>`;
}

// The masked NAME=value field at the top of the list it adds to, and the rows it parsed.
function Field({ list, lists, start, close, saved }) {
  const [text, setText] = useState(start);
  /** @type {Array<[string, string]>} */
  const nonePending = [];
  const [pending, setPending] = useState(nonePending);
  /** @type {string[]} */
  const noneSkipped = [];
  const [skipped, setSkipped] = useState(noneSkipped);
  const own = new Set(list.names.map((entry) => entry.name));
  const global = new Set(lists.find((other) => other.list === GLOBAL)?.names.map((entry) => entry.name) ?? []);
  const note = (name) => own.has(name) ? "replaces" : list.list !== GLOBAL && global.has(name) ? "overrides Global" : "new";
  const parse = (all) => {
    const { pairs, skipped: bad } = parseEnv(all);
    setSkipped(bad);
    if (!pairs.length && bad.length) return;
    setPending((rows) => [...rows.filter(([name]) => !pairs.some(([other]) => other === name)), ...pairs]);
    setText("");
  };
  const keyDown = (event) => {
    if (event.key !== "Enter" || event.shiftKey) return;
    // ^ Inside an open double quote (a PEM key), Enter is a newline; parsing waits for the quote.
    if (masked() && openQuote(event.target.value)) return;
    event.preventDefault();
    parse(event.target.value);
  };
  const paste = (event) => {
    event.preventDefault();
    const pasted = event.clipboardData.getData("text");
    const field = event.target;
    const all = field.value.slice(0, field.selectionStart) + pasted + field.value.slice(field.selectionEnd);
    if (openQuote(all)) setText(all); else parse(all);
  };
  const save = async () => {
    const changes = pending.map(([name, value]) => ({ name, value }));
    const groups = ["new", "replaces", "overrides Global"].map((kind) => ({ kind, names: pending.filter(([name]) => note(name) === kind).map(([name]) => name) })).filter(({ names }) => names.length);
    const words = { new: "New", replaces: "Replaced", "overrides Global": "Overrides Global" };
    try {
      const assertion = await confirmWithPasskey({
        title: `Save ${pending.length} to ${listLabel(list)}`,
        text: groups.map(({ kind, names }) => `${words[kind]}: ${names.join(", ")}.`).join(" "),
        purpose: { kind: "save", digest: await saveDigest(list.list, changes) },
        list: list.list,
      });
      if (!assertion) return;
      const answer = await api("api/secrets", { method: "POST", json: { list: list.list, changes, assertion } });
      toast(`Saved ${answer.saved.map((entry) => entry.name).join(", ")}`);
      setPending([]);
      saved();
    } catch (error) {
      failed(error);
    }
  };
  const label = `NAME=value lines for ${listLabel(list)}`;
  return html`
    <label class="field secret-add">
      ${masked()
        ? html`<textarea class="input secret-input" rows="2" aria-label=${label} autocomplete="off" autocorrect="off" autocapitalize="off" spellcheck="false"
            placeholder="NAME=value, or paste a .env" value=${text} onInput=${(event) => setText(event.target.value)} onKeyDown=${keyDown} onPaste=${paste} autofocus></textarea>`
        : html`<input class="input secret-input" type="password" aria-label=${label} autocomplete="off" autocorrect="off" autocapitalize="off" spellcheck="false"
            placeholder="NAME=value, one line per Enter" value=${text} onInput=${(event) => setText(event.target.value)} onKeyDown=${keyDown} onPaste=${paste} autofocus />`}
      ${skipped.map((line) => html`<span class="field-note" data-tone="danger" key=${line}>Line ${line} skipped: not NAME=value</span>`)}
    </label>
    ${pending.length > 0 && html`
      <div class="options">${pending.map(([name]) => html`
        <div class="option option-row secret" key=${name} data-pending="">
          <span class="option-text"><code class="secret-name">${name}</code>
            <span class="option-hint">${note(name)} · <span aria-label="hidden">${MASK}</span></span></span>
          <button class="icon-button" type="button" title="Drop" aria-label=${`Drop ${name}`} onClick=${() => setPending((rows) => rows.filter(([other]) => other !== name))}><${Icon} name="fail" /></button>
        </div>`)}
      </div>`}
    <div class="actions"><button class="button" type="button" onClick=${close}>Cancel</button>
      ${pending.length > 0 && html`<button class="button button-primary" type="button" onClick=${save}>Save ${pending.length}</button>`}</div>`;
}

function Row({ list, entry, shown, now, show, hide, copy, replace, remove, write }) {
  const open = shown?.list === list.list && shown?.name === entry.name;
  const left = open ? Math.max(0, Math.ceil((shown.until - now) / 1000)) : 0;
  return html`
    <div class="option option-row secret" key=${entry.name}>
      <code class="secret-name secret-line">${entry.name}</code>
      <span class="option-hint">${open ? `hides in ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`
        : html`${entry.overrides ? "overrides Global · " : ""}<span aria-label="hidden">${MASK}</span>`}</span>
      <span class="secret-acts">
        <button class="button button-sm" type="button" onClick=${() => open ? hide() : show(list, entry.name)}>${open ? "Hide" : "Show"}</button>
        <button class="icon-button" type="button" title="Copy" aria-label=${`Copy ${entry.name}`} onClick=${() => copy(list, entry.name)}><${Icon} name="copy" /></button>
        ${write && html`
          <button class="icon-button" type="button" title="Replace" aria-label=${`Replace ${entry.name}`} onClick=${() => replace(list, entry.name)}><${Icon} name="retry" /></button>
          <button class="icon-button" type="button" title="Remove" aria-label=${`Remove ${entry.name}`} onClick=${() => remove(list, entry.name)}><${Icon} name="fail" /></button>`}
      </span>
      ${open && html`<code class="secret-value" aria-label=${`${entry.name} value`}>${shown.value}</code>`}
    </div>`;
}

export function Secrets({ add }) {
  /** @type {State<import("../web-types/replies").SecretsList | null>} */
  const [data, setData] = useState(null);
  const [error, setError] = useState("");
  /** @type {State<{ list: string, name: string, value: string, until: number } | null>} */
  const [shown, setShown] = useState(null);
  /** @type {State<{ list: string, start: string } | null>} */
  const [field, setField] = useState(null);
  const now = useNow(Boolean(shown));
  const load = () => api("api/secrets").then(setData, (failure) => setError(failure.message));
  useEffect(() => { load(); }, []);
  // ^ A shown value goes when the page is hidden, and when this page goes (the route changes).
  useEffect(() => {
    const hidden = () => { if (document.hidden) setShown(null); };
    document.addEventListener("visibilitychange", hidden);
    return () => { document.removeEventListener("visibilitychange", hidden); setShown(null); };
  }, []);
  useEffect(() => { if (shown && now >= shown.until) setShown(null); }, [now, shown]);
  // ^ An agent's link names a list and a NAME, never a value: `?add=<project>/<NAME>`.
  useEffect(() => {
    if (!data || !add) return;
    const [project, name = ""] = add.split("/");
    const target = project === GLOBAL ? GLOBAL : data.projects.find((known) => known.name === project || known.id === project)?.id;
    if (target && NAME.test(name)) setField({ list: target, start: `${name}=` });
  }, [data, add]);
  if (error) return html`<p class="error" role="alert">${error}</p>`;
  if (!data) return html`<p class="muted">Loading…</p>`;
  const reveal = async (list, name, copy) => {
    const assertion = await confirmWithPasskey({ title: `${copy ? "Copy" : "Show"} ${name}`, text: `${listLabel(list)} ·`, purpose: { kind: "reveal", list: list.list, name }, list: list.list });
    if (!assertion) return null;
    return (await api("api/secrets/reveal", { method: "POST", json: { list: list.list, name, copy, assertion } })).value;
  };
  const show = (list, name) => reveal(list, name, false).then((value) => {
    if (value != null) setShown({ list: list.list, name, value, until: Date.now() + data.hide_after * 1000 });
  }).catch(failed);
  const copy = async (list, name) => {
    try {
      const open = shown != null && shown.list === list.list && shown.name === name;
      const value = open ? shown.value : await reveal(list, name, true);
      if (value == null) return;
      await navigator.clipboard.writeText(value);
      toast(`Copied ${name}`);
    } catch (failure) {
      failed(failure);
    }
  };
  const write = async (list, body, title, text, danger = false, confirm) => {
    try {
      const purpose = { kind: "save", digest: await saveDigest(list.list, body.changes ?? [], body.sessions) };
      const assertion = await confirmWithPasskey({ title, text, danger, confirm, purpose, list: list.list });
      if (!assertion) return;
      await api("api/secrets", { method: "POST", json: { list: list.list, ...body, assertion } });
      load();
    } catch (failure) {
      failed(failure);
    }
  };
  const remove = (list, name) => write(list, { changes: [{ name, remove: true }] }, `Remove ${name}`, `${listLabel(list)} ·`, true, "Remove");
  const sessions = (list, on) => write(list, { sessions: on }, on ? `New sessions of ${list.project} get its secrets` : `New sessions of ${list.project} stop getting its secrets`, `${list.project} ·`);
  const lists = [...data.lists];
  // ^ A project picked from Add to a project, or named by a link, shows as an empty list.
  if (field && !lists.some((list) => list.list === field.list)) {
    const project = data.projects.find((known) => known.id === field.list);
    if (project) lists.push({ list: project.id, project: project.name, path: null, sessions: false, names: [] });
  }
  const others = data.projects.filter((project) => !lists.some((list) => list.list === project.id));
  return html`
    ${!data.passkey && html`<${SetUpPasskey} done=${load} />`}
    ${lists.map((list) => html`
      <section aria-label=${listLabel(list)} key=${list.list}>
        <div class="secret-head"><h2 class="label">${list.list === GLOBAL ? "Global · every project" : list.project}</h2>
          ${data.write && html`<button class="button button-quiet button-sm" type="button" aria-label=${`Add to ${listLabel(list)}`} onClick=${() => setField({ list: list.list, start: "" })}><${Icon} name="plus" />Add</button>`}</div>
        ${field?.list === list.list && html`<${Field} key=${field.start} list=${list} lists=${lists} start=${field.start} close=${() => setField(null)} saved=${() => { setField(null); load(); }} />`}
        <div class="options">
          ${list.names.map((entry) => html`<${Row} key=${entry.name} list=${list} entry=${entry} shown=${shown} now=${now} write=${data.write}
            show=${show} hide=${() => setShown(null)} copy=${copy} remove=${remove} replace=${(target, name) => setField({ list: target.list, start: `${name}=` })} />`)}
          ${list.list !== GLOBAL && html`<label class="option option-row"><span class="option-text">My new sessions get these</span>
            <input type="checkbox" role="switch" checked=${list.sessions} disabled=${!data.write} onChange=${(event) => { event.preventDefault(); sessions(list, event.target.checked); event.target.checked = list.sessions; }} /></label>`}
        </div>
      </section>`)}
    ${data.write && others.length > 0 && html`
      <section aria-label="Add to a project">
        <label class="field secret-add">Add to a project
          <select class="input" value="" onChange=${(event) => event.target.value && setField({ list: event.target.value, start: "" })}>
            <option value="">Choose a project</option>
            ${others.map((project) => html`<option value=${project.id} key=${project.id}>${project.name}</option>`)}
          </select></label>
      </section>`}
    ${data.recent.length > 0 && html`
      <section aria-label="Recent">
        <h2 class="label">Recent</h2>
        <ul class="secret-log muted">
          ${data.recent.slice().reverse().map((line, index) => {
            const list = data.lists.find((known) => known.list === line.list);
            const where = line.list === GLOBAL ? " (Global)" : list ? ` (${list.project})` : "";
            return html`<li key=${index}>${hm(line.unix_ms)} · ${ACTIONS[line.action] ?? line.action} ${line.name}${where} · ${line.by.replace(/^web:/, "")}</li>`;
          })}
        </ul>
      </section>`}`;
}
