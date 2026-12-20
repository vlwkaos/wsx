// Unified project workstream screen: the Front/workstream conversations use the chat design
// system (bubbles, composer, attachments, replies, pills over the composer and their lists),
// with queue items and proposals carried as cards and reservoir rows instead of a second mock UI.
import { api, messageOf } from "./api.js";
import { ago, clock, html, Icon, keepIn, Loading, plural, readMap, useFollowEnd, useMemo, useNow, useEffect, useRef, useState } from "./lib.js";
import { can, replaceHash, sessionLink, shows, touch, useStore } from "./store.js";
import { Back, MoreMenu, PrivateMark, toast } from "./ui.js";
import { Markdown } from "./markdown.js";
import { Attachments, ComposerBox, Frame, JumpButton, grow, runs, useDraft, useRecent, withNewLine } from "./chat.js";
import { Quote, useReply } from "./reply.js";
import { useKey } from "./interact.js";

const DRAFTS_KEY = "wsx-workstream-drafts";

const stateWord = (state) => String(state ?? "").replaceAll("_", " ");
const workstreamStateWord = (state) => ({
  active: "Working",
  queued: "Queued",
  waiting_owner: "Waiting for you",
  idle: "Idle",
  parked: "Parked",
}[state] ?? stateWord(state));
const workstreamTone = (state) => state === "active" ? "working" : state === "waiting_owner" ? "attention" : null;
const proposalStateWord = (state) => ({
  ready: "Ready",
  pending_review: "Needs review",
  landed: "Landed",
  pr_open: "PR open",
  failed: "Failed",
  closed: "Closed",
}[state] ?? stateWord(state));
const placementWord = (placement) => {
  switch (placement?.kind) {
    case "in_batch": return `In batch${placement.batch != null ? ` #${placement.batch}` : ""}`;
    case "backlog": return placement.group ? `Backlog · ${placement.group}` : "Backlog";
    case "queued": return `Queued${placement.workstream != null ? ` for #${placement.workstream}` : ""}`;
    case "held": return "Held";
    default: return stateWord(placement?.kind);
  }
};

const authorName = (author) => {
  switch (author?.kind) {
    case "owner": return "You";
    case "lead": return "Lead";
    case "worker": return `Worker #${author.workstream}`;
    case "peer": return author.label || "Peer";
    case "shared_private": return `Shared from #${author.workstream}`;
    default: return "wsx";
  }
};
const authorKey = (author) => {
  switch (author?.kind) {
    case "owner": return "owner";
    case "lead": return "lead";
    case "worker": return `worker-${author.workstream}`;
    case "peer": return `peer-${author.label}`;
    case "shared_private": return `shared-${author.workstream}`;
    default: return "wsx";
  }
};
const agentWords = (agent) => !agent?.model ? ""
  : `${agent.adapter === "claude" ? "" : `${agent.adapter}/`}${agent.model}${agent.effort ? ` ${agent.effort}` : ""}`;
const firstLine = (text) => {
  const line = String(text ?? "").split(/\r?\n/).map((part) => part.trim()).find(Boolean) ?? "";
  return line.length > 160 ? `${line.slice(0, 159)}…` : line;
};
const isOpenProposal = (proposal) => ["ready", "pending_review", "pr_open"].includes(proposal?.state);
const needsProposal = (proposal) => ["ready", "pending_review"].includes(proposal?.state);
const relativeFor = (project) => (href) => {
  if (href.startsWith("files/")) return shows("files") && can("files_read") ? `#/p/${project}/files/${href.slice(6)}` : null;
  const session = /^session\/(\d+)$/.exec(href);
  return session ? sessionLink({ id: Number(session[1]), agent: {} }) : null;
};

