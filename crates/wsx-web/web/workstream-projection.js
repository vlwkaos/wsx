// Pure projection of the unified store into conversation rows: labels, colors, folding and
// timeline assembly with no rendering, hooks or I/O, so the rules are node-testable
// (tests/workstream-projection.test.mjs). workstreams.js renders what this returns.
// ref: docs/design/unified-workstreams.md "Web curation"

// Every project's lead and chat speaker keeps one of the theme's five peer colors by its id, so
// nearby projects/chats differ; the owner's accent stays the owner's (docs/web-themes.md).
const PEER_COLORS = 5;
export const leadColor = (value) => {
  if (typeof value === "number") return value % PEER_COLORS + 1;
  let hash = 0;
  for (const char of String(value ?? "")) hash = (hash * 31 + (char.codePointAt(0) ?? 0)) >>> 0;
  return hash % PEER_COLORS + 1;
};

export const stateWord = (state) => String(state ?? "").replaceAll("_", " ");
export const workstreamStateWord = (state) => ({
  active: "Working",
  queued: "Queued",
  waiting_owner: "Waiting for you",
  idle: "Idle",
  parked: "Idle",
}[state] ?? stateWord(state));
export const workstreamTone = (state) => state === "active" ? "working" : state === "waiting_owner" ? "attention" : null;
export const proposalStateWord = (state) => ({
  ready: "Ready",
  pending_review: "Needs review",
  landed: "Landed",
  pr_open: "PR open",
  failed: "Failed",
  closed: "Closed",
}[state] ?? stateWord(state));
export const placementWord = (placement) => {
  switch (placement?.kind) {
    case "in_batch": return `In batch${placement.batch != null ? ` #${placement.batch}` : ""}`;
    case "backlog": return placement.group ? `Backlog · ${placement.group}` : "Backlog";
    case "queued": return `Queued${placement.workstream != null ? ` for #${placement.workstream}` : ""}`;
    case "held": return "Held";
    default: return stateWord(placement?.kind);
  }
};

