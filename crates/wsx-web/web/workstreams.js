// Unified project workstream screen: one Front conversation, workstreams, backlog and proposals.
// This replaces the separate project-chat and task surfaces (docs/design/unified-workstreams.md).
import { api, messageOf } from "./api.js";
import { html, Loading, useEffect, useState } from "./lib.js";
import { can, useStore } from "./store.js";
import { Back, toast, useWide } from "./ui.js";

/**
 * @param {number} project
 * @returns {Promise<any>}
 */
async function read(project) {
  const reply = /** @type {any} */ (await api(`api/workstreams/${project}`));
  return reply.state;
}

/** @param {number} project @param {string} path @param {unknown} body */
async function act(project, path, body) {
  const reply = /** @type {any} */ (await api(/** @type {any} */ (`api/workstreams/${project}/${path}`), { method: "POST", json: body }));
  return reply.state;
}

const author = (message) => {
  switch (message.author?.kind) {
    case "owner": return "You";
    case "lead": return "Lead";
    case "worker": return `Worker #${message.author.workstream}`;
    case "peer": return message.author.label;
    case "shared_private": return "Shared from private";
    default: return "wsx";
  }
};

const stateWord = (state) => String(state ?? "").replaceAll("_", " ");

export function WorkstreamScreen({ project }) {
  const store = useStore();
  const wide = useWide();
  const [data, setData] = useState(/** @type {any} */ (null));
  const [failure, setFailure] = useState("");
  const [draft, setDraft] = useState("");
  const [target, setTarget] = useState("");
  const [busy, setBusy] = useState(false);
  const projectName = store.projects.find((item) => item.id === project)?.name ?? "Project";
  const load = () => read(project).then((state) => { setData(state); setFailure(""); }).catch((error) => setFailure(messageOf(error)));
  useEffect(() => {
    load();
    const timer = setInterval(load, 5000);
    return () => clearInterval(timer);
  }, [project]);

  const run = async (path, body) => {
    setBusy(true);
    try {
      setData(await act(project, path, body));
    } catch (error) {
      toast(messageOf(error), { failure: true });
      setFailure(messageOf(error));
    } finally {
      setBusy(false);
    }
  };

  const send = async (event) => {
    event.preventDefault();
    if (!draft.trim() || busy) return;
    const body = { text: draft, workstream: target ? Number(target) : undefined, tags: [], files: [] };
    setDraft("");
    await run("say", body);
  };

  if (!data) {
    return html`<div class="page"><header class="bar"><${Back} fallback="#/" /><h1 class="bar-title">${projectName}</h1></header>
      <div class="scroll">${failure ? html`<p class="error" role="alert">${failure}</p>` : html`<${Loading} />`}</div></div>`;
  }

  const front = (data.messages ?? []).filter((/** @type {any} */ message) => message.conversation?.kind === "front");
  const workstreams = data.workstreams ?? [];
  const items = (data.items ?? []).filter((/** @type {any} */ item) => item.placement?.kind !== "done");
  const proposals = data.proposals ?? [];
  const active = data.focus;

  return html`
    <div class="page">
      <header class="bar">
        <${Back} fallback="#/" />
        <h1 class="bar-title">${projectName}${active ? html` <span class="muted">· workstream #${active}</span>` : null}</h1>
      </header>
      <div class="scroll">
        ${failure && html`<p class="error" role="alert">${failure}</p>`}

        <section aria-labelledby="front-title">
          <h2 id="front-title">Front</h2>
          <ul class="rows">
            ${front.map((/** @type {any} */ message) => html`
              <li key=${message.id} class="row">
                <div class="row-main">
                  <span class="row-label">${author(message)}</span>
                  <span class="muted">${stateWord(message.state)}</span>
                  <p>${message.body}</p>
                </div>
              </li>`)}
            ${front.length === 0 && html`<li class="muted">No messages yet.</li>`}
          </ul>
        </section>

        <section aria-labelledby="workstreams-title">
          <h2 id="workstreams-title">Workstreams</h2>
          <ul class="rows">
            ${workstreams.map((/** @type {any} */ ws) => html`
              <li key=${ws.id} class="row">
                <div class="row-main">
                  <span class="row-label">#${ws.id} ${ws.title}</span>
                  <span class="muted">${stateWord(ws.state)} · ${ws.agent?.adapter}/${ws.agent?.model} · ${ws.privacy}</span>
                  <span class="muted">queue ${items.filter((/** @type {any} */ item) => item.placement?.kind === "queued" && item.placement.workstream === ws.id).length}${ws.context?.tokens ? ` · context ${ws.context.tokens}` : ""}</span>
                </div>
                <button class="button button-sm" type="button" disabled=${!can("task_act")} onClick=${() => setTarget(String(ws.id))}>Message</button>
              </li>`)}
            ${workstreams.length === 0 && html`<li class="muted">No workstreams yet.</li>`}
          </ul>
        </section>

        <section aria-labelledby="backlog-title">
          <h2 id="backlog-title">Queue and backlog</h2>
          <ul class="rows">
            ${items.map((/** @type {any} */ item) => html`
              <li key=${item.id} class="row">
                <div class="row-main">
                  <span class="row-label">#${item.id} ${item.title}</span>
                  <span class="muted">${stateWord(item.placement?.kind)}${item.placement?.group ? ` · ${item.placement.group}` : ""}${item.pinned ? " · pinned" : ""}</span>
                </div>
                <span class="row-actions">
                  ${item.placement?.kind === "backlog" && workstreams.length > 0 && html`
                    <button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => run(`items/${item.id}/route`, { workstream: workstreams[0].id })}>Route</button>`}
                  <button class="icon-button" type="button" aria-label=${item.pinned ? "Unpin" : "Pin"} title=${item.pinned ? "Unpin" : "Pin"} disabled=${busy || !can("task_act")} onClick=${() => run(`items/${item.id}/pin`, { pinned: !item.pinned })}>${item.pinned ? "★" : "☆"}</button>
                </span>
              </li>`)}
            ${items.length === 0 && html`<li class="muted">Nothing waiting.</li>`}
          </ul>
        </section>

        <section aria-labelledby="proposals-title">
          <h2 id="proposals-title">Proposals</h2>
          <ul class="rows">
            ${proposals.map((/** @type {any} */ proposal) => html`
              <li key=${proposal.id} class="row">
                <div class="row-main">
                  <span class="row-label">#${proposal.id} ${proposal.title}</span>
                  <span class="muted">${stateWord(proposal.state)} · workstream #${proposal.workstream}${proposal.commits ? ` · ${proposal.commits} commit(s)` : ""}</span>
                  ${proposal.summary && html`<p>${proposal.summary}</p>`}
                </div>
                <span class="row-actions">
                  ${proposal.state === "ready" && html`
                    <button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => run(`proposals/${proposal.id}/land`, { target: "main" })}>Land</button>`}
                  ${proposal.state === "pending_review" && html`
                    <button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => run(`proposals/${proposal.id}/review`, { level: proposal.required_level ?? 1, accepted: true })}>Accept</button>`}
                </span>
              </li>`)}
            ${proposals.length === 0 && html`<li class="muted">No proposals yet.</li>`}
          </ul>
        </section>
      </div>
      ${can("task_act") && html`
        <form class="composer" onSubmit=${send}>
          <label class="muted" for="workstream-target">To</label>
          <select id="workstream-target" value=${target} onChange=${(/** @type {any} */ event) => setTarget(event.target.value)}>
            <option value="">Lead (Front)</option>
            ${workstreams.map((/** @type {any} */ ws) => html`<option key=${ws.id} value=${String(ws.id)}>Workstream #${ws.id} ${ws.title}</option>`)}
          </select>
          <textarea aria-label="Message" rows=${wide ? 2 : 3} value=${draft} onInput=${(/** @type {any} */ event) => setDraft(event.target.value)}></textarea>
          <button class="button" type="submit" disabled=${busy || !draft.trim()}>Send</button>
        </form>`}
    </div>`;
}

/** Unified Home: one row per granted project's Front/workstreams screen. */
export function WorkstreamHome({ rail }) {
  const store = useStore();
  let body;
  if (!store.daemon) body = html`<p class="empty">wsx is not running on the host.</p>`;
  else if (!store.loaded) body = html`<${Loading} />`;
  else if (!store.projects.length) body = html`<p class="empty">wsx manages no project that this site may reach.</p>`;
  else body = html`
    <ul class="rows home-rows list" aria-label="Projects">
      ${store.projects.map((/** @type {any} */ project) => html`
        <li key=${project.id} class="row">
          <a class="row-link list-row home-row" href=${`#/w/${project.id}`}>
            <span class="row-main">
              <span class="row-head"><span class="row-work"><span class="row-label"><span class="row-name">${project.name}</span></span></span></span>
              <span class="row-context">Front, workstreams, backlog and proposals</span>
            </span>
          </a>
        </li>`)}
    </ul>`;
  return html`
    <div class="page">
      <div class="home-top">${!rail && html`<h1 class="title">Home</h1>`}</div>
      <div class="scroll">${body}</div>
    </div>`;
}
