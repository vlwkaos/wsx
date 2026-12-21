// Unified project workstream screen: Front and chats use the chat design system (bubbles,
// composer, attachments, replies, mention picker, model picker and their lists over the
// composer), with proposals carried as cards and sheets and archived chats kept out of the way.
import { api, messageOf, resolve } from "./api.js";
import { ago, clock, elapsed, html, Icon, keepIn, Loading, plural, readMap, useFlip, useFollowEnd, useMemo, useNow, useEffect, useRef, useState } from "./lib.js";
import { can, replaceHash, sessionLink, shows, touch, useStore } from "./store.js";
import { Back, MoreMenu, PrivateMark, toast, useOverlay } from "./ui.js";
import { Markdown } from "./markdown.js";
import { Attachments, ComposerBox, Frame, JumpButton, Suggestions, grow, runs, useDraft, useListKeys, useRecent } from "./chat.js";
import { Quote, useReply } from "./reply.js";
import { useKey } from "./interact.js";

const DRAFTS_KEY = "wsx-workstream-drafts";
const DAY_MS = 24 * 60 * 60 * 1000;
const RECENT_CHAT_MS = 14 * DAY_MS;
const QUIET_PROJECT_MS = 14 * DAY_MS;
const RECENT_CHATS = 8;

// Every project's lead and chat speaker keeps one of the theme's five peer colors by its id, so
// nearby projects/chats differ; the owner's accent stays the owner's (docs/web-themes.md).
const PEER_COLORS = 5;
const leadColor = (value) => {
  if (typeof value === "number") return value % PEER_COLORS + 1;
  let hash = 0;
  for (const char of String(value ?? "")) hash = (hash * 31 + (char.codePointAt(0) ?? 0)) >>> 0;
  return hash % PEER_COLORS + 1;
};