// One row of a reservoir list, on the design system's `.need` / `.row-link` / `.row-main`
// geometry: the title with its icon, one muted line below, actions at the right.
function ListRow({ rowKey, icon = "streams", tone = null, label, id = null, context, time, onClick, openLabel, current = false, actions, error }) {
  const body = html`
    <span class="row-title">
      <span class="row-icon" data-tone=${tone}><${Icon} name=${icon} /></span>
      <span class="row-label">${label}</span>
      ${id != null && html`<span class="task-number">#${id}</span>`}
      ${time && html`<span class="time row-time">${time}</span>`}
    </span>
    ${context && html`<span class="row-context">${context}</span>`}`;
  return html`
    <li class="need" data-key=${rowKey}>
      <div class="row-link list-row" aria-current=${current ? "page" : null}>
        ${onClick
          ? html`<button class="row-main row-open" type="button" aria-label=${openLabel ?? label} aria-current=${current ? "page" : null} onClick=${onClick}>${body}</button>`
          : html`<span class="row-main">${body}</span>`}
        ${actions && html`<span class="row-actions">${actions}</span>`}
      </div>
      ${error && html`<p class="error need-error" role="alert">${error}</p>`}
    </li>`;
}

function Pills({ counts, open, onToggle }) {
  const pills = [];
  if (counts.workstreams > 0) {
    pills.push({
      key: "workstreams", icon: "streams", count: counts.workstreams, label: "Workstreams",
      tone: counts.active > 0 ? "working" : null,
      words: `${plural(counts.workstreams, "workstream")}${counts.active > 0 ? `, ${counts.active} working` : ""}`,
    });
  }
  if (counts.queue > 0) {
    pills.push({ key: "queue", icon: "inbox", count: counts.queue, label: "Queue", tone: null, words: plural(counts.queue, "open queue item") });
  }
  if (counts.proposals > 0) {
    pills.push({
      key: "proposals", icon: "land", count: counts.proposals, label: "Proposals",
      tone: counts.needs > 0 ? "attention" : null,
      words: `${plural(counts.proposals, "open proposal")}${counts.needs > 0 ? `, ${counts.needs} need${counts.needs === 1 ? "s" : ""} you` : ""}`,
    });
  }
  if (!pills.length) return null;
  return html`
    <div class="pills" role="group" aria-label="Workstreams, queue and proposals">
      ${pills.map((pill) => html`
        <button class="pill" type="button" key=${pill.key} data-kind=${pill.key} data-tone=${pill.tone}
          aria-pressed=${open === pill.key} aria-controls=${open === pill.key ? "reservoir-list" : null}
          aria-label=${pill.words} title=${pill.words} onClick=${() => onToggle(pill.key)}>
          <${Icon} name=${pill.icon} /><span class="pill-count">${pill.count}</span><span class="pill-label" aria-hidden="true">${pill.label}</span>
        </button>`)}
    </div>`;
}

// The list opened by a composer pill: the card's top, its own scroll region and close control.
function Reservoir({ open, title, onClose, back, children }) {
  const node = useRef();
  const close = () => {
    const pill = node.current?.closest(".composer")?.querySelector(".pill[aria-pressed=true]");
    if (node.current?.contains(document.activeElement) && pill instanceof HTMLElement) pill.focus({ preventScroll: true });
    onClose();
  };
  useKey(Boolean(open), (event) => {
    const at = event.target;
    if (event.key !== "Escape" || event.defaultPrevented || !(at === document.body || at.closest?.(".reservoir, .pills"))) return;
    event.preventDefault();
    close();
  });
  if (!open) return null;
  return html`
    <section class="reservoir" ref=${node} aria-label=${title}>
      <div class="reservoir-reveal" key=${title}>
        <div class="reservoir-body" id="reservoir-list">
          <div class="reservoir-head">
            <span class="reservoir-title">${title}</span>
            ${back}
            <button class="icon-button reservoir-close" type="button" aria-label=${`Close ${title}`} title=${`Close ${title}`} onClick=${close}><${Icon} name="down" /></button>
          </div>
          <div class="reservoir-scroll">
            <ul class="reservoir-list" aria-label=${title}>${children}</ul>
          </div>
        </div>
      </div>
    </section>`;
}

// A message of the unified conversation as the chat design system draws it: owner on the right,
// the lead and workers on the left, grouped runs with one author line and one time, markdown for
// replies, attachments under the box and a quote when it replies to another message.
function MessageBubble({ row, isNew, relative }) {
  const out = row.owner;
  const quote = row.reply_to && row.quoteLine
    ? html`<${Quote} quote=${row.quoteLine} id=${row.message.id === row.reply_to.id ? null : row.reply_to.id} />`
    : null;
  const body = out
    ? html`<div class="bubble-body" id=${`bubble-${row.key}`}>${quote}${row.text && html`<p class="prose">${row.text}</p>`}</div>`
    : html`<div class="bubble-body" id=${`bubble-${row.key}`}>${quote}<${Markdown} text=${row.text} files=${row.attachments} relative=${relative} prose /></div>`;
  const quoteLine = firstLine(row.text);
  const attrs = {
    "data-key": row.key,
    "data-id": row.message.id,
    "data-at": row.at,
    "data-in": out ? null : "",
    "data-fresh": isNew ? "" : null,
    "data-quote": quoteLine || null,
    "aria-label": `${out ? "You" : row.name}, ${clock(row.at)}${row.status ? `, ${row.status}` : ""}`,
  };
  const author = !out && row.first
    ? html`<p class="bubble-author" aria-hidden="true">${row.name}</p>`
    : null;
  return html`
    <${Frame} key=${row.key} side=${out ? "out" : "in"}
      speaker=${out ? "owner" : (row.original.author?.kind === "lead" || row.original.author?.kind === "worker" ? "manager" : row.author)}
      first=${row.first} last=${row.last} time=${clock(row.at)} attrs=${attrs}
      author=${author} head=${row.status ? html`<p class="bubble-tag">${row.status}</p>` : null}>
      ${body}
      <${Attachments} files=${row.attachments} />
    <//>`;
}