// A peer label stored before `from` was kept: the sending chat's name alone, without the old
// model's role words ("manager:pizzahouse", "chat-reply:wsx", "Chat · Billing").
export const peerLabel = (label) => {
  const raw = String(label ?? "").trim();
  if (!raw) return "Another chat";
  if (raw === "events") return "Background";
  if (raw === "recap") return "Recap";
  if (raw.startsWith("Chat · ")) return raw.slice(7);
  const [kind, ...rest] = raw.split(":");
  const name = rest.join(":");
  return ["chat", "chat-reply", "manager", "manager-reply"].includes(kind) && name ? name : raw;
};
export const authorName = (author, labels, projectName = "Front") => {
  switch (author?.kind) {
    case "owner": return "You";
    case "lead": return projectName;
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
export const authorColor = (project, labels, author) => {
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
export const authorKey = (author) => {
  switch (author?.kind) {
    case "owner": return "owner";
    case "lead": return "lead";
    case "worker": return `worker-${author.workstream}`;
    case "peer": return `peer-${author.label}`;
    case "shared_private": return `shared-${author.workstream}`;
    default: return "wsx";
  }
};
export const modelName = (agent) => !agent?.model ? "" : String(agent.model).split("/").at(-1);
// The model a reply records (`by`, "adapter/model") as its short name.
export const byModel = (by) => !by ? "" : String(by).split("/").at(-1);
export const agentWords = (agent) => !agent?.model ? ""
  : `${modelName(agent)}${agent.effort ? ` ${agent.effort}` : ""}`;
export const modelShort = (agent) => modelName(agent);
export const firstLine = (text, limit = 160) => {
  const line = String(text ?? "").split(/\r?\n/).map((part) => part.trim()).find(Boolean) ?? "";
  return line.length > limit ? `${line.slice(0, limit - 1)}…` : line;
};
export const isOpenProposal = (proposal) => ["ready", "pending_review", "pr_open"].includes(proposal?.state);
export const needsProposal = (proposal) => ["ready", "pending_review"].includes(proposal?.state);
export const chatTitle = (ws, latestProposal) => {
  const title = String(ws?.title ?? "").trim();
  if (title && !/^Task #\d+$/i.test(title)) return title;
  const proposalTitle = String(latestProposal?.title ?? "").trim();
  return proposalTitle || title || `Chat #${ws?.id ?? "?"}`;
};
export const latestProposalByWorkstream = (proposals = []) => {
  const map = new Map();
  for (const proposal of proposals) {
    if (!proposal?.title) continue;
    const current = map.get(proposal.workstream);
    if (!current || (proposal.id ?? 0) > (current.id ?? 0)) map.set(proposal.workstream, proposal);
  }
  return map;
};
export const isNoise = (author, kind) => kind !== "alert" && (kind === "notice" || author?.kind === "system" || (author?.kind === "peer" && author?.label === "events"));
const sameConversation = (a, b) => Boolean(a && b) && a.kind === b.kind && (a.kind === "front" || a.id === b.id);
export const foldText = (text, limit = 900) => {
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

const DAY_MS = 24 * 60 * 60 * 1000;
const RECENT_CHAT_MS = 14 * DAY_MS;

// The chat list's date order helper: a chat is recent when it works, waits, has an open proposal or
// item, or changed in the last two weeks. Everything else stays in the archive.
export const isRecentChat = (ws, now, liveIds) => liveIds.has(ws.id)
  || !["parked"].includes(ws.state)
  || (ws.updated_ms ?? 0) > now - RECENT_CHAT_MS;


const GROUP_MS = 5 * 60_000;

/// Mark first/last in each same-author message run (the grouping `runs` in chat.js applies
/// to legacy rows): a run continues within GROUP_MS by the same author.
/** @param {any[]} rows */
function markRuns(rows) {
  rows.forEach((row, index) => {
    if (row.kind !== "message") return;
    const before = rows[index - 1];
    row.first = !(before && before.kind === "message" && before.author === row.author && Boolean(before.provisional) === Boolean(row.provisional) && row.at - before.at < GROUP_MS);
  });
  /** @type {any} */
  let next = null;
  for (let at = rows.length - 1; at >= 0; at--) {
    const row = rows[at];
    if (row.kind !== "message") continue;
    row.last = !(next != null && next.author === row.author && Boolean(next.provisional) === Boolean(row.provisional) && next.message_state === row.message_state && Math.floor(next.at / 60_000) === Math.floor(row.at / 60_000));
    next = row;
  }
  return rows;
}

/**
 * Build the open conversation's rows: its messages (activity-folded) interleaved with its
 * proposal cards, oldest first. `view` is { kind: "front" }, { kind: "workstream", id } or
 * { kind: "companion", id, title }.
 */
// A worker's or the lead's tool step ("shell cargo test", "grep foo", "execute") in the reader's
// words; null for a sentence it wrote. The step itself stays in the opened activity list.
/** @type {[RegExp, string][]} */
const STEPS = [
  [/^(shell|bash|execute|run)\b/i, "Running a command"],
  [/^(grep|glob|search|find|list|ls)\b/i, "Searching the code"],
  [/^(read|cat|view)\b/i, "Reading files"],
  [/^(edit|write|apply_patch|patch|multiedit|create)\b/i, "Editing files"],
  [/^(fetch|webfetch|websearch|web)\b/i, "Looking things up"],
  [/^(todo|todowrite|task|plan)\b/i, "Planning"],
];
export const stepWords = (text) => STEPS.find(([pattern]) => pattern.test(String(text ?? "").trim()))?.[1] ?? null;
// What a run of activity says at a glance: its newest sentence, else what its newest step does.
export function activityLine(items) {
  for (let index = items.length - 1; index >= 0; index--) {
    const text = String(items[index].text ?? "").trim();
    if (text && !stepWords(text)) return firstLine(text);
  }
  const last = items.at(-1);
  return last ? stepWords(last.text) ?? firstLine(last.text ?? "") : "";
}

// `companions`: the project's epics, so an exchange with one is named by its title.
export function projectTimeline({ messages, items, proposals, workstreams, labels, projectName, project, view, stopped = false, companions = [] }) {
  const all = messages ?? [];
  const here = view.kind === "front" ? { kind: "front" } : { kind: view.kind, id: view.id };
  // ^ A chat's name and color wherever it speaks: the Front by its project, an epic by its
  // title, a work chat by its label.
  const chatName = (conversation) => conversation?.kind === "front" ? projectName
    : conversation?.kind === "companion" ? (companions.find((c) => c.id === conversation.id)?.title
      ?? (view.kind === "companion" && view.id === conversation.id ? view.title : null) ?? `Epic #${conversation.id}`)
      : labels?.get(conversation?.id) ?? `Chat #${conversation?.id}`;
  const chatColor = (conversation) => conversation?.kind === "front" ? leadColor(project) : leadColor(conversation?.id ?? 0);
  const byId = new Map(all.map((message) => [message.id, message]));
  const byItem = new Map();
  for (const item of items ?? []) for (const id of item.message_ids ?? []) byItem.set(id, item);
  // ^ This conversation's messages, and the peer messages it sent to another chat.
  const chosen = all.filter((m) => sameConversation(m.conversation, here) || (m.kind === "peer" && sameConversation(m.from, here)));
  const built = chosen.map((message) => {
    const owner = message.author?.kind === "owner";
    const item = owner ? byItem.get(message.id) : null;
    /** @type {string | null} */
    let status = null;
    if (owner) {
      if (item) {
        const placement = item.placement?.kind;
        if (placement === "in_batch") status = "Working";
        else if (placement === "held") status = "Waiting for you";
        else if (placement === "backlog") status = "In backlog";
        else if (placement !== "done") status = "Queued";
      } else if (message.state === "queued") {
        status = view.kind === "workstream" ? "Queued" : "Waiting";
      }
      // ^ A stopped project runs nothing: what would wait or work says so.
      if (stopped && status && status !== "In backlog") status = "Stopped";
    } else if (message.kind === "plan") {
      status = "Plan";
    }
    const replyToMessage = message.reply_to != null ? byId.get(message.reply_to) : null;
    const text = message.body ?? "";
    if (message.kind === "alert") {
      return { kind: "alert", key: `alert-${message.id}`, id: message.id, message, at: message.created_ms, author: "alert", text };
    }
    // ^ An exchange with another chat: named and colored by that chat, at both ends.
    if (message.author?.kind === "peer" && message.author?.label !== "events" && message.author?.label !== "recap") {
      const out = !sameConversation(message.conversation, here);
      const other = out ? message.conversation : message.from;
      return {
        kind: "exchange", key: `exchange-${message.id}`, id: message.id, message, at: message.created_ms,
        author: `exchange-${message.id}`, out, text,
        name: other ? chatName(other) : peerLabel(message.author?.label),
        color: other ? chatColor(other) : leadColor(peerLabel(message.author?.label)),
        attachments: message.attachments ?? [],
      };
    }
    const folded = owner ? { head: text, rest: "" } : foldText(text, message.author?.kind === "worker" ? 520 : 1400);
    return {
      kind: "message",
      key: `message-${message.id}`,
      id: message.id,
      message,
      original: message,
      // ^ A run of one author breaks where the model changes, so a switch shows its new name.
      author: `${authorKey(message.author)}${message.by ? `:${message.by}:${message.stand_in ? 1 : 0}` : ""}`,
      // ^ This conversation's own agent is named by the model that wrote the reply (which
      // also shows a switch); a reply from before `by` was kept, by the chat's name.
      name: (message.author?.kind === "lead" || message.author?.kind === "worker") && sameConversation(message.conversation, here)
        ? (byModel(message.by) ? `${byModel(message.by)}${message.stand_in ? " · stand-in" : ""}` : chatName(here))
        : authorName(message.author, labels, projectName),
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
  const owned = view.kind === "companion" ? (workstreams ?? []).filter((ws) => ws.owner_companion === view.id) : null;
  const proposalRows = (view.kind === "workstream"
    ? proposals.filter((p) => p.workstream === view.id)
    : owned
      ? proposals.filter((p) => owned.some((ws) => ws.id === p.workstream))
      : []
  ).map((proposal) => ({
    kind: "proposal",
    key: `proposal-${proposal.id}`,
    id: proposal.id,
    at: proposal.created_ms,
    author: `proposal-${proposal.id}`,
    proposal,
  }));
  const sorted = [...built, ...proposalRows].sort((a, b) => a.at - b.at || (a.kind === "message" ? -1 : 1));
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
  markRuns(rows);
  return { rows, byId };
}