const stateWord = (state) => String(state ?? "").replaceAll("_", " ");
const workstreamStateWord = (state) => ({
  active: "Working",
  queued: "Queued",
  waiting_owner: "Waiting for you",
  idle: "Idle",
  parked: "Idle",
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

const peerLabel = (label) => {
  const raw = String(label ?? "").trim();
  if (!raw) return "Another chat";
  if (raw === "events") return "Background";
  if (raw === "recap") return "Recap";
  const [kind, ...rest] = raw.split(":");
  const name = rest.join(":");
  const words = { chat: "Chat", "chat-reply": "Reply", manager: "Lead", "manager-reply": "Lead reply" };
  return name ? `${words[kind] ?? kind} · ${name}` : raw;
};
const authorName = (author, labels, _projectName = "Front") => {
  switch (author?.kind) {
    case "owner": return "You";
    case "lead": return "Front";
    case "worker": return labels?.get(author.workstream) || `Chat #${author.workstream}`;
    case "peer": return peerLabel(author.label);
    case "shared_private": return `Shared from ${labels?.get(author.workstream) ?? `#${author.workstream}`}`;
    default: return "wsx";
  }
};
/**
 * @param {number} project
 * @param {Map<number, string> | null | undefined} labels
 * @param {any} author
 * @returns {number | null}
 */
const authorColor = (project, labels, author) => {
  if (!author || author.kind === "owner") return null;
  switch (author.kind) {
    case "lead": return leadColor(project);
    case "worker": return leadColor(author.workstream);
    case "peer": {
      const raw = String(author.label ?? "");
      if (raw === "Front" || raw === "manager" || raw.startsWith("manager:")) return leadColor(project);
      const title = raw.startsWith("Chat · ") ? raw.slice(7) : raw;
      for (const [id, label] of labels ?? []) if (label === title) return leadColor(id);
      return leadColor(raw || "chat");
    }
    default: return null;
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
const modelName = (agent) => !agent?.model ? "" : String(agent.model).split("/").at(-1);
const agentWords = (agent) => !agent?.model ? ""
  : `${modelName(agent)}${agent.effort ? ` ${agent.effort}` : ""}`;
const modelShort = (agent) => modelName(agent);
const firstLine = (text, limit = 160) => {
  const line = String(text ?? "").split(/\r?\n/).map((part) => part.trim()).find(Boolean) ?? "";
  return line.length > limit ? `${line.slice(0, limit - 1)}…` : line;
};
const isOpenProposal = (proposal) => ["ready", "pending_review", "pr_open"].includes(proposal?.state);
const needsProposal = (proposal) => ["ready", "pending_review"].includes(proposal?.state);
const relativeFor = (project) => (href) => {
  if (href.startsWith("files/")) return shows("files") && can("files_read") ? `#/p/${project}/files/${href.slice(6)}` : null;
  const session = /^session\/(\d+)$/.exec(href);
  return session ? sessionLink({ id: Number(session[1]), agent: {} }) : null;
};
const chatTitle = (ws, latestProposal) => {
  const title = String(ws?.title ?? "").trim();
  if (title && !/^Task #\d+$/i.test(title)) return title;
  const proposalTitle = String(latestProposal?.title ?? "").trim();
  return proposalTitle || title || `Chat #${ws?.id ?? "?"}`;
};
const latestProposalByWorkstream = (proposals = []) => {
  const map = new Map();
  for (const proposal of proposals) {
    if (!proposal?.title) continue;
    const current = map.get(proposal.workstream);
    if (!current || (proposal.id ?? 0) > (current.id ?? 0)) map.set(proposal.workstream, proposal);
  }
  return map;
};
const isNoise = (author, kind) => kind === "notice" || author?.kind === "system" || (author?.kind === "peer" && author?.label === "events");
const foldText = (text, limit = 900) => {
  const clean = String(text ?? "").trim();
  if (clean.length <= limit) return { head: clean, rest: "" };
  const parts = clean.split(/\n\s*\n/);
  if (parts.length < 2) return { head: clean, rest: "" };
  let head = parts[0];
  let at = 1;
  while (at < parts.length && head.length < Math.floor(limit / 3)) {
    head += `\n\n${parts[at]}`;
    at += 1;
  }
  if (head.length >= clean.length) return { head: clean, rest: "" };
  return { head, rest: parts.slice(at).join("\n\n") };
};

// The chat list's date order helper: a chat is recent when it works, waits, has an open proposal or
// item, or changed in the last two weeks. Everything else stays in the archive.
const isRecentChat = (ws, now, liveIds) => liveIds.has(ws.id)
  || !["parked"].includes(ws.state)
  || (ws.updated_ms ?? 0) > now - RECENT_CHAT_MS;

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

function Pills({ proposals, routines, open, onToggle }) {
  const pills = [];
  if (proposals > 0) {
    pills.push({ key: "proposals", icon: "land", count: proposals, label: "Proposals", tone: "attention",
      words: `${plural(proposals, "proposal")} need${proposals === 1 ? "s" : ""} you` });
  }
  const counts = routines?.counts;
  if ((counts?.total ?? 0) > 0) {
    const tone = counts.failed ? "danger" : counts.found ? "attention" : null;
    const words = counts.failed ? `${counts.on} of ${counts.total} routines on, ${counts.failed} failed`
      : counts.found ? `${counts.on} of ${counts.total} routines on, ${counts.found} found something`
      : `${counts.on} of ${counts.total} routines on`;
    pills.push({ key: "routines", icon: "routines", count: counts.on, label: "Routines", tone, words });
  }
  if (!pills.length) return null;
  return html`
    <div class="pills" role="group" aria-label="Proposals and routines">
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

function FoldMarkdown({ text, files, relative, limit = 1200, prose = true }) {
  const { head, rest } = foldText(text, limit);
  if (!head) return null;
  return html`
    <${Markdown} text=${head} files=${files} relative=${relative} prose=${prose} />
    ${rest && html`
      <details class="message-more">
        <summary><${Icon} name="chevron" /><span>Details</span></summary>
        <div class="message-more-body"><${Markdown} text=${rest} files=${files} relative=${relative} prose=${prose} /></div>
      </details>`}`;
}

// A message of the unified conversation as the chat design system draws it: owner on the right,
// the lead and chats on the left, grouped runs with one author line and one time, markdown for
// replies, long updates folded behind Details, attachments and a quote when it replies.
function MessageBubble({ row, isNew, relative, onRetry }) {
  const out = row.owner;
  const quote = row.reply_to && row.quoteLine
    ? html`<${Quote} quote=${row.quoteLine} id=${row.message.id === row.reply_to.id ? null : row.reply_to.id} />`
    : null;
  const body = out
    ? html`<div class="bubble-body" id=${`bubble-${row.key}`}>${quote}${row.text && html`<p class="prose">${row.text}</p>`}</div>`
    : html`<div class="bubble-body" id=${`bubble-${row.key}`}>${quote}
        ${row.rest
          ? html`<${Markdown} text=${row.head} files=${row.attachments} relative=${relative} prose />
              <details class="message-more">
                <summary><${Icon} name="chevron" /><span>Details</span></summary>
                <div class="message-more-body"><${Markdown} text=${row.rest} files=${row.attachments} relative=${relative} prose /></div>
              </details>`
          : html`<${Markdown} text=${row.head} files=${row.attachments} relative=${relative} prose />`}
      </div>`;
  const quoteLine = firstLine(row.text);
  const attrs = {
    "data-key": row.key,
    "data-id": row.message.id,
    "data-at": row.at,
    "data-in": out ? null : "",
    "data-fresh": isNew ? "" : null,
    "data-quote": quoteLine || null,
    "data-peer": !out ? row.color ?? null : null,
    "aria-label": `${out ? "You" : row.name}, ${clock(row.at)}${row.status ? `, ${row.status}` : ""}`,
  };
  const author = !out && row.first
    ? html`<p class="bubble-author" aria-hidden="true" data-role=${row.role ?? null}>${row.name}</p>`
    : null;
  return html`
    <${Frame} key=${row.key} side=${out ? "out" : "in"} speaker=${row.speaker}
      first=${row.first} last=${row.last} time=${clock(row.at)} attrs=${attrs}
      author=${author} head=${row.status ? html`<p class="bubble-tag">${row.status}</p>` : null}>
      ${body}
      ${row.lead_error && onRetry && can("task_act") && html`<div class="bubble-actions"><button class="button button-sm" type="button" onClick=${() => onRetry(row.message.id)}>Retry</button></div>`}
      ${(row.attachments ?? []).filter((a) => a.expired).map((a) => html`<p class="note" key=${a.hash}>attachment expired</p>`)}
      <${Attachments} files=${(row.attachments ?? []).filter((a) => !a.expired)} />
    <//>`;
}

// Background events and system notices, grouped so a busy project reads as one quiet line
// instead of hundreds of bubbles.
function ActivityRow({ row }) {
  const items = row.items;
  if (items.length === 1) {
    return html`<div class="activity-single" data-key=${row.key} data-at=${row.at}>
      <p class="status-line"><b>${items[0].name}</b> ${items[0].text}</p>
    </div>`;
  }
  const latest = items.at(-1);
  return html`
    <details class="fold activity-fold" data-key=${row.key} data-at=${row.at}>
      <summary class="fold-toggle activity-summary">
        <span class="fold-count">${plural(items.length, "update")}</span>
        <span class="activity-latest">${latest.name} · ${firstLine(latest.text)}</span>
      </summary>
      <div class="activity-list">
        ${items.map((item) => html`<p key=${item.key} class="status-line"><b>${item.name}</b> ${item.text}</p>`)}
      </div>
    </details>`;
}

const Dots = () => html`<span class="typing-dots" aria-hidden="true"><span class="typing-dot"></span><span class="typing-dot"></span><span class="typing-dot"></span></span>`;

function TypingBubble({ name, line, role = null, peer = null }) {
  return html`
    <div class="bubble" data-side="in" data-speaker="manager" data-peer=${peer} data-first="" data-last="" role="status" aria-busy="true" data-key="typing">
      <p class="bubble-author" aria-hidden="true" data-role=${role}>${name}</p>
      <div class="bubble-box typing">
        <span class="visually-hidden">${name} is working</span>
        ${line && html`<span class="typing-line">${line}</span>`}
        <${Dots} />
      </div>
    </div>`;
}

// A proposal produced by a workstream batch: a card in its conversation, with the decision
// actions where the owner reads it and a sheet for the full details.
function ProposalCard({ proposal, busy, labels, onOpen, onAction }) {
  const needs = needsProposal(proposal);
  const state = proposal.state;
  const chat = labels?.get(proposal.workstream) ?? `Chat #${proposal.workstream}`;
  const facts = [
    `from ${chat}`,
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
        ${proposal.summary && html`<${FoldMarkdown} text=${proposal.summary} limit=${420} />`}
        ${facts && html`<p class="note">${facts}</p>`}
      </div>
      <div class="bubble-actions">
        <button class="button button-sm" type="button" onClick=${() => onOpen(proposal.id)}>Details</button>
        ${state === "failed" && html`<button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => onAction(proposal.id, "retry", {})}>Retry</button>`}
        ${state === "ready" && html`<button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => onAction(proposal.id, "land", { target: "main" })}>Land</button>`}
        ${state === "pending_review" && html`
          <button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => onAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: true })}>Accept</button>
          <button class="button button-sm" type="button" disabled=${busy || !can("task_act")} onClick=${() => onAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: false })}>Reject</button>`}
        ${state === "pr_open" && proposal.pr_url && html`<a class="link-action" href=${proposal.pr_url} target="_blank" rel="noreferrer">Open PR</a>`}
      </div>
    </${Frame}>`;
}

const evidenceHref = (item, project = null, proposal = null, index = null) => {
  if (item?.url) return resolve(item.url);
  const raw = String(item?.path ?? "");
  if (/^https?:/.test(raw)) return raw;
  if (/^(\/|media\/|api\/)/.test(raw)) return resolve(raw);
  if (item?.kind === "command") return null;
  if (project != null && proposal != null && index != null && raw) {
    return resolve(`api/workstreams/${project}/proposals/${proposal}/evidence/${index}`);
  }
  return null;
};

function Evidence({ items, project = null, proposal = null }) {
  if (!items?.length) return null;
  const entries = items.map((item, index) => ({ item, index }));
  const shots = entries
    .filter(({ item }) => item.kind === "image" || item.kind === "video")
    .map((entry) => ({ ...entry, href: evidenceHref(entry.item, project, proposal, entry.index) }))
    .filter((entry) => entry.href);
  const others = entries.filter((entry) => !shots.some((shot) => shot.index === entry.index));
  return html`
    ${shots.length > 0 && html`
      <div class="check-strip" data-gallery>
        ${shots.map(({ item, href, index }) => html`
          <span class="check-capture" key=${index}>
            ${item.kind === "video"
              ? html`<video class="check-frame" controls src=${href} aria-label=${item.caption || "Evidence video"}></video>`
              : html`<a href=${href} data-view aria-label=${item.caption || "Evidence image"}><img class="check-frame" src=${href} alt=${item.caption || ""} loading="lazy" /></a>`}
            ${item.caption && html`<span class="visually-hidden">${item.caption}</span>`}
          </span>`)}
      </div>`}
    ${others.length > 0 && html`
      <ul class="report-list">
        ${others.map(({ item, index }) => {
          const href = evidenceHref(item, project, proposal, index);
          return html`<li key=${index}><span>${item.caption || item.path}</span>${href && html` <a class="link-action" href=${href} target="_blank" rel="noreferrer">Open</a>`}</li>`;
        })}
      </ul>`}`;
}

// The detail sheet over a conversation: full proposal summary, checks, files, evidence and the
// pending knowledge, using the existing task-sheet geometry and type scale.
function ProposalSheet({ proposal, busy, labels, project, onClose, onAction }) {
  const dialog = useRef();
  const { close, cancel } = useOverlay(dialog, onClose);
  const checks = proposal.checks ?? [];
  const failed = checks.filter((check) => check.exit !== 0);
  const checksLine = checks.length ? `${checks.length - failed.length} of ${checks.length} passed` : "";
  const facts = [
    `from ${labels?.get(proposal.workstream) ?? `Chat #${proposal.workstream}`}`,
    proposal.branch && `branch ${proposal.branch}`,
    proposal.base && `base ${proposal.base}`,
    proposal.commits ? plural(proposal.commits, "commit") : "",
    proposal.paths?.length ? plural(proposal.paths.length, "file") : "",
  ].filter(Boolean).join(" · ");
  return html`
    <dialog class="task-sheet" ref=${dialog} aria-label=${`Proposal #${proposal.id}`}
      onCancel=${cancel}
      onClick=${(/** @type {any} */ event) => { if (event.target === dialog.current) close(); }}>
      <div class="task-sheet-top"><span class="sheet-grip" aria-hidden="true"></span></div>
      <div class="page task-page">
        <header class="bar">
          <button class="icon-button" type="button" aria-label="Back to the conversation" onClick=${close}><${Icon} name="back" /></button>
          <div class="bar-title">
            <span class="bar-name"><span class="bar-label">${proposal.title || `Proposal #${proposal.id}`}</span></span>
            <span class="bar-line">
              <span class="bar-projects">Proposal #${proposal.id} · ${proposalStateWord(proposal.state)}</span>
            </span>
          </div>
        </header>
        <div class="scroll task-body">
          ${facts && html`<p class="note">${facts}</p>`}
          ${proposal.state === "failed" && can("task_act") && html`
            <div class="actions" role="group" aria-label="Proposal actions">
              <button class="button button-sm" type="button" disabled=${busy} onClick=${() => onAction(proposal.id, "retry", {})}>Retry batch</button>
            </div>`}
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
          ${proposal.evidence?.length > 0 && html`
            <section class="task-section" aria-label="Evidence">
              <h2 class="task-heading">Evidence</h2>
              <${Evidence} items=${proposal.evidence} project=${project} proposal=${proposal.id} />
            </section>`}
          ${proposal.paths?.length > 0 && html`
            <section class="task-section" aria-label="Files">
              <h2 class="task-heading">Files</h2>
              <ul class="report-list">
                ${proposal.paths.map((path) => html`<li key=${path}><span class="path">${path}</span></li>`)}
              </ul>
            </section>`}
          ${proposal.skills_read?.length > 0 && html`
            <section class="task-section" aria-label="Skills read">
              <h2 class="task-heading">Skills read</h2>
              <ul class="report-list">
                ${proposal.skills_read.map((name, index) => html`<li key=${index}><span>${name}</span></li>`)}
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

// A compact model chooser shared by New chat and the model sheet: the presets, configured agents
// and an optional custom adapter/model pair.
function ModelChoice({ models, value, onChange }) {
  const options = [
    ...(models?.presets ?? []),
    ...(models?.configured ?? []),
  ];
  const picked = value?.adapter && value?.model ? `${value.adapter}/${value.model}` : "";
  return html`
    <div class="model-list" role="group" aria-label="Model">
      ${options.map((option) => {
        const key = `${option.adapter}/${option.model}`;
        return html`
          <button key=${key} class="model-option" type="button" aria-pressed=${picked === key}
            onClick=${() => onChange({ adapter: option.adapter, model: option.model, effort: value?.effort ?? "" })}>
            <span class="model-option-top"><span>${option.label}</span><span class="muted">${option.hint}</span></span>
            <span class="model-option-model">${key}</span>
          </button>`;
      })}
    </div>`;
}

function CustomModelFields({ value, onChange }) {
  const set = (patch) => onChange({ ...value, ...patch });
  return html`
    <label class="field">Adapter
      <input class="input" type="text" value=${value?.adapter ?? ""} placeholder="pi, claude or opencode" autocomplete="off" spellcheck=${false}
        onInput=${(event) => set({ adapter: event.target.value.trim() })} />
    </label>
    <label class="field">Model
      <input class="input" type="text" value=${value?.model ?? ""} placeholder="opencode-go/deepseek-v4.1-flash" autocomplete="off" spellcheck=${false}
        onInput=${(event) => set({ model: event.target.value.trim() })} />
    </label>
    <label class="field">Effort
      <input class="input" type="text" value=${value?.effort ?? ""} placeholder="high" autocomplete="off" spellcheck=${false}
        onInput=${(event) => set({ effort: event.target.value.trim() })} />
    </label>`;
}

function NewChatDialog({ project, defaultAgent, onClose, onCreated }) {
  const dialog = useRef();
  const field = useRef();
  const { close, cancel } = useOverlay(dialog, onClose);
  const [models, setModels] = useState(/** @type {any} */ (null));
  const [title, setTitle] = useState("");
  const [goal, setGoal] = useState("");
  const [choice, setChoice] = useState(/** @type {{ adapter?: string, model?: string, effort?: string }} */ (defaultAgent ? { adapter: defaultAgent.adapter, model: defaultAgent.model, effort: defaultAgent.effort ?? "" } : {}));
  const [custom, setCustom] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    api(`api/workstreams/${project}/models`).then((answer) => setModels(answer), () => setModels({ presets: [], configured: [] }));
  }, [project]);
  useEffect(() => { field.current?.focus(); }, []);
  const submit = async (event) => {
    event.preventDefault();
    if (!title.trim()) {
      setError("A title names this chat.");
      field.current?.focus();
      return;
    }
    if (custom && (!choice.adapter || !choice.model)) {
      setError("A custom model needs both adapter and model.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const picked = custom ? choice : choice.adapter && choice.model ? choice : null;
      const answer = await api(`api/workstreams/${project}/workstreams`, {
        method: "POST",
        json: {
          title: title.trim(),
          goal: goal.trim(),
          ...(picked ? { adapter: picked.adapter, model: picked.model, ...(picked.effort ? { effort: picked.effort } : {}) } : {}),
        },
      });
      await close();
      onCreated(answer);
    } catch (failure) {
      setError(messageOf(failure));
      setBusy(false);
    }
  };
  return html`
    <dialog class="sheet" ref=${dialog} aria-labelledby="new-chat-title" onCancel=${cancel} onClose=${close}>
      <form class="dialog-form" onSubmit=${submit} noValidate>
        <h2 class="sheet-title" id="new-chat-title">New chat</h2>
        <p class="note">A separate chat has its own goal, model and context. Mention another chat with @ in the composer.</p>
        <label class="field">Title
          <input class="input" type="text" ref=${field} value=${title} maxlength="160" placeholder="e.g. Rewrite billing flow"
            autocomplete="off" enterkeyhint="next" onInput=${(event) => setTitle(event.target.value)} />
        </label>
        <label class="field">Goal (optional)
          <input class="input" type="text" value=${goal} maxlength="4000" placeholder="What this chat is for"
            autocomplete="off" enterkeyhint="done" onInput=${(event) => setGoal(event.target.value)} />
        </label>
        <span class="field-label">Model</span>
        <p class="note">Default: ${agentWords(defaultAgent) || "project model"}</p>
        <${ModelChoice} models=${models} value=${choice} onChange=${setChoice} />
        <label class="check-row">
          <input type="checkbox" checked=${custom} onChange=${(event) => setCustom(event.target.checked)} />
          <span>Use a custom adapter and model</span>
        </label>
        ${custom && html`<div class="model-custom-fields"><${CustomModelFields} value=${choice} onChange=${setChoice} /></div>`}
        ${error && html`<p class="error" role="alert">${error}</p>`}
        <div class="actions sheet-actions">
          <button class="button" type="button" onClick=${() => close()}>Cancel</button>
          <button class="button button-primary" type="submit" disabled=${busy}>Create chat</button>
        </div>
      </form>
    </dialog>`;
}

function EpicDialog({ project, defaultAgent, onClose, onCreated }) {
  const dialog = useRef();
  const field = useRef();
  const { close, cancel } = useOverlay(dialog, onClose);
  const [models, setModels] = useState(/** @type {any} */ (null));
  const [title, setTitle] = useState("");
  const [goal, setGoal] = useState("");
  const [choice, setChoice] = useState(/** @type {{ adapter?: string, model?: string, effort?: string }} */ (defaultAgent ? { adapter: defaultAgent.adapter, model: defaultAgent.model, effort: defaultAgent.effort ?? "" } : {}));
  const [custom, setCustom] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    api(`api/workstreams/${project}/models`).then((answer) => setModels(answer), () => setModels({ presets: [], configured: [] }));
  }, [project]);
  useEffect(() => { field.current?.focus(); }, []);
  const submit = async (event) => {
    event.preventDefault();
    if (!title.trim()) {
      setError("A title names this epic.");
      field.current?.focus();
      return;
    }
    if (custom && (!choice.adapter || !choice.model)) {
      setError("A custom model needs both adapter and model.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const picked = custom ? choice : choice.adapter && choice.model ? choice : null;
      const answer = await api(`api/workstreams/${project}/companions`, {
        method: "POST",
        json: {
          title: title.trim(),
          goal: goal.trim(),
          ...(picked ? { adapter: picked.adapter, model: picked.model, ...(picked.effort ? { effort: picked.effort } : {}) } : {}),
        },
      });
      await close();
      onCreated(answer);
    } catch (failure) {
      setError(messageOf(failure));
      setBusy(false);
    }
  };
  return html`
    <dialog class="sheet" ref=${dialog} aria-labelledby="new-epic-title" onCancel=${cancel} onClose=${close}>
      <form class="dialog-form" onSubmit=${submit} noValidate>
        <h2 class="sheet-title" id="new-epic-title">New epic</h2>
        <p class="note">A separate conversation you hold by hand: its own context and its own queue of work chats. It shares the project's files and written memory, nothing live. Daily work stays in Front.</p>
        <label class="field">Title
          <input class="input" type="text" ref=${field} value=${title} maxlength="160" placeholder="e.g. Billing rewrite"
            autocomplete="off" enterkeyhint="next" onInput=${(event) => setTitle(event.target.value)} />
        </label>
        <label class="field">Goal (optional)
          <input class="input" type="text" value=${goal} maxlength="4000" placeholder="What this epic is for"
            autocomplete="off" enterkeyhint="done" onInput=${(event) => setGoal(event.target.value)} />
        </label>
        <span class="field-label">Model</span>
        <p class="note">Default: ${agentWords(defaultAgent) || "project model"}</p>
        <${ModelChoice} models=${models} value=${choice} onChange=${setChoice} />
        <label class="check-row">
          <input type="checkbox" checked=${custom} onChange=${(event) => setCustom(event.target.checked)} />
          <span>Use a custom adapter and model</span>
        </label>
        ${custom && html`<div class="model-custom-fields"><${CustomModelFields} value=${choice} onChange=${setChoice} /></div>`}
        ${error && html`<p class="error" role="alert">${error}</p>`}
        <div class="actions sheet-actions">
          <button class="button" type="button" onClick=${() => close()}>Cancel</button>
          <button class="button button-primary" type="submit" disabled=${busy}>Create epic</button>
        </div>
      </form>
    </dialog>`;
}

function ModelDialog({ project, target, companion = null, current, onClose, onApplied }) {
  const dialog = useRef();
  const { close, cancel } = useOverlay(dialog, onClose);
  const [models, setModels] = useState(/** @type {any} */ (null));
  const [choice, setChoice] = useState(/** @type {{ adapter?: string, model?: string, effort?: string }} */ ({ adapter: current?.adapter ?? "", model: current?.model ?? "", effort: current?.effort ?? "" }));
  const [custom, setCustom] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    api(`api/workstreams/${project}/models`).then((answer) => setModels(answer), () => setModels({ presets: [], configured: [] }));
  }, [project]);
  const [login, setLogin] = useState(/** @type {any} */ (null));
  useEffect(() => {
    if (login?.state !== "waiting") return undefined;
    const timer = setInterval(() => {
      api("api/harness/login/opencode").then((answer) => {
        setLogin(answer);
        if (answer?.state === "done") {
          api(`api/workstreams/${project}/models`).then((m) => setModels(m), () => {});
        }
      }, () => {});
    }, 2000);
    return () => clearInterval(timer);
  }, [login?.state, project]);
  const startLogin = async () => {
    try {
      setLogin(await api("api/harness/login/opencode", { method: "POST" }));
    } catch (failure) {
      setError(messageOf(failure));
    }
  };
  const apply = async (next) => {
    if (!next?.adapter || !next?.model) {
      setError("A model needs both adapter and model.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const answer = await api(`api/workstreams/${project}/model`, {
        method: "POST",
        json: {
          ...(target != null ? { workstream: target } : {}),
          ...(companion != null ? { companion } : {}),
          ...(companion != null ? { companion } : {}),
          adapter: next.adapter,
          model: next.model,
          ...(next.effort ? { effort: next.effort } : {}),
          view: target ?? undefined,
        },
      });
      await close();
      onApplied(answer);
    } catch (failure) {
      setError(messageOf(failure));
      setBusy(false);
    }
  };
  const picked = `${current?.adapter ?? ""}/${current?.model ?? ""}`;
  const options = [...(models?.presets ?? []), ...(models?.configured ?? [])];
  return html`
    <dialog class="sheet" ref=${dialog} aria-labelledby="model-title" onCancel=${cancel} onClose=${close}>
      <div class="dialog-form">
      <h2 class="sheet-title" id="model-title">Model</h2>
      <p class="note">${target == null ? "Front and the default for new chats." : "This chat only."}</p>
      <div class="model-list" role="group" aria-label="Model presets">
        ${options.map((option) => {
          const key = `${option.adapter}/${option.model}`;
          return html`
            <button key=${key} class="model-option" type="button" aria-pressed=${picked === key} disabled=${busy}
              onClick=${() => apply({ adapter: option.adapter, model: option.model, effort: current?.effort ?? "" })}>
              <span class="model-option-top"><span>${option.label}</span><span class="muted">${option.hint}</span></span>
              <span class="model-option-model">${key}</span>
            </button>`;
        })}
      </div>
      <div class="note">Sign-in: OpenCode can sign in here; Pi signs in with /login in a terminal (wsx picks it up); Claude signs in under its config dir in a terminal.</div>
      ${login?.state === "waiting" && html`<p class="note">Open ${login.url ? html`<a href=${login.url} target="_blank" rel="noreferrer">${login.url}</a>` : "the OpenCode link"}${login.code ? html` and enter <b>${login.code}</b>` : ""}, then wait here…</p>`}
      ${login?.state === "done" && html`<p class="note">Signed in to OpenCode.</p>`}
      ${login?.state === "failed" && html`<p class="error" role="alert">${login.error ?? "Sign-in failed."}</p>`}
      ${login?.state !== "waiting" && html`<div class="actions"><button class="button button-sm" type="button" onClick=${startLogin}>Sign in to OpenCode</button></div>`}
      ${login?.state === "waiting" && html`<div class="actions"><button class="button button-sm" type="button" onClick=${async () => { try { setLogin(await api("api/harness/login/opencode/cancel", { method: "POST" })); } catch {} }}>Cancel sign-in</button></div>`}
      <label class="check-row">
        <input type="checkbox" checked=${custom} onChange=${(event) => setCustom(event.target.checked)} />
        <span>Use a custom adapter and model</span>
      </label>
      ${custom && html`
        <div class="model-custom-fields"><${CustomModelFields} value=${choice} onChange=${setChoice} /></div>
        <div class="actions">
          <button class="button button-primary" type="button" disabled=${busy} onClick=${() => apply(choice)}>Apply custom model</button>
        </div>`}
      ${error && html`<p class="error" role="alert">${error}</p>`}
      <div class="actions sheet-actions">
        <button class="button" type="button" onClick=${() => close()}>Close</button>
      </div>
      </div>
    </dialog>`;
}

function routineTone(row) {
  if (!row.enabled) return null;
  if (row.running) return "working";
  if (row.last_status && !["succeeded", "running", "findings"].includes(row.last_status)) return "danger";
  if (row.last_status === "findings") return "attention";
  return "accent";
}
const scheduleWords = (trigger) => {
  const match = /^(\d{1,2}) (\d{1,2}) \* \* (\*|[0-7])$/.exec(trigger ?? "");
  if (!match || Number(match[1]) > 59 || Number(match[2]) > 23) return String(trigger ?? "").replace(/^event:/, "on ");
  const time = `${match[2].padStart(2, "0")}:${match[1].padStart(2, "0")}`;
  const days = ["Sundays", "Mondays", "Tuesdays", "Wednesdays", "Thursdays", "Fridays", "Saturdays"];
  return match[3] === "*" ? `daily ${time}` : `${days[Number(match[3]) % 7]} ${time}`;
};
const runWords = (row) => {
  if (row.running) return "running now";
  if (!row.last_status) return "never run";
  const status = { succeeded: "succeeded", findings: "found something", failed: "failed", spawn_failed: "did not start", cancelled: "cancelled", interrupted: "interrupted" }[row.last_status] ?? row.last_status;
  const exit = (row.last_status === "failed" || row.last_status === "findings") && row.last_exit != null ? ` (exit ${row.last_exit})` : "";
  const age = row.last_finished_epoch ? ` ${ago(Date.now() - row.last_finished_epoch * 1000)}` : "";
  return `${status}${exit}${age}`;
};

function RoutineRows({ routines, busy, onAct }) {
  if (routines?.error) return html`<li class="need"><span class="row-main"><span class="row-context">Routines unavailable: ${routines.error}</span></span></li>`;
  const rows = routines?.routines ?? [];
  if (!rows.length) return html`<li class="need"><span class="row-main"><span class="row-context">No routines for this project.</span></span></li>`;
  return rows.map((row) => {
    const actions = can("task_act") && html`
      <button class="icon-button need-action" type="button" title=${row.enabled ? "Turn off" : "Turn on"} aria-label=${`${row.enabled ? "Turn off" : "Turn on"}: ${row.name}`}
        disabled=${busy} onClick=${() => onAct(row.name, row.enabled ? "disable" : "enable")}><${Icon} name=${row.enabled ? "pause" : "play"} /></button>
      <button class="icon-button need-action" type="button" title="Run now" aria-label=${`Run now: ${row.name}`}
        disabled=${busy || row.running} onClick=${() => onAct(row.name, "run")}><${Icon} name="bolt" /></button>`;
    const where = `${scheduleWords(row.trigger)} · ${row.enabled ? "On" : "Off"} · ${runWords(row)}${row.agent ? ` · ${row.workstream != null ? `chat #${row.workstream}` : "Front"}` : ""}`;
    return html`
      <${ListRow} key=${row.name} rowKey=${`routine-${row.name}`} icon="routines" tone=${routineTone(row)}
        label=${row.name} context=${where} actions=${actions} />`;
  });
}

function ChatsDialog({ projectName, data, target, companion = null, companions = [], proposals, items, onOpen, onOpenCompanion, onNew, onNewEpic, onClose, run, busy }) {
  const dialog = useRef();
  const { close, cancel } = useOverlay(dialog, onClose);
  const [query, setQuery] = useState("");
  const [showArchive, setShowArchive] = useState(false);
  const [routing, setRouting] = useState(/** @type {number | null} */ (null));
  const now = Date.now();
  const latest = latestProposalByWorkstream(proposals);
  const titleOf = (ws) => chatTitle(ws, latest.get(ws.id));
  const workstreams = (data.workstreams ?? []).slice().sort((a, b) => (b.updated_ms ?? 0) - (a.updated_ms ?? 0));
  const liveIds = new Set();
  for (const item of items) {
    const placement = item.placement;
    if (placement?.kind === "queued" || placement?.kind === "in_batch") liveIds.add(placement.workstream);
  }
  for (const proposal of proposals) if (isOpenProposal(proposal)) liveIds.add(proposal.workstream);
  const recent = (() => {
    const interesting = workstreams.filter((ws) => isRecentChat(ws, now, liveIds));
    return (interesting.length ? interesting : workstreams.slice(0, 3)).slice(0, RECENT_CHATS);
  })();
  const recentIds = new Set(recent.map((ws) => ws.id));
  const archive = workstreams.filter((ws) => !recentIds.has(ws.id));
  const search = query.trim().toLowerCase();
  const matches = search
    ? workstreams.filter((ws) => `${titleOf(ws)} ${ws.id} ${ws.state} ${ws.goal ?? ""}`.toLowerCase().includes(search)).slice(0, 30)
    : null;
  const shown = search ? matches : recent;
  const routeOptions = workstreams.slice(0, 20);
  const row = (ws) => html`
    <${ListRow} key=${ws.id} rowKey=${`chat-${ws.id}`} icon="streams" tone=${workstreamTone(ws.state)}
      label=${titleOf(ws)} id=${ws.id}
      current=${target === ws.id} time=${ago(now - (ws.updated_ms ?? now))}
      context=${`${workstreamStateWord(ws.state)} · ${agentWords(ws.agent)}${ws.privacy === "private" ? " · private" : ""}`}
      openLabel=${`Open chat #${ws.id}: ${titleOf(ws)}`}
      onClick=${async () => { await close(); onOpen(ws.id); }} />`;
  const shownItems = companion != null
    ? items.filter((i) => i.owner_companion === companion)
    : target != null
      ? items.filter((i) => i.placement?.workstream === target)
      : items.filter((i) => !i.owner_companion);
  return html`
    <dialog class="task-sheet" ref=${dialog} aria-label="Chats" onCancel=${cancel}
      onClick=${(/** @type {any} */ event) => { if (event.target === dialog.current) close(); }}>
      <div class="task-sheet-top"><span class="sheet-grip" aria-hidden="true"></span></div>
      <div class="page task-page">
        <header class="bar">
          <button class="icon-button" type="button" aria-label="Back to the conversation" onClick=${() => close()}><${Icon} name="back" /></button>
          <div class="bar-title">
            <span class="bar-name"><span class="bar-label">Chats</span></span>
            <span class="bar-line"><span class="bar-projects">${projectName}</span></span>
          </div>
          <div class="bar-tools">
            <button class="button button-sm" type="button" onClick=${async () => { await close(); onNewEpic(); }}>New epic</button>
            <button class="button button-sm" type="button" onClick=${async () => { await close(); onNew(); }}>New chat</button>
          </div>
        </header>
        <div class="scroll task-body">
          <label class="field chats-search">Search chats
            <input class="input" type="search" value=${query} placeholder="Search chats" autocomplete="off" spellcheck=${false}
              onInput=${(event) => setQuery(event.target.value)} />
          </label>
          ${!search && companions.length > 0 && html`
            <h2 class="label chat-section-label">Epics</h2>
            <ul class="chat-list" aria-label="Epics">
              ${companions.map((c) => html`
                <${ListRow} key=${c.id} rowKey=${`companion-${c.id}`} icon="reply" label=${c.title} id=${c.id}
                  current=${companion === c.id} time=${ago(now - (c.updated_ms ?? now))}
                  context=${agentWords(c.agent)}
                  openLabel=${`Open epic ${c.title}`}
                  onClick=${async () => { await close(); onOpenCompanion(c.id); }} />`)}
            </ul>`}
          ${!search && html`
            <h2 class="label chat-section-label">Recent</h2>
            <ul class="chat-list" aria-label="Recent chats">
              <${ListRow} rowKey="front" icon="reply" label="Front" current=${target == null && companion == null}
                context=${agentWords(data.settings?.default_agent)}
                openLabel="Open Front" onClick=${async () => { await close(); onOpen(null); }} />
              ${shown.map(row)}
            </ul>
            ${archive.length > 0 && html`
              <button class="link-action chats-archive-toggle" type="button" aria-expanded=${showArchive} onClick=${() => setShowArchive(!showArchive)}>
                ${showArchive ? "Hide archived" : `Show archived · ${archive.length}`}
              </button>
              ${showArchive && html`
                <p class="note">Type in search to find any of the ${archive.length} older chats.</p>
                <ul class="chat-list" aria-label="Archived chats">
                  ${archive.slice(0, 30).map(row)}
                </ul>`}`}
            ${recent.length === 0 && html`<p class="note">No chats yet. Make one for a separate goal, or an epic to talk a big topic through.</p>`}
          `}
          ${search && html`
            <h2 class="label chat-section-label">${plural(shown.length, "match", "matches")}</h2>
            <ul class="chat-list" aria-label="Chat results">
              ${shown.length ? shown.map(row) : html`<li class="need"><span class="row-main"><span class="row-context">No chat matches “${query.trim()}”.</span></span></li>`}
            </ul>`}
          ${shownItems.length > 0 && html`
            <h2 class="label chat-section-label">Queue · ${shownItems.length}</h2>
            ${routing != null && html`
              <button class="link-action" type="button" onClick=${() => setRouting(null)}>Back to queue</button>
              <p class="note">Route item #${routing} to a recent chat.</p>
            `}
            <ul class="chat-list" aria-label=${routing != null ? "Chats to route to" : "Queue"}>
              ${routing != null
                ? routeOptions.map((ws) => html`
                    <${ListRow} key=${ws.id} rowKey=${`route-${ws.id}`} icon="streams" tone=${workstreamTone(ws.state)}
                      label=${titleOf(ws)} id=${ws.id}
                      context=${`${workstreamStateWord(ws.state)} · ${agentWords(ws.agent)}`}
                      onClick=${async () => { const answer = await run(`items/${routing}/route`, { workstream: ws.id }); if (answer) setRouting(null); }} />`)
                : shownItems.map((item) => {
                    const placement = item.placement?.kind;
                    const actions = can("task_act") && html`
                      ${placement === "backlog" && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => setRouting(item.id)}>Route</button>`}
                      ${placement === "queued" && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => run(`items/${item.id}/backlog`, {})}>Backlog</button>`}
                      <button class="icon-button" type="button" data-tone=${item.pinned ? "accent" : null} aria-pressed=${Boolean(item.pinned)}
                        aria-label=${item.pinned ? `Unpin item #${item.id}` : `Pin and elevate item #${item.id} for the next batch`} title=${item.pinned ? "Unpin" : "Pin · elevate next batch"}
                        disabled=${busy} onClick=${() => run(`items/${item.id}/pin`, { pinned: !item.pinned })}><${Icon} name="pin" /></button>`;
                    return html`
                      <${ListRow} key=${item.id} rowKey=${`item-${item.id}`} icon="inbox" label=${item.title || `Item #${item.id}`} id=${item.id}
                        time=${ago(now - item.updated_ms)}
                        context=${`${placementWord(item.placement)}${item.source ? ` · ${stateWord(item.source)}` : ""}`}
                        actions=${actions} />`;
                  })}
            </ul>`}
        </div>
      </div>
    </dialog>`;
}

// The composer of a unified conversation: draft kept per project/conversation, files uploaded
// into the site's media store and sent as attachment hashes, quotes above the field, @ mentions
// of another chat, Enter to send on a hardware keyboard, the pills over the field and the open
// reservoir as the card's top.
function WorkstreamComposer({ project, target, companion = null, chats, skills = [], pills, tray, reply, onUnquote, onSent }) {
  const key = `${project}/${companion != null ? `companion-${companion}` : target ?? "front"}`;
  const [text, setText] = useState(() => {
    const saved = readMap(DRAFTS_KEY)[key];
    return typeof saved === "string" ? saved : "";
  });
  const [mention, setMention] = useState(/** @type {{ to: number | null, to_companion?: number | null, label: string } | null} */ (null));
  const [busy, setBusy] = useState(false);
  const field = useRef();
  /** @type {{ attachments: any[], uploads: any[] }} */
  const files = useRef({ attachments: [], uploads: [] }).current;
  const [, renew] = useState(0);
  const { active, setActive, shut, keys } = useListKeys(text);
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
  const mentionMatch = !mention && !shut ? /(?:^|\s)@([^\s@]*)$/.exec(text) : null;
  const mentionQuery = mentionMatch ? (mentionMatch[1] ?? "").toLowerCase() : null;
  const mentionOptions = useMemo(() => {
    if (mentionQuery == null) return [];
    const result = [];
    if (target != null || companion != null) result.push({ key: "front", name: "Front", handle: "@Front", state: "Front", tone: null, description: agentWords(chats?.lead) || "Project Front", mention: { to: null, to_companion: null, label: "Front" } });
    for (const c of (chats?.companions ?? []).filter((c) => c.id !== companion)) {
      if (mentionQuery && !`${c.title} ${c.id}`.toLowerCase().includes(mentionQuery)) continue;
      result.push({ key: `companion-${c.id}`, name: c.title, handle: `@epic-${c.id}`, state: "Epic", tone: null, description: agentWords(c.agent), mention: { to: null, to_companion: c.id, label: c.title } });
    }
    const pool = (chats?.list ?? []).filter((ws) => ws.id !== target);
    const filtered = mentionQuery
      ? pool.filter((ws) => `${ws.title} ${ws.id}`.toLowerCase().includes(mentionQuery))
      : pool;
    for (const ws of filtered.slice(0, mentionQuery ? 20 : 8)) {
      result.push({ key: `chat-${ws.id}`, name: ws.title, handle: `@#${ws.id}`, state: workstreamStateWord(ws.state), tone: workstreamTone(ws.state), description: agentWords(ws.agent), mention: { to: ws.id, to_companion: null, label: ws.title } });
    }
    return result;
  }, [mentionQuery, target, companion, chats]);
  const mentionOpen = mentionQuery != null && mentionOptions.length > 0;
  const skillMatch = !mention && !shut && mentionQuery == null ? /(?:^|\s)\/([^\s/]*)$/.exec(text) : null;
  const skillQuery = skillMatch ? (skillMatch[1] ?? "").toLowerCase() : null;
  const skillOptions = useMemo(() => {
    if (skillQuery == null) return [];
    return skills
      .filter((skill) => !skillQuery || skill.name.toLowerCase().includes(skillQuery))
      .slice(0, 8)
      .map((skill) => ({
        key: `skill-${skill.name}`,
        name: `/${skill.name}`,
        handle: `/${skill.name}`,
        state: skill.project ? "project skill" : "skill",
        tone: null,
        description: skill.description || "",
      }));
  }, [skillQuery, skills]);
  const skillOpen = skillQuery != null && skillOptions.length > 0;
  const pickSkill = (option) => {
    const node = field.current;
    const name = option.name.replace(/^\//, "");
    if (node) {
      const match = /(?:^|\s)\/([^\s/]*)$/.exec(node.value);
      if (match) {
        const cut = node.value.slice(0, match.index + (match[0].startsWith(" ") ? 1 : 0)).replace(/\s+$/, "");
        node.value = cut ? `${cut} /${name} ` : `/${name} `;
      }
      setText(node.value);
      keepIn(DRAFTS_KEY, key, node.value);
      grow(node);
    }
    setError("");
    node?.focus();
  };
  const pickMention = (option) => {
    const node = field.current;
    if (node) {
      const value = node.value;
      const match = /(?:^|\s)@([^\s@]*)$/.exec(value);
      if (match) {
        const cut = value.slice(0, match.index + (match[0].startsWith(" ") ? 1 : 0)).replace(/\s+$/, "");
        node.value = cut;
      }
      setText(node.value);
      keepIn(DRAFTS_KEY, key, node.value);
      grow(node);
    }
    setMention(option.mention);
    setError("");
    node?.focus();
  };
  const send = async () => {
    const body = field.current.value.trim();
    if (busy || files.uploads.length || (!body && !files.attachments.length)) return;
    setBusy(true);
    setError("");
    try {
      const attachments = files.attachments.map((item) => item.hash);
      if (mention) {
        const answer = await api(`api/workstreams/${project}/peer`, {
          method: "POST",
          json: { from: target, from_companion: companion, to: mention.to, to_companion: mention.to_companion ?? null, text: body || "Attached files", attachments },
        });
        toast(`Sent to ${mention.label}`);
        field.current.value = "";
        files.attachments = [];
        changed();
        filesChanged();
        setMention(null);
        onUnquote();
        onSent(answer);
      } else {
        const payload = {
          text: body || "Attached files",
          attachments,
          tags: [],
          files: [],
          ...(reply?.id != null ? { reply_to: reply.id } : {}),
          ...(target != null ? { workstream: target } : {}),
          ...(companion != null ? { companion } : {}),
        };
        const answer = await api(`api/workstreams/${project}/say`, { method: "POST", json: payload });
        field.current.value = "";
        files.attachments = [];
        changed();
        filesChanged();
        onUnquote();
        onSent(answer);
      }
    } catch (failure) {
      setError(messageOf(failure));
    }
    setBusy(false);
  };
  const keydown = (event) => {
    if (event.isComposing || event.keyCode === 229) return;
    if (mentionOpen && keys(event, mentionOptions, pickMention)) return;
    if (skillOpen && keys(event, skillOptions, pickSkill)) return;
    if (event.key !== "Enter" || event.shiftKey || touch()) return;
    event.preventDefault();
    send();
  };
  const mentionBar = mention && html`
    <div class="reply-quote mention-bar">
      <span class="reply-quote-mark" aria-hidden="true"><${Icon} name="reply" /></span>
      <span class="reply-quote-text"><span class="visually-hidden">Mentioning: </span>To ${mention.label}</span>
      <button class="icon-button" type="button" title="Remove mention" aria-label="Remove mention" onClick=${() => setMention(null)}><${Icon} name="fail" /></button>
    </div>`;
  const suggestionList = mentionOpen
    ? html`<${Suggestions} label="Chats to mention" options=${mentionOptions} active=${active} onHover=${setActive} onPick=${pickMention}
        notes=${[mentionQuery && !mentionOptions.length && "No other chat matches."]} />`
    : skillOpen
      ? html`<${Suggestions} label="Skills" options=${skillOptions} active=${active} onHover=${setActive} onPick=${pickSkill} />`
      : null;
  const trayNode = html`${mentionBar}${tray}`;
  const targetTitle = companion != null ? (chats?.companions?.find((c) => c.id === companion)?.title ?? "epic") : target == null ? "Front" : (chats?.list?.find((ws) => ws.id === target)?.title ?? `chat #${target}`);
  const placeholder = mention ? `Message to ${mention.label}` : target != null ? "Give the next requirement · @ to mention" : companion != null ? "Talk it through · @ to mention" : "Message · @ to mention";
  const activeId = mentionOpen || skillOpen ? `slash-${active}` : null;
  return html`
    <${ComposerBox} files=${files} draft=${drafting} quote=${reply?.line} onQuote=${onUnquote} pills=${pills}
      tray=${trayNode} list=${suggestionList} active=${activeId} inputRef=${field}
      field=${{
        "aria-label": `Message to ${targetTitle}`,
        placeholder,
        onInput: changed,
        onKeyDown: keydown,
      }}
      send="Send" disabled=${busy || files.uploads.length > 0} onSend=${send} />`;
}

// Each row is cached by its signature so a polling refresh only draws rows whose fields changed.
function useRowNodes(rows, { ready, place, context, draw }) {
  const known = useRef(null);
  const fresh = useRef(new Set());
  const drawn = useRef(null);
  if (ready) {
    if (known.current?.place !== place) {
      known.current = new Set(rows.map((row) => row.key));
      known.current.place = place;
      fresh.current = new Set();
    }
    for (const row of rows) {
      if (known.current.has(row.key)) continue;
      known.current.add(row.key);
      fresh.current.add(row.key);
    }
  }
  if (drawn.current?.context !== context || drawn.current.rows.size > rows.length + 200) {
    drawn.current = { context, rows: new Map() };
  }
  return (row) => {
    const isNew = fresh.current.has(row.key);
    const sig = JSON.stringify(row);
    const kept = drawn.current.rows.get(row.key);
    if (kept && kept.sig === sig && kept.isNew === isNew) return kept.node;
    const node = draw(row, isNew);
    drawn.current.rows.set(row.key, { sig, isNew, node });
    return node;
  };
}

function headerTitle(projectName, selected) {
  return selected ? `${projectName} · #${selected.id}` : projectName;
}

export function WorkstreamScreen({ project, workstream = null, companion = null, epic = false }) {
  const store = useStore();
  const [data, setData] = useState(/** @type {any} */ (null));
  const [loadedKey, setLoadedKey] = useState(/** @type {string | null} */ (null));
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const [tray, setTray] = useState(/** @type {string | null} */ (null));
  const [openedProposal, setOpenedProposal] = useState(/** @type {number | null} */ (null));
  const [reply, setReply] = useState(/** @type {{ id: number, line: string } | null} */ (null));
  const [routines, setRoutines] = useState(/** @type {any} */ (null));
  const [chatsOpen, setChatsOpen] = useState(false);
  const [newChatOpen, setNewChatOpen] = useState(false);
  const [epicOpen, setEpicOpen] = useState(Boolean(epic));
  const [skills, setSkills] = useState(/** @type {any[]} */ ([]));
  const [modelOpen, setModelOpen] = useState(false);
  const projectName = store.projects.find((item) => item.id === project)?.name ?? "Project";
  const target = workstream ?? null;
  const companionId = companion ?? null;
  const viewKey = `${project}/${companionId != null ? `companion-${companionId}` : target ?? "front"}`;

  useEffect(() => {
    let live = true;
    let timer;
    const tick = async () => {
      try {
        const answer = await api(`api/workstreams/${project}`, target != null ? { query: { workstream: target } } : companionId != null ? { query: { companion: companionId } } : {});
        if (!live) return;
        const state = /** @type {any} */ (answer.state);
        setData(state);
        setLoadedKey(viewKey);
        setFailure("");
        const active = state.active != null
          || (state.workstreams ?? []).some((ws) => ws.state === "active")
          || (state.messages ?? []).some((message) => message.author?.kind === "owner" && message.state === "queued");
        timer = setTimeout(tick, active ? 4000 : 12000);
      } catch (error) {
        if (!live) return;
        setFailure(messageOf(error));
        timer = setTimeout(tick, 8000);
      }
    };
    tick();
    return () => { live = false; clearTimeout(timer); };
  }, [project, target, companionId]);

  useEffect(() => {
    let live = true;
    let timer;
    const tick = async () => {
      try {
        const answer = await api(`api/workstreams/${project}/routines`);
        if (!live) return;
        setRoutines(answer);
        const running = (answer.routines ?? []).some((row) => row.running);
        timer = setTimeout(tick, running ? 2000 : 60000);
      } catch {
        if (live) timer = setTimeout(tick, 60000);
      }
    };
    tick();
    return () => { live = false; clearTimeout(timer); };
  }, [project]);

  useEffect(() => {
    let live = true;
    api(`api/workstreams/${project}/skills`).then((answer) => { if (live) setSkills(answer.skills ?? []); }, () => {});
    return () => { live = false; };
  }, [project]);
  useEffect(() => {
    setReply(null);
    setTray(null);
    setOpenedProposal(null);
    setChatsOpen(false);
    setNewChatOpen(false);
    setEpicOpen(false);
    setModelOpen(false);
  }, [project, target, companionId]);

  const ready = Boolean(data) && loadedKey === viewKey;
  const workstreams = data?.workstreams ?? [];
  const proposals = data?.proposals ?? [];
  const items = (data?.items ?? []).filter((item) => item.placement?.kind !== "done");
  const latestByWs = useMemo(() => latestProposalByWorkstream(proposals), [proposals]);
  const labels = useMemo(() => new Map(workstreams.map((ws) => [ws.id, chatTitle(ws, latestByWs.get(ws.id))])), [workstreams, latestByWs]);
  const companions = data?.companions ?? [];
  const selectedCompanion = companionId != null ? companions.find((c) => c.id === companionId) ?? null : null;
  const companionTitle = companionId != null ? selectedCompanion?.title ?? "Epic" : null;
  const ownedWorkstreams = companionId != null ? workstreams.filter((ws) => ws.owner_companion === companionId) : [];
  const chats = useMemo(() => ({ lead: data?.settings?.default_agent ?? null, list: workstreams.map((ws) => ({ ...ws, title: labels.get(ws.id) ?? chatTitle(ws) })), companions }), [workstreams, labels, data?.settings?.default_agent, companions]);
  const selected = target != null ? workstreams.find((ws) => ws.id === target) ?? null : null;
  const activeTarget = target != null && (data == null || selected) ? target : null;
  const activeWorkstream = workstreams.find((ws) => ws.state === "active") ?? null;
  const relative = useMemo(() => relativeFor(project), [project]);
  const place = `workstream-${project}-${activeTarget ?? "front"}`;
  const { log, away, unread, since, scrolled, toEnd } = useFollowEnd(place, ready);
  const replyTo = (line, id) => {
    if (id == null) return;
    setReply({ id: Number(id), line: line || "" });
    const field = document.querySelector(".chat .composer-field");
    if (field instanceof HTMLElement) field.focus();
  };
  const [logRef, menu] = useReply(replyTo, log);

  const timeline = useMemo(() => {
    if (!ready || !data) return { rows: [], byId: new Map() };
    const all = data.messages ?? [];
    const byId = new Map(all.map((message) => [message.id, message]));
    const byItem = new Map();
    for (const item of data.items ?? []) for (const id of item.message_ids ?? []) byItem.set(id, item);
    const chosen = companionId != null
      ? all.filter((message) => message.conversation?.kind === "companion" && message.conversation?.id === companionId)
      : activeTarget == null
        ? all.filter((message) => message.conversation?.kind === "front")
        : all.filter((message) => message.conversation?.kind === "workstream" && message.conversation?.id === activeTarget);
    const built = chosen.map((message) => {
      const owner = message.author?.kind === "owner";
      const item = owner ? byItem.get(message.id) : null;
      let status = /** @type {string | null} */ (null);
      if (owner) {
        if (item) {
          const placement = item.placement?.kind;
          if (placement === "in_batch") status = "Working";
          else if (placement === "held") status = "Waiting for you";
          else if (placement === "backlog") status = "In backlog";
          else if (placement !== "done") status = "Queued";
        } else if (message.state === "queued") {
          status = companionId != null ? "Waiting" : activeTarget == null ? "Waiting" : "Queued";
        }
      }
      const replyToMessage = message.reply_to != null ? byId.get(message.reply_to) : null;
      const text = message.body ?? "";
      const folded = owner ? { head: text, rest: "" } : foldText(text, message.author?.kind === "worker" ? 520 : 1400);
      return {
        kind: "message",
        key: `message-${message.id}`,
        id: message.id,
        message,
        original: message,
        author: authorKey(message.author),
        name: companionId != null && message.author?.kind === "lead" ? companionTitle : authorName(message.author, labels, projectName),
        role: null,
        color: authorColor(project, labels, message.author),
        owner,
        activity: isNoise(message.author, message.kind),
        at: message.created_ms,
        text,
        head: folded.head,
        rest: folded.rest,
        attachments: message.attachments ?? [],
        reply_to: replyToMessage ?? null,
        quoteLine: firstLine(replyToMessage?.body ?? ""),
        speaker: owner ? "owner" : (message.author?.kind === "lead" || message.author?.kind === "worker" ? "manager" : "peer"),
        lead_error: message.author?.kind === "lead" && String(message.body ?? "").startsWith("I couldn't answer:"),
        status,
      };
    });
    const proposalRows = companionId != null
      ? proposals.filter((proposal) => ownedWorkstreams.some((ws) => ws.id === proposal.workstream)).map((proposal) => ({
        kind: "proposal",
        key: `proposal-${proposal.id}`,
        id: proposal.id,
        at: proposal.created_ms,
        author: `proposal-${proposal.id}`,
        proposal,
      }))
      : activeTarget == null ? [] : proposals.filter((proposal) => proposal.workstream === activeTarget).map((proposal) => ({
      kind: "proposal",
      key: `proposal-${proposal.id}`,
      id: proposal.id,
      at: proposal.created_ms,
      author: `proposal-${proposal.id}`,
      proposal,
    }));
    const sorted = [...built, ...proposalRows].sort((left, right) => left.at - right.at || (left.kind === "message" ? -1 : 1));
    const rows = [];
    for (const row of sorted) {
      if (row.kind === "message" && row.activity) {
        const last = rows.at(-1);
        if (last?.kind === "activity") last.items.push(row);
        else rows.push({ kind: "activity", key: `activity-${row.key}`, at: row.at, author: "activity", items: [row] });
      } else {
        rows.push(row);
      }
    }
    runs(rows, (row) => row.kind === "message");
    return { rows, byId };
  }, [ready, data, activeTarget, companionId, companionTitle, ownedWorkstreams, labels, proposals, projectName, project]);

  const firstNew = since == null ? null : timeline.rows.find((row) => row.kind === "message" && !row.owner && row.at > since);
  const [recent, earlier] = useRecent(place, timeline.rows, firstNew, { keyOf: (row) => row.key, away });

  const openTarget = (id) => {
    setTray(null);
    replaceHash(id == null ? `#/w/${project}` : `#/w/${project}/ws/${id}`);
  };
  const openCompanion = (id) => {
    setTray(null);
    replaceHash(`#/w/${project}/companion/${id}`);
  };

  const run = async (path, body) => {
    setBusy(true);
    setFailure("");
    try {
      const payload = { ...(activeTarget != null ? { view: activeTarget } : {}), ...(companionId != null ? { companion_view: companionId } : {}), ...body };
      const answer = /** @type {any} */ (await api(/** @type {any} */ (`api/workstreams/${project}/${path}`), { method: "POST", json: payload }));
      if (answer?.state) {
        setData(answer.state);
        setLoadedKey(viewKey);
      }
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

  const onModelApplied = (answer) => {
    if (answer?.state) {
      setData(answer.state);
      setLoadedKey(viewKey);
    }
    const companionAgent = companionId != null ? answer?.state?.companions?.find((c) => c.id === companionId)?.agent : null;
    const model = companionAgent
      ? `${companionAgent.adapter ?? ""}/${companionAgent.model ?? ""}`
      : answer?.workstream != null
        ? `${answer.state?.workstreams?.find((ws) => ws.id === answer.workstream)?.agent?.adapter ?? ""}/${answer.state?.workstreams?.find((ws) => ws.id === answer.workstream)?.agent?.model ?? ""}`
        : `${answer?.state?.settings?.default_agent?.adapter ?? ""}/${answer?.state?.settings?.default_agent?.model ?? ""}`;
    if (answer?.warning) toast(`Model: ${model || "updated"}. ${answer.warning}`);
    else toast(`Model: ${model || "updated"}`);
  };

  const onChatCreated = (answer) => {
    if (answer?.state) {
      setData(answer.state);
      setLoadedKey(viewKey);
    }
    if (answer?.workstream != null) openTarget(answer.workstream);
  };

  const activeWs = selected ? null : activeWorkstream;
  const modelAgent = selectedCompanion?.agent ?? selected?.agent ?? data?.settings?.default_agent;
  const tone = selected ? workstreamTone(selected.state) : null;
  const workingBatch = activeTarget != null ? (selected?.batches ?? []).find((batch) => !batch.done) ?? null : null;
  const workingHere = activeTarget != null && Boolean(workingBatch || selected?.state === "active");
  const atFront = activeTarget == null && companionId == null;
  const frontBusy = atFront && (data?.messages ?? []).some((message) => message.conversation?.kind === "front" && ["owner", "peer"].includes(message.author?.kind) && ["queued", "delivered"].includes(message.state));
  const frontDelivered = atFront && (data?.messages ?? []).some((message) => message.conversation?.kind === "front" && message.author?.kind === "owner" && message.state === "delivered");
  const companionBusy = companionId != null && (data?.messages ?? []).some((message) => message.conversation?.kind === "companion" && message.conversation?.id === companionId && ["owner", "peer"].includes(message.author?.kind) && ["queued", "delivered"].includes(message.state));
  const companionDelivered = companionId != null && (data?.messages ?? []).some((message) => message.conversation?.kind === "companion" && message.conversation?.id === companionId && message.author?.kind === "owner" && message.state === "delivered");
  const frontWait = atFront ? data?.front_context?.wait ?? null : null;
  const companionWait = companionId != null ? selectedCompanion?.context?.wait ?? null : null;
  const selectedWait = activeTarget != null ? selected?.context?.wait ?? null : companionWait;
  const now = useNow(workingHere || Boolean(activeWs) || frontBusy || companionBusy || Boolean(frontWait) || Boolean(selectedWait), 1000);
  const waitLine = (wait) => wait && wait.until_ms > now
    ? `Waiting until ${clock(wait.until_ms)} · ${wait.reason || "account limit"}`
    : "";
  const selectedWaitLine = selected?.state === "active" || selected?.state === "queued" ? waitLine(selectedWait) : "";
  const frontWaitLine = waitLine(frontWait);
  const companionWaitLine = waitLine(companionWait);
  const selectedLabel = selected ? labels.get(selected.id) ?? chatTitle(selected) : companionTitle ?? projectName;
  const stateText = selected ? workstreamStateWord(selected.state) : companionId != null ? (companionWaitLine ? "Waiting" : companionBusy ? "Working" : null) : null;
  const queuedHere = activeTarget != null && !workingHere && !selectedWaitLine && (selected?.state === "queued" || items.some((item) => item.placement?.workstream === activeTarget));
  const draw = (row, isNew) => row.kind === "proposal"
    ? html`<${ProposalCard} key=${row.key} proposal=${row.proposal} busy=${busy} labels=${labels} onOpen=${(id) => setOpenedProposal(id)}
        onAction=${(id, action, body) => onProposalAction(id, action, body)} />`
    : row.kind === "activity"
      ? html`<${ActivityRow} key=${row.key} row=${row} />`
      : html`<${MessageBubble} key=${row.key} row=${row} isNew=${isNew} relative=${relative} onRetry=${(id) => run(`messages/${id}/retry`, {})} />`;
  const show = useRowNodes(timeline.rows, { ready, place, context: `${place}|${busy}|${can("task_act")}|${relative}`, draw });

  if (!data) {
    return html`
      <div class="page">
        <header class="bar"><${Back} fallback="#/" /><div class="bar-title"><span class="bar-name"><span class="bar-label">${projectName}</span></span></div></header>
        <div class="scroll">${failure ? html`<p class="error empty" role="alert">${failure}</p>` : html`<${Loading} />`}</div>
      </div>`;
  }

  const openProposals = proposals.filter(isOpenProposal);
  const needs = proposals.filter(needsProposal).length;
  const actRoutine = async (name, verb) => {
    setBusy(true);
    try {
      const answer = await api(`api/workstreams/${project}/routines/${encodeURIComponent(name)}/${verb}`, { method: "POST" });
      setRoutines(answer);
    } catch (error) {
      toast(messageOf(error), { failure: true });
    } finally {
      setBusy(false);
    }
  };

  const toggleTray = (key) => setTray((open) => open === key ? null : key);

  const reservoir = html`
    <${Reservoir} open=${tray} title=${tray === "proposals" ? "Proposals" : "Routines"} onClose=${() => setTray(null)}>
      ${tray === "proposals" && html`
        ${openProposals.slice().sort((a, b) => Number(needsProposal(b)) - Number(needsProposal(a)) || (b.id ?? 0) - (a.id ?? 0)).map((proposal) => {
          const actions = can("task_act") && html`
            ${proposal.state === "failed" && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => onProposalAction(proposal.id, "retry", {})}>Retry</button>`}
            ${proposal.state === "ready" && html`<button class="button button-sm" type="button" disabled=${busy} onClick=${() => onProposalAction(proposal.id, "land", { target: "main" })}>Land</button>`}
            ${proposal.state === "pending_review" && html`
              <button class="button button-sm" type="button" disabled=${busy} onClick=${() => onProposalAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: true })}>Accept</button>
              <button class="button button-sm" type="button" disabled=${busy} onClick=${() => onProposalAction(proposal.id, "review", { level: proposal.required_level ?? 1, accepted: false })}>Reject</button>`}
            ${proposal.state === "pr_open" && proposal.pr_url && html`<a class="link-action" href=${proposal.pr_url} target="_blank" rel="noreferrer">PR</a>`}`;
          return html`
            <${ListRow} key=${proposal.id} rowKey=${`proposal-row-${proposal.id}`} icon="land" tone=${needsProposal(proposal) ? "attention" : null}
              label=${proposal.title || `Proposal #${proposal.id}`} id=${proposal.id}
              context=${`${proposalStateWord(proposal.state)} · ${labels.get(proposal.workstream) ?? `chat #${proposal.workstream}`}${proposal.commits ? ` · ${plural(proposal.commits, "commit")}` : ""}`}
              openLabel=${`Open proposal #${proposal.id} details`}
              onClick=${() => { setOpenedProposal(proposal.id); setTray(null); }} actions=${actions} />`;
        })}
        ${openProposals.length === 0 && html`<li class="need"><span class="row-main"><span class="row-context">No open proposals.</span></span></li>`}
      `}
      ${tray === "routines" && html`<${RoutineRows} routines=${routines} busy=${busy} onAct=${actRoutine} />`}
    </${Reservoir}>`;

  const latestProgress = (() => {
    const rows = timeline.rows;
    for (let i = rows.length - 1; i >= 0; i--) {
      const row = rows[i];
      if (row.kind === "activity") {
        const last = row.items?.at(-1);
        if (last?.text) return last.text;
      }
    }
    return null;
  })();
  const rowNodes = [];
  let insertedNew = false;
  for (const row of recent) {
    if (!insertedNew && firstNew && row === firstNew) {
      rowNodes.push(html`<p class="log-new" key="new" role="separator" aria-label="New messages"><span>New</span></p>`);
      insertedNew = true;
    }
    rowNodes.push(show(row));
  }

  const pills = html`<${Pills} proposals=${needs} routines=${routines} open=${tray} onToggle=${toggleTray} />`;
  const opened = openedProposal != null ? proposals.find((proposal) => proposal.id === openedProposal) ?? null : null;
  const composer = can("task_act") && html`
    <${WorkstreamComposer} key=${viewKey} project=${project} target=${activeTarget} companion=${companionId} chats=${chats} skills=${skills}
      pills=${pills} tray=${reservoir} reply=${reply} onUnquote=${() => setReply(null)}
      onSent=${(answer) => { if (answer?.state) { setData(answer.state); setLoadedKey(viewKey); } toEnd(); }} />`;

  return html`
    <div class="page manager">
      <header class="bar">
        <${Back} fallback="#/" />
        <div class="bar-title">
          <span class="bar-name"><span class="bar-label">${companionTitle ? `${projectName} · ${companionTitle}` : headerTitle(projectName, selected)}</span>${selected?.privacy === "private" && html`<${PrivateMark} />`}</span>
          <span class="bar-line">
            <span class="bar-projects" data-peer=${leadColor(selected ? selected.id : project)}><span class="lead-name">${selected ? selectedLabel : companionTitle ?? "Front"}</span></span>
            ${stateText && html`<span class="bar-state" data-tone=${tone} key=${`${stateText}-${selected?.state ?? ""}`} aria-busy=${tone === "working" ? "true" : null}>${tone === "working" && html`<span class="pulse" aria-hidden="true"></span>`}${stateText}</span>`}
            <span class="bar-model" title=${`Model · ${agentWords(modelAgent) || "Model"} · change from ⋯ → Model…`}>${modelShort(modelAgent) || "Model"}</span>
          </span>
        </div>
        <div class="bar-tools">
          <button class="icon-button" type="button" aria-label="Chats" title="Chats" onClick=${() => setChatsOpen(true)}><${Icon} name="streams" /></button>
          <${MoreMenu}>
            <button role="menuitem" type="button" onClick=${() => setNewChatOpen(true)}>New chat</button>
            <button role="menuitem" type="button" onClick=${() => setEpicOpen(true)}>New epic</button>
            <button role="menuitem" type="button" onClick=${() => setModelOpen(true)}>Model…</button>
            <a role="menuitem" href=${`#/p/${project}/sessions`}>Sessions</a>
            ${shows("files") && can("files_read") && html`<a role="menuitem" href=${`#/p/${project}/files`}>Files</a>`}
          </${MoreMenu}>
        </div>
      </header>
      <div class="chat">
        <div class="log-wrap">
          <div class="log" ref=${logRef} onScroll=${scrolled} role="log"
            aria-label=${`Conversation with ${companionTitle ?? selectedLabel}`} tabindex="0">
            ${!ready && html`<${Loading} />`}
            ${ready && timeline.rows.length === 0 && html`
              <p class="empty">${selected
                ? "No messages in this chat yet. Send a requirement to start work."
                : companionId != null
                  ? "Talk it through here. Work it spawns runs in its own chats below."
                  : "No messages yet. Send a message, or make a chat for a separate goal."}</p>`}
            ${earlier}
            ${rowNodes}
            ${(workingHere || selectedWaitLine) && html`<${TypingBubble} name=${selectedLabel} peer=${leadColor(selected?.id ?? 0)}
              line=${selectedWaitLine || latestProgress || `Working${workingBatch?.id != null ? ` · batch #${workingBatch.id}` : ""}${workingBatch?.started_ms ? ` · ${elapsed(Math.max(0, now - workingBatch.started_ms))}` : ""}`} />`}
            ${queuedHere && html`<p class="status-line" role="status">Queued for the next worker turn.</p>`}
            ${atFront && activeWs && html`
              <div role="status" aria-busy="true">
                <button class="replying" type="button" onClick=${() => openTarget(activeWs.id)}
                  aria-label=${`Chat #${activeWs.id} ${labels.get(activeWs.id) ?? activeWs.title} is working: open it`}>
                  <span class="pulse" aria-hidden="true"></span>
                  <span class="replying-words">#${activeWs.id} ${labels.get(activeWs.id) ?? chatTitle(activeWs)} · working</span>
                  <span aria-hidden="true">›</span>
                </button>
              </div>`}
            ${companionId != null && companionBusy && !activeWs && html`<${TypingBubble} name=${companionTitle} peer=${leadColor(companionId)}
              line=${companionWaitLine || latestProgress || (companionDelivered ? "Working" : "Waiting")} />`}
            ${atFront && !activeWs && frontBusy && html`<${TypingBubble} name="Front" peer=${leadColor(project)}
              line=${frontWaitLine || latestProgress || (frontDelivered ? "Working" : "Waiting")} />`}
          </div>
          ${away && html`<${JumpButton} unread=${unread} onClick=${toEnd} />`}
        </div>
        ${failure && html`<p class="error chat-error" role="alert">${failure}</p>`}
        ${!can("task_act") && reservoir}
        ${!can("task_act") && pills && html`<div class="pill-bar">${pills}</div>`}
        ${composer}
      </div>
      ${menu}
      ${chatsOpen && html`<${ChatsDialog} projectName=${projectName} data=${data} target=${activeTarget} companion=${companionId} companions=${companions}
        proposals=${proposals} items=${items} busy=${busy} run=${run}
        onOpen=${openTarget} onOpenCompanion=${openCompanion} onNew=${() => setNewChatOpen(true)} onNewEpic=${() => setEpicOpen(true)} onClose=${() => setChatsOpen(false)} />`}
      ${newChatOpen && html`<${NewChatDialog} project=${project} defaultAgent=${data.settings?.default_agent}
        onClose=${() => setNewChatOpen(false)} onCreated=${onChatCreated} />`}
      ${epicOpen && html`<${EpicDialog} project=${project} defaultAgent=${data.settings?.default_agent}
        onClose=${() => setEpicOpen(false)} onCreated=${(answer) => { if (answer?.state) { setData(answer.state); setLoadedKey(viewKey); } if (answer?.workstream != null) openCompanion(answer.workstream); }} />`}
      ${modelOpen && html`<${ModelDialog} project=${project} target=${activeTarget} companion=${companionId} current=${modelAgent}
        onClose=${() => setModelOpen(false)} onApplied=${onModelApplied} />`}
      ${opened && html`<${ProposalSheet} key=${opened.id} proposal=${opened} busy=${busy} labels=${labels} project=${project}
        onClose=${() => setOpenedProposal(null)} onAction=${(id, action, body) => onProposalAction(id, action, body)} />`}
    </div>`;
}

// The Home chat list: one project row each with the newest message preview, activity time and
// the same trays the chat composer uses; server summaries keep it to one small reply. Quiet
// projects fold away so the current work stays at a glance.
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
          ? [summary.workstreams && plural(summary.workstreams, "chat"), summary.queue && plural(summary.queue, "queued item")].filter(Boolean).join(" · ")
          : "No messages yet";
  const needs = summary?.proposals ?? 0;
  const working = summary?.active != null;
  const queue = summary?.queue ?? 0;
  return html`
    <li class="row" data-key=${project.id}>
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
                ${working && html`<span class="tray" data-kind="work" data-tone="working" role="img" aria-label="A chat is working"><${Icon} name="working" /><span class="tray-count">1</span></span>`}
                ${needs > 0 && html`<span class="tray" data-kind="you" data-tone="attention" role="img" aria-label=${`${plural(needs, "proposal")} need${needs === 1 ? "s" : ""} you`}><${Icon} name="land" /><span class="tray-count">${needs}</span></span>`}
                ${queue > 0 && html`<span class="tray" data-kind="queue" role="img" aria-label=${plural(queue, "open queue item")}><${Icon} name="inbox" /><span class="tray-count">${queue}</span></span>`}
              </span>`}
            ${lastAt > 0 && html`<span class="time">${ago(now - lastAt)}</span>`}
            <span class="icon-button" role="button" tabindex="0" title="New epic" aria-label=${`New epic in ${name}`}
              onClick=${(event) => { event.preventDefault(); location.hash = `#/w/${project.id}/epic`; }}
              onKeyDown=${(event) => { if (event.key === "Enter") { event.preventDefault(); location.hash = `#/w/${project.id}/epic`; } }}><${Icon} name="plus" /></span>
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
  const [summaries, setSummaries] = useState(/** @type {any[] | null} */ (null));
  const [failure, setFailure] = useState("");
  const list = useRef(null);
  useFlip(list);
  useEffect(() => {
    if (!store.daemon || !can("task_view")) return undefined;
    let live = true;
    let timer;
    const tick = async () => {
      try {
        const answer = await api("api/workstreams");
        if (!live) return;
        setSummaries(answer.projects);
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

  const quiet = (summary) => {
    if (!summary) return false;
    if (summary.active != null || (summary.proposals ?? 0) > 0 || (summary.queue ?? 0) > 0) return false;
    return (summary.last_at_ms ?? 0) > 0 && summary.last_at_ms < now - QUIET_PROJECT_MS;
  };
  const ordered = [];
  const known = new Map(store.projects.map((project) => [project.id, project]));
  for (const summary of summaries ?? []) {
    const project = known.get(summary.project);
    if (!project) continue;
    ordered.push({ project, summary });
    known.delete(project.id);
  }
  for (const project of store.projects) {
    if (known.has(project.id)) ordered.push({ project, summary: null });
  }
  // ^ Home lists only projects whose Front has actually been opened (a persisted state);
  // a merely registered project has no chat to show yet.
  const frontOrdered = summaries == null ? ordered : ordered.filter((entry) => entry.summary?.front === true);
  const recent = frontOrdered.filter((entry) => !quiet(entry.summary));
  const older = frontOrdered.filter((entry) => quiet(entry.summary));
  const rows = recent.length ? recent : frontOrdered;
  const [showQuiet, setShowQuiet] = useState(false);

  let body;
  if (!store.daemon) body = html`<p class="empty">wsx is not running on the host.</p>`;
  else if (!store.loaded) body = html`<${Loading} />`;
  else if (!store.projects.length) body = html`<p class="empty">wsx manages no project that this site may reach.</p>`;
  else if (summaries != null && rows.length === 0) body = html`<p class="empty">No project Fronts opened yet. Open a project to start its Front.</p>`;
  else body = html`
    <ul class="rows home-rows list" ref=${list} aria-label="Projects">
      ${rows.map(({ project, summary }) => html`<${ProjectRow} key=${project.id} project=${project} summary=${summary} now=${now} />`)}
    </ul>
    ${recent.length > 0 && older.length > 0 && html`
      <button class="link-action home-quiet-toggle" type="button" aria-expanded=${showQuiet} onClick=${() => setShowQuiet(!showQuiet)}>
        ${showQuiet ? "Hide quiet projects" : `Show quiet projects · ${older.length}`}
      </button>
      ${showQuiet && html`
        <ul class="rows home-rows list" aria-label="Quiet projects">
          ${older.map(({ project, summary }) => html`<${ProjectRow} key=${project.id} project=${project} summary=${summary} now=${now} />`)}
        </ul>`}`}`;
  return html`
    <div class="page">
      <div class="home-top">${!rail && html`<h1 class="title">Home</h1>`}</div>
      <div class="scroll">
        ${failure && html`<p class="error empty" role="alert">${failure}</p>`}
        ${body}
      </div>
    </div>`;
}