// A proposal produced by a workstream batch: a card in its conversation, with the decision
// actions where the owner reads it and a sheet for the full details.
function ProposalCard({ proposal, busy, onOpen, onAction }) {
  const needs = needsProposal(proposal);
  const state = proposal.state;
  const facts = [
    proposal.commits ? plural(proposal.commits, "commit") : "",
    proposal.paths?.length ? plural(proposal.paths.length, "file") : "",
    proposal.branch || "",
  ].filter(Boolean).join(" · ");
  const attrs = {
    "data-key": `proposal-${proposal.id}`,
    "data-at": proposal.created_ms,
    "data-in": "",
    "data-asks": needs ? "" : null,
    "data-level": state === "failed" ? "bad" : null,
    "aria-label": `Proposal #${proposal.id}, ${proposal.title}, ${proposalStateWord(state)}`,
  };
  return html`
    <${Frame} key=${`proposal-${proposal.id}`} side="in" speaker="manager" first last
      author=${html`<p class="bubble-author" aria-hidden="true">Proposal #${proposal.id}</p>`}
      head=${html`<p class="bubble-tag">${proposalStateWord(state)}</p>`} attrs=${attrs}>
      <div class="bubble-body">
        <p class="prose"><strong>${proposal.title || "Untitled proposal"}</strong></p>
        ${proposal.summary && html`<${Markdown} text=${proposal.summary} prose />`}
        ${facts && html`<p class="note">${facts}</p>`}
      </div>
      <div class="bubble-actions">
        <button class="button button-sm" type="button" onClick=${() => onOpen(proposal.id)}>Details</button>
        ${state === "ready" && html`<button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => onAction(proposal.id, "land", { target: "main" })}>Land</button>`}
        ${state === "pending_review" && html`
          <button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => onAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: true })}>Accept</button>
          <button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => onAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: false })}>Reject</button>`}
        ${state === "pr_open" && proposal.pr_url && html`<a class="link-action" href=${proposal.pr_url} target="_blank" rel="noreferrer">Open PR</a>`}
      </div>
    </${Frame}>`;
}

// The detail sheet over a conversation: full proposal summary, checks, files, evidence and the
// pending knowledge, using the existing task-sheet geometry and type scale.
function ProposalSheet({ proposal, busy, onClose, onAction }) {
  const dialog = useRef();
  useEffect(() => {
    const node = dialog.current;
    if (node && !node.open) node.showModal();
    return () => { if (node?.open) node.close(); };
  }, []);
  const checks = proposal.checks ?? [];
  const failed = checks.filter((check) => check.exit !== 0);
  const checksLine = checks.length ? `${checks.length - failed.length} of ${checks.length} passed` : "";
  const facts = [
    proposal.branch && `branch ${proposal.branch}`,
    proposal.base && `base ${proposal.base}`,
    proposal.commits ? plural(proposal.commits, "commit") : "",
    proposal.paths?.length ? plural(proposal.paths.length, "file") : "",
  ].filter(Boolean).join(" · ");
  return html`
    <dialog class="task-sheet" ref=${dialog} aria-label=${`Proposal #${proposal.id}`}
      onCancel=${(/** @type {any} */ event) => { event.preventDefault(); onClose(); }}
      onClick=${(/** @type {any} */ event) => { if (event.target === dialog.current) onClose(); }}>
      <div class="task-sheet-top"><span class="sheet-grip" aria-hidden="true"></span></div>
      <div class="page task-page">
        <header class="bar">
          <button class="icon-button" type="button" aria-label="Back to the conversation" onClick=${onClose}><${Icon} name="back" /></button>
          <div class="bar-title">
            <span class="bar-name"><span class="bar-label">${proposal.title || `Proposal #${proposal.id}`}</span></span>
            <span class="bar-line">
              <span class="bar-projects">Proposal #${proposal.id} · ${proposalStateWord(proposal.state)}</span>
            </span>
          </div>
        </header>
        <div class="scroll task-body">
          ${facts && html`<p class="note">${facts}</p>`}
          ${proposal.summary && html`
            <section class="task-section" aria-label="Summary">
              <h2 class="task-heading">Summary</h2>
              <${Markdown} text=${proposal.summary} prose />
            </section>`}
          ${needsProposal(proposal) && can("task_act") && html`
            <div class="actions" role="group" aria-label="Proposal actions">
              ${proposal.state === "ready" && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => onAction(proposal.id, "land", { target: "main" })}>Land</button>`}
              ${proposal.state === "pending_review" && html`
                <button class="button button-sm" type="button" disabled=${busy} onClick=${() => onAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: true })}>Accept</button>
                <button class="button button-sm" type="button" disabled=${busy} onClick=${() => onAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: false })}>Reject</button>`}
            </div>`}
          ${checks.length > 0 && html`
            <section class="task-section" aria-label="Checks">
              <h2 class="task-heading">Checks</h2>
              <p class="note">${checksLine}</p>
              <ul class="report-list report-proof">
                ${checks.map((check) => html`
                  <li key=${check.command}>
                    <${Icon} name=${check.exit === 0 ? "pass" : "fail"} />
                    <span title=${check.output || ""}>${check.command}</span>
                  </li>`)}
              </ul>
            </section>`}
          ${proposal.paths?.length > 0 && html`
            <section class="task-section" aria-label="Files">
              <h2 class="task-heading">Files</h2>
              <ul class="report-list">
                ${proposal.paths.map((path) => html`<li key=${path}><span class="path">${path}</span></li>`)}
              </ul>
            </section>`}
          ${proposal.evidence?.length > 0 && html`
            <section class="task-section" aria-label="Evidence">
              <h2 class="task-heading">Evidence</h2>
              <ul class="report-list">
                ${proposal.evidence.map((item, index) => html`<li key=${index}><span>${item.caption || item.path}</span></li>`)}
              </ul>
            </section>`}
          ${proposal.knowledge?.length > 0 && html`
            <section class="task-section" aria-label="Knowledge">
              <h2 class="task-heading">Knowledge</h2>
              <ul class="report-list">
                ${proposal.knowledge.map((item, index) => html`<li key=${index}><span>${item.text}</span></li>`)}
              </ul>
            </section>`}
        </div>
      </div>
    </dialog>`;
}

// The composer of a unified conversation: draft kept per project/conversation, files uploaded
// into the site's media store and sent as attachment hashes, quotes above the field, Enter to
// send on a hardware keyboard, the pills over the field and the open reservoir as the card's top.
function WorkstreamComposer({ project, target, pills, tray, reply, onUnquote, onSent }) {
  const key = `${project}/${target ?? "front"}`;
  const [text, setText] = useState(() => {
    const saved = readMap(DRAFTS_KEY)[key];
    return typeof saved === "string" ? saved : "";
  });
  const [busy, setBusy] = useState(false);
  const field = useRef();
  /** @type {{ attachments: any[], uploads: any[] }} */
  const files = useRef({ attachments: [], uploads: [] }).current;
  const [, renew] = useState(0);
  const filesChanged = () => renew((count) => count + 1);
  const changed = () => {
    const node = field.current;
    if (!node) return;
    setText(node.value);
    keepIn(DRAFTS_KEY, key, node.value);
    grow(node);
  };
  const drafting = useDraft(field, files, { text, key, ready: true, filesChanged, inlined: () => { changed(); filesChanged(); } });
  const { setError } = drafting;
  const send = async () => {
    const body = field.current.value.trim();
    if (busy || files.uploads.length || (!body && !files.attachments.length)) return;
    setBusy(true);
    setError("");
    try {
      const attachments = files.attachments.map((item) => item.hash);
      const payload = {
        text: body || "Attached files",
        attachments,
        tags: [],
        files: [],
        ...(reply?.id != null ? { reply_to: reply.id } : {}),
        ...(target != null ? { workstream: target } : {}),
      };
      const answer = await api(`api/workstreams/${project}/say`, { method: "POST", json: payload });
      field.current.value = "";
      files.attachments = [];
      changed();
      filesChanged();
      onUnquote();
      onSent(answer);
    } catch (failure) {
      setError(messageOf(failure));
    }
    setBusy(false);
  };
  const keydown = (event) => {
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key !== "Enter" || event.shiftKey || touch()) return;
    event.preventDefault();
    send();
  };
  return html`
    <${ComposerBox} files=${files} draft=${drafting} quote=${reply?.line} onQuote=${onUnquote} pills=${pills} tray=${tray} inputRef=${field}
      field=${{
        "aria-label": `Message to ${target == null ? "the lead" : `workstream #${target}`}`,
        placeholder: "Message",
        onInput: changed,
        onKeyDown: keydown,
      }}
      send="Send" disabled=${busy || files.uploads.length > 0} onSend=${send} />`;
}

function headerTitle(projectName, selected) {
  return selected ? `${projectName} · #${selected.id}` : projectName;
}

export function WorkstreamScreen({ project, workstream = null }) {
  const store = useStore();
  const [data, setData] = useState(/** @type {any} */ (null));
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const [tray, setTray] = useState(/** @type {string | null} */ (null));
  const [routing, setRouting] = useState(/** @type {number | null} */ (null));
  const [openedProposal, setOpenedProposal] = useState(/** @type {number | null} */ (null));
  const [reply, setReply] = useState(/** @type {{ id: number, line: string } | null} */ (null));
  const projectName = store.projects.find((item) => item.id === project)?.name ?? "Project";
  const target = workstream ?? null;

  useEffect(() => {
    let live = true;
    let timer;
    const tick = async () => {
      try {
        const answer = await api(`api/workstreams/${project}`);
        if (!live) return;
        setData(answer.state);
        setFailure("");
      } catch (error) {
        if (!live) return;
        setFailure(messageOf(error));
      }
      if (live) timer = setTimeout(tick, 5000);
    };
    tick();
    return () => { live = false; clearTimeout(timer); };
  }, [project]);

  useEffect(() => {
    setReply(null);
    setTray(null);
    setRouting(null);
    setOpenedProposal(null);
  }, [project, target]);

  const workstreams = data?.workstreams ?? [];
  const selected = target != null ? workstreams.find((ws) => ws.id === target) ?? null : null;
  const activeTarget = target != null && (data == null || selected) ? target : null;
  const activeWorkstream = workstreams.find((ws) => ws.state === "active") ?? null;
  const frontMessages = (data?.messages ?? []).filter((message) => message.conversation?.kind === "front");
  const relative = useMemo(() => relativeFor(project), [project]);
  const place = `workstream-${project}-${activeTarget ?? "front"}`;
  const ready = Boolean(data);
  const { log, away, unread, since, scrolled, toEnd } = useFollowEnd(place, ready);
  const replyTo = (line, id) => {
    if (id == null) return;
    setReply({ id: Number(id), line: line || "" });
    const field = document.querySelector(".chat .composer-field");
    if (field instanceof HTMLElement) field.focus();
  };
  const [logRef, menu] = useReply(replyTo, log);

  const timeline = useMemo(() => {
    if (!data) return { rows: [], byId: new Map() };
    const all = data.messages ?? [];
    const byId = new Map(all.map((message) => [message.id, message]));
    const items = data.items ?? [];
    const itemForMessage = new Map();
    for (const item of items) for (const id of item.message_ids ?? []) itemForMessage.set(id, item);
    const chosen = all.filter((message) => activeTarget == null
      ? message.conversation?.kind === "front"
      : message.conversation?.kind === "workstream" && message.conversation?.id === activeTarget);
    const rows = chosen.map((message) => {
      const owner = message.author?.kind === "owner";
      const item = owner ? itemForMessage.get(message.id) : null;
      let status = /** @type {string | null} */ (null);
      if (owner) {
        if (item) {
          const placement = item.placement?.kind;
          if (placement === "in_batch") status = "Working";
          else if (placement === "backlog") status = "In backlog";
          else if (placement !== "done") status = "Queued";
        } else if (message.state === "queued") {
          status = activeTarget == null ? "Waiting for lead" : "Queued";
        }
      }
      const replyToMessage = message.reply_to != null ? byId.get(message.reply_to) : null;
      return {
        kind: "message",
        key: `message-${message.id}`,
        id: message.id,
        message,
        original: message,
        author: authorKey(message.author),
        name: authorName(message.author),
        owner,
        at: message.created_ms,
        text: message.body ?? "",
        attachments: message.attachments ?? [],
        reply_to: replyToMessage ?? null,
        quoteLine: firstLine(replyToMessage?.body ?? ""),
        status,
      };
    });
    if (activeTarget != null) {
      for (const proposal of data.proposals ?? []) {
        if (proposal.workstream !== activeTarget) continue;
        rows.push({
          kind: "proposal",
          key: `proposal-${proposal.id}`,
          id: proposal.id,
          at: proposal.created_ms,
          author: `proposal-${proposal.id}`,
          proposal,
        });
      }
    }
    rows.sort((left, right) => left.at - right.at || (left.kind === "message" ? -1 : 1));
    runs(rows, (row) => row.kind === "message");
    return { rows, byId };
  }, [data, activeTarget]);

  const firstNew = since == null ? null : timeline.rows.find((row) => row.kind === "message" && !row.owner && row.at > since);
  const [recent, earlier] = useRecent(place, timeline.rows, firstNew, { keyOf: (row) => row.key, away });

  const openTarget = (id) => {
    setTray(null);
    setRouting(null);
    replaceHash(id == null ? `#/w/${project}` : `#/w/${project}/ws/${id}`);
  };

  const run = async (path, body) => {
    setBusy(true);
    setFailure("");
    try {
      const answer = /** @type {any} */ (await api(/** @type {any} */ (`api/workstreams/${project}/${path}`), { method: "POST", json: body }));
      if (answer?.state) setData(answer.state);
      return answer;
    } catch (error) {
      const message = messageOf(error);
      setFailure(message);
      toast(message, { failure: true });
      return null;
    } finally {
      setBusy(false);
    }
  };

  const onProposalAction = async (id, action, body) => {
    await run(`proposals/${id}/${action}`, body);
  };

  if (!data) {
    return html`
      <div class="page">
        <header class="bar"><${Back} fallback="#/" /><div class="bar-title"><span class="bar-name"><span class="bar-label">${projectName}</span></span></div></header>
        <div class="scroll">${failure ? html`<p class="error empty" role="alert">${failure}</p>` : html`<${Loading} />`}</div>
      </div>`;
  }

  const items = (data.items ?? []).filter((item) => item.placement?.kind !== "done");
  const proposals = data.proposals ?? [];
  const openProposals = proposals.filter(isOpenProposal);
  const needsProposals = proposals.filter(needsProposal);
  const counts = {
    workstreams: workstreams.length,
    active: workstreams.filter((ws) => ws.state === "active").length,
    queue: items.length,
    proposals: openProposals.length,
    needs: needsProposals.length,
  };
  const activeWs = selected ? null : activeWorkstream;
  const modelAgent = selected?.agent ?? data.settings?.default_agent;
  const stateText = selected ? workstreamStateWord(selected.state) : null;
  const tone = selected ? workstreamTone(selected.state) : null;

  const toggleTray = (key) => {
    setRouting(null);
    setTray((open) => open === key ? null : key);
  };

  const reservoirTitle = tray === "workstreams" ? "Send to"
    : tray === "queue" ? (routing != null ? `Route item #${routing}` : "Queue")
    : tray === "proposals" ? "Proposals" : "";
  const reservoir = html`
    <${Reservoir} open=${tray} title=${reservoirTitle} onClose=${() => { setRouting(null); setTray(null); }}
      back=${tray === "queue" && routing != null && html`<button class="button button-sm" type="button" onClick=${() => setRouting(null)}>Back</button>`}>
      ${tray === "workstreams" && html`
        <${ListRow} rowKey="front" icon="reply" label="Front" current=${activeTarget == null}
          context=${`Lead${modelAgent ? ` · ${agentWords(modelAgent)}` : ""} · ${plural(frontMessages.length, "message")}`}
          openLabel="Message the lead in Front" onClick=${() => openTarget(null)} />
        ${workstreams.map((ws) => html`
          <${ListRow} key=${ws.id} rowKey=${`workstream-${ws.id}`} icon="streams" tone=${workstreamTone(ws.state)}
            label=${ws.title} id=${ws.id} current=${activeTarget === ws.id} time=${ago(Date.now() - (ws.updated_ms ?? Date.now()))}
            context=${`${workstreamStateWord(ws.state)} · ${agentWords(ws.agent)}${ws.privacy === "private" ? " · private" : ""}`}
            openLabel=${`Open workstream #${ws.id}: ${ws.title}`} onClick=${() => openTarget(ws.id)} />`)}
      `}
      ${tray === "queue" && routing != null && html`
        ${workstreams.map((ws) => html`
          <${ListRow} key=${ws.id} rowKey=${`route-${ws.id}`} icon="streams" tone=${workstreamTone(ws.state)}
            label=${ws.title} id=${ws.id} context=${`${workstreamStateWord(ws.state)} · ${agentWords(ws.agent)}`}
            openLabel=${`Route item to workstream #${ws.id}: ${ws.title}`}
            onClick=${async () => { const answer = await run(`items/${routing}/route`, { workstream: ws.id }); if (answer) setRouting(null); }} />`)}
        ${workstreams.length === 0 && html`<li class="need"><span class="row-main"><span class="row-context">No workstream exists yet. Message the lead in Front to start one.</span></span></li>`}
      `}
      ${tray === "queue" && routing == null && html`
        ${items.map((item) => {
          const placement = item.placement?.kind;
          const actions = can("task_act") && html`
            ${placement === "backlog" && workstreams.length > 0 && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => setRouting(item.id)}>Route</button>`}
            ${placement === "queued" && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => run(`items/${item.id}/backlog`, {})}>Backlog</button>`}
            <button class="icon-button" type="button" data-tone=${item.pinned ? "accent" : null} aria-pressed=${Boolean(item.pinned)}
              aria-label=${item.pinned ? `Unpin item #${item.id}` : `Pin item #${item.id}`} title=${item.pinned ? "Unpin" : "Pin"}
              disabled=${busy} onClick=${() => run(`items/${item.id}/pin`, { pinned: !item.pinned })}><${Icon} name="pin" /></button>`;
          return html`
            <${ListRow} key=${item.id} rowKey=${`item-${item.id}`} icon="inbox" label=${item.title || `Item #${item.id}`} id=${item.id}
              time=${ago(Date.now() - item.updated_ms)}
              context=${`${placementWord(item.placement)}${item.source ? ` · ${stateWord(item.source)}` : ""}`}
              actions=${actions} />`;
        })}
        ${items.length === 0 && html`<li class="need"><span class="row-main"><span class="row-context">Nothing is waiting in the queue.</span></span></li>`}
      `}
      ${tray === "proposals" && html`
        ${proposals.map((proposal) => {
          const actions = can("task_act") && html`
            ${proposal.state === "ready" && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => onProposalAction(proposal.id, "land", { target: "main" })}>Land</button>`}
            ${proposal.state === "pending_review" && html`
              <button class="button button-sm" type="button" disabled=${busy} onClick=${() => onProposalAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: true })}>Accept</button>
              <button class="button button-sm" type="button" disabled=${busy} onClick=${() => onProposalAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: false })}>Reject</button>`}`;
          return html`
            <${ListRow} key=${proposal.id} rowKey=${`proposal-row-${proposal.id}`} icon="land" tone=${needsProposal(proposal) ? "attention" : null}
              label=${proposal.title || `Proposal #${proposal.id}`} id=${proposal.id}
              context=${`${proposalStateWord(proposal.state)} · workstream #${proposal.workstream}${proposal.commits ? ` · ${plural(proposal.commits, "commit")}` : ""}`}
              openLabel=${`Open proposal #${proposal.id} details`}
              onClick=${() => { setOpenedProposal(proposal.id); setTray(null); }} actions=${actions} />`;
        })}
        ${proposals.length === 0 && html`<li class="need"><span class="row-main"><span class="row-context">No proposals yet.</span></span></li>`}
      `}
    </${Reservoir}>`;

  const pills = html`<${Pills} counts=${counts} open=${tray} onToggle=${toggleTray} />`;
  const draw = (row, isNew) => row.kind === "proposal"
    ? html`<${ProposalCard} key=${row.key} proposal=${row.proposal} busy=${busy} onOpen=${(id) => { setOpenedProposal(id); }}
        onAction=${(id, action, body) => onProposalAction(id, action, body)} />`
    : html`<${MessageBubble} key=${row.key} row=${row} isNew=${isNew} relative=${relative} />`;
  const activeBatch = selected?.batches?.find((batch) => !batch.done) ?? null;
  const opened = openedProposal != null ? proposals.find((proposal) => proposal.id === openedProposal) ?? null : null;

  return html`
    <div class="page manager">
      <header class="bar">
        <${Back} fallback="#/" />
        <div class="bar-title">
          <span class="bar-name"><span class="bar-label">${headerTitle(projectName, selected)}</span>${selected?.privacy === "private" && html`<${PrivateMark} />`}</span>
          <span class="bar-line">
            <span class="bar-projects">${selected ? selected.title : "Front · Lead"}</span>
            ${stateText && html`<span class="bar-state" data-tone=${tone} key=${`${stateText}-${selected?.state ?? ""}`} aria-busy=${tone === "working" ? "true" : null}>${tone === "working" && html`<span class="pulse" aria-hidden="true"></span>`}${stateText}</span>`}
            ${modelAgent && html`<span class="bar-model" title="Model">${agentWords(modelAgent)}</span>`}
          </span>
        </div>
        <div class="bar-tools">
          <${MoreMenu}>
            <a role="menuitem" href=${`#/p/${project}/sessions`}>Sessions</a>
            ${shows("files") && can("files_read") && html`<a role="menuitem" href=${`#/p/${project}/files`}>Files</a>`}
          </${MoreMenu}>
        </div>
      </header>
      <div class="chat">
        <div class="log-wrap">
          <div class="log" ref=${logRef} onScroll=${scrolled} role="log"
            aria-label=${`Conversation with ${selected ? `workstream #${selected.id}` : "the lead"}`} tabindex="0">
            ${!ready && html`<${Loading} />`}
            ${ready && timeline.rows.length === 0 && html`
              <p class="empty">${selected
                ? "No messages in this workstream yet. Send a message to queue it for the worker."
                : "No messages yet. Ask the lead a question or describe the work; it routes requests to workstreams."}</p>`}
            ${earlier}
            ${withNewLine(recent, firstNew, draw)}
            ${activeTarget != null && activeBatch && html`
              <div class="working" role="status" aria-busy="true">
                <span class="pulse" aria-hidden="true"></span>
                <span class="working-activity">Batch #${activeBatch.id} · working</span>
              </div>`}
            ${activeTarget == null && activeWs && html`
              <div role="status" aria-busy="true">
                <button class="replying" type="button" onClick=${() => openTarget(activeWs.id)}
                  aria-label=${`Workstream #${activeWs.id} ${activeWs.title} is working: open it`}>
                  <span class="pulse" aria-hidden="true"></span>
                  <span class="replying-words">#${activeWs.id} ${activeWs.title} · working</span>
                  <span aria-hidden="true">›</span>
                </button>
              </div>`}
          </div>
          ${away && html`<${JumpButton} unread=${unread} onClick=${toEnd} />`}
        </div>
        ${failure && html`<p class="error chat-error" role="alert">${failure}</p>`}
        ${!can("task_act") && reservoir}
        ${!can("task_act") && pills && html`<div class="pill-bar">${pills}</div>`}
        ${can("task_act") && html`
          <${WorkstreamComposer} key=${`${project}/${activeTarget ?? "front"}`} project=${project} target=${activeTarget}
            pills=${pills} tray=${reservoir} reply=${reply} onUnquote=${() => setReply(null)}
            onSent=${(answer) => { if (answer?.state) setData(answer.state); toEnd(); }} />`}
      </div>
      ${menu}
      ${opened && html`<${ProposalSheet} key=${opened.id} proposal=${opened} busy=${busy}
        onClose=${() => setOpenedProposal(null)} onAction=${(id, action, body) => onProposalAction(id, action, body)} />`}
    </div>`;
}

// The Home chat list: one project row each with the newest message preview, activity time and
// the same trays the chat composer uses; server summaries keep it to one small reply.
function ProjectRow({ summary, project, now }) {
  const name = summary?.name ?? project.name;
  const last = summary?.last_message ?? null;
  const lastAt = summary?.last_at_ms ?? 0;
  const preview = !summary
    ? "Reading…"
    : summary.active != null
      ? `Working in #${summary.active}${summary.active_title ? ` ${summary.active_title}` : ""}`
      : last
        ? `${authorName(last.author)}: ${last.body}`
        : summary.workstreams || summary.queue
          ? [summary.workstreams && plural(summary.workstreams, "workstream"), summary.queue && plural(summary.queue, "queued item")].filter(Boolean).join(" · ")
          : "No messages yet";
  const needs = summary?.proposals ?? 0;
  const working = summary?.active != null;
  const queue = summary?.queue ?? 0;
  return html`
    <li class="row">
      <a class="row-link list-row home-row" href=${`#/w/${project.id}`} aria-label=${`${name}: ${preview}`}>
        <span class="row-main">
          <span class="row-head">
            <span class="row-work">
              ${working && html`<span class="news-mark" role="img" aria-label="Working"></span>`}
              <span class="row-label" data-tone=${needs > 0 ? "accent" : null}>
                <span class="row-name">${name}</span>
                ${needs > 0 && html`<span class="visually-hidden">, ${plural(needs, "proposal")} need${needs === 1 ? "s" : ""} you</span>`}
              </span>
            </span>
            ${(working || needs > 0 || queue > 0) && html`
              <span class="trays">
                ${working && html`<span class="tray" data-kind="work" data-tone="working" role="img" aria-label="A workstream is working"><${Icon} name="working" /><span class="tray-count">1</span></span>`}
                ${needs > 0 && html`<span class="tray" data-kind="you" data-tone="attention" role="img" aria-label=${`${plural(needs, "proposal")} need${needs === 1 ? "s" : ""} you`}><${Icon} name="land" /><span class="tray-count">${needs}</span></span>`}
                ${queue > 0 && html`<span class="tray" data-kind="queue" role="img" aria-label=${plural(queue, "open queue item")}><${Icon} name="inbox" /><span class="tray-count">${queue}</span></span>`}
              </span>`}
            ${lastAt > 0 && html`<span class="time">${ago(now - lastAt)}</span>`}
          </span>
          <span class="row-context">${preview}</span>
        </span>
      </a>
    </li>`;
}

/** Unified Home: one project row each, in the chat list's two-line row design. */
export function WorkstreamHome({ rail }) {
  const store = useStore();
  const now = useNow(true, 60_000);
  const [summaries, setSummaries] = useState(/** @type {Map<number, any> | null} */ (null));
  const [failure, setFailure] = useState("");
  useEffect(() => {
    if (!store.daemon || !can("task_view")) return undefined;
    let live = true;
    let timer;
    const tick = async () => {
      try {
        const answer = await api("api/workstreams");
        if (!live) return;
        setSummaries(new Map(answer.projects.map((summary) => [summary.project, summary])));
        setFailure("");
      } catch (error) {
        if (!live) return;
        setFailure(messageOf(error));
      }
      if (live) timer = setTimeout(tick, 15000);
    };
    tick();
    return () => { live = false; clearTimeout(timer); };
  }, [store.daemon, store.projects.length]);

  let body;
  if (!store.daemon) body = html`<p class="empty">wsx is not running on the host.</p>`;
  else if (!store.loaded) body = html`<${Loading} />`;
  else if (!store.projects.length) body = html`<p class="empty">wsx manages no project that this site may reach.</p>`;
  else body = html`
    <ul class="rows home-rows list" aria-label="Projects">
      ${store.projects.map((project) => html`
        <${ProjectRow} key=${project.id} project=${project} summary=${summaries?.get(project.id) ?? null} now=${now} />`)}
    </ul>`;
  return html`
    <div class="page">
      <div class="home-top">${!rail && html`<h1 class="title">Home</h1>`}</div>
      <div class="scroll">
        ${failure && html`<p class="error empty" role="alert">${failure}</p>`}
        ${body}
      </div>
    </div>`;
}
