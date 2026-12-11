// One task, in its sheet over the project chat: what it is about, where it stands, what it does now
// and the one action when it needs the owner, the To check items to act on, then three folds at one
// level: the report, the messages to the worker and the history (docs/web-client-tasks.md "Task sheet").
import { api } from "./api.js";
import { clock, html, Icon, Loading, plural, short, useCoalescedLoad, useEffect, useState } from "./lib.js";
import { can, useEventLoad, useStore } from "./store.js";
import { Markdown } from "./markdown.js";
import { act } from "./task-api.js";
import { statusTone, TaskChip, withChips } from "./task-words.js";
import { Bubble } from "./bubbles.js";
import { quoteSplit } from "./reply.js";
import { TaskStory } from "./story.js";
import { usageLine } from "./usage.js";

const MESSAGE_WORDS = { prompt: "Asked", steer: "Steered", add: "Added" };

// One log entry in words: [what, detail, tone].
function described(entry) {
  switch (entry.kind) {
    case "created": return [`Created on ${entry.branch}`, `from ${short(entry.base)}`];
    case "message": return [MESSAGE_WORDS[entry.mode] ?? "Message", entry.text];
    case "steps": return [plural(entry.count, "step"), entry.last];
    case "blocked": return ["Blocked", entry.denials.length ? `denied: ${entry.denials.join(", ")}` : "", "attention"];
    // ^ Nothing moves the task on any more: it waits for the owner (docs/tasks.md "No orphan").
    case "orphan": return ["Waiting for you", entry.reason, "attention"];
    case "result": return [`Result: ${entry.status}`, entry.summary, entry.status === "done" ? null : "danger"];
    case "checks": {
      const failed = entry.results.filter((check) => check.exit !== 0);
      return [`Checks: ${entry.results.length - failed.length} of ${entry.results.length} passed`,
        failed.map((check) => `${check.command}${check.timed_out ? " (timed out)" : ` (exit ${check.exit})`}`).join(", "), failed.length ? "danger" : null];
    }
    case "check_retry": return [`Checks failed on r${entry.revision}: sent back to the worker`,
      `${entry.commands.join(", ")} (automatic retry ${entry.attempt} of 2)`, "attention"];
    case "revision": return [`Revision r${entry.revision}`, `${short(entry.commit)} · ${plural(entry.paths_total, "file")}`];
    case "stopped": return ["Stopped", entry.reason];
    // ^ The host's keep-warm turn during a wait: no step, no result (docs/tasks.md "Context rotation").
    case "ping": return ["Ping", "kept the prompt cache warm during the wait"];
    case "closed": return [entry.discarded ? "Closed and discarded" : "Closed", entry.dropped
      ? `${plural(entry.dropped.commits, "commit")}, ${plural(entry.dropped.files_total, "file")} kept as ${entry.dropped.reference}` : ""];
    case "conflict": return [`Conflict onto ${short(entry.onto)}`, entry.paths.join(", "), "danger"];
    case "land_stopped": return ["Landing stopped", entry.reason, "danger"];
    case "landed": return ["Landed", short(entry.commit), "accent"];
    case "delivered": return ["Delivered", entry.artifacts.join(", "), "accent"];
    case "undelivered": return ["Artifacts did not end it", entry.reason, "attention"];
    case "hand": return ["Worked by hand", entry.dropped ? `${plural(entry.dropped, "queued message")} dropped` : ""];
    case "handback": return ["Handed back", `${plural(entry.commits, "commit")}`];
    default: return [entry.kind, ""];
  }
}

// The report by section name; the title and the state are in the top row already.
function sections(report) {
  if (!report) return {};
  return Object.fromEntries(report.split(/^## /m).slice(1).map((part) => {
    const end = part.indexOf("\n");
    return [part.slice(0, end).trim(), part.slice(end + 1).trim()];
  }));
}

// The report's parts, in the order of report.md after its summary; sections of older reports
// (Asked, Decisions, Human Verify) are not shown. They are headings in the one Report fold.
const PARTS = ["Changes", "Evidence", "To check", "Left open"];
const items = (body) => body.split("\n").filter((line) => line.startsWith("- ")).length;
// A part's text: Evidence without its first line (the fold's head says it); To check items with
// no row of their own (a child's, before its parent lands) as plain items, not checkboxes nobody can tick.
const partBody = (title, body) => title === "Evidence" ? body.split("\n").slice(1).join("\n").trim()
  : title === "To check" ? body.replace(/^- \[ \] /gm, "- ") : body;
// What To check says beside its heading: "2 open", "all checked", "1 item".
function checkNote(body, detail) {
  const open = detail.to_check.filter((item) => item.state === "open").length;
  if (detail.to_check.length) return open ? `${open} open` : "all checked";
  return plural(items(body), "item");
}
// The Report fold's head: the checks' line, the To check items it holds and the open items left:
// "4 checks passed · all checked · 2 left open". Open To check items are above the fold, not in it.
function reportNote(report, detail, toCheckAbove) {
  const checks = report.Evidence?.split("\n")[0].replace(/\.$/, "").replace(/ \(`tasks.checks`\)$/, "");
  const check = report["To check"] != null && !toCheckAbove && checkNote(report["To check"], detail);
  const left = report["Left open"] ? items(report["Left open"]) : 0;
  return [checks, check && `To check: ${check}`, left && `${left} left open`].filter(Boolean).join(" · ");
}

// The subjects of the commits `## Changes` lists (wsx's own git facts), for a task whose result has
// no `changed` yet: `<sha> <subject> (task n)` as the subject alone.
const commitSubjects = (body = "") => body.split("\n").filter((line) => /^[0-9a-f]{7,} /.test(line)).map((line) => line.replace(/^[0-9a-f]+ /, "").replace(/ \(task \d+\)$/, "").split(": ").slice(1).join(": ") || line);

// The top of a landed task's sheet, open: what changed in the worker's `changed` lines, whether it is
// live (the ledger's deploy), what proves it and what is left open (docs/design/task-asks/README.md).
function LandedReport({ project, detail, report, words }) {
  const entries = detail.timeline.entries;
  const commit = entries.findLast((entry) => entry.kind === "landed")?.commit;
  const files = entries.findLast((entry) => entry.kind === "revision")?.paths_total;
  const changed = detail.result?.changed?.length ? detail.result.changed : commitSubjects(report.Changes);
  const evidence = detail.result?.evidence ?? [];
  const checks = report.Evidence?.split("\n")[0].replace(/\.$/, "").replace(/ \(`tasks.checks`\)$/, "");
  const left = detail.result?.left_open ?? [];
  const deploy = detail.deploy;
  const live = deploy?.configured ? (deploy.deployed ? "Live" : "Landed, not deployed yet") : null;
  const list = (lines) => html`<ul class="report-list">${lines.map((line) => html`<li key=${line}><${Markdown} text=${line} words=${words} /></li>`)}</ul>`;
  return html`
    <section class="task-section report-facts" aria-label="Landed">
      <p class="report-line">${commit && html`<code>${short(commit)}</code>`}${files != null && ` · ${plural(files, "file")}`}</p>
      ${live && html`<p class="report-live" data-live=${deploy.deployed ? "" : null}><${Icon} name="pass" />${live}</p>`}
    </section>
    ${changed.length > 0 && html`
      <section class="task-section" aria-label="What changed"><h2 class="task-heading">What changed</h2>${list(changed)}</section>`}
    ${(checks || evidence.length > 0) && html`
      <section class="task-section" aria-label="Proof"><h2 class="task-heading">Proof</h2>
        <ul class="report-list report-proof">
          ${checks && html`<li><${Icon} name="pass" /><b>${checks}</b></li>`}
          ${evidence.slice(0, 2).map((item) => html`<li key=${item.check}><${Icon} name="pass" /><span title=${item.proof}>${item.check}</span></li>`)}
        </ul>
        ${evidence.length > 2 && html`<p class="note report-more">${evidence.length - 2} more proofs, in History</p>`}
      </section>`}
    ${left.length > 0 && html`
      <section class="task-section" aria-label="Left open"><h2 class="task-heading">Left open<span class="fold-note"> · ${left.length}</span></h2>
        ${list(left)}</section>`}`;
}

// An action's error, kept while the page re-renders.
function useAction(project, task) {
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const run = async (name, item = { task }) => {
    setBusy(name);
    setError("");
    try {
      await act(project, item, name);
    } catch (failure) {
      setError(failure.message);
    }
    setBusy("");
  };
  return { busy, error, run };
}

// The messages added or steered to the worker after its prompt, as bubbles.
function Talk({ project, talk, words }) {
  const rowOf = (entry, index) => ({
    kind: "message", key: `talk-${index}`, at: entry.unix_ms ?? 0, author: "owner", name: "You", ...quoteSplit(entry.text),
    first: index === 0, last: index === talk.length - 1,
  });
  return html`
    <section class="task-talk" aria-label="Messages">
      ${talk.map((entry, index) => html`<${Bubble} key=${index} project=${project} row=${rowOf(entry, index)} words=${words} />`)}
    </section>`;
}

// ^ The last read of each task this page made, so a sheet opens on its content at once and
// reads again behind it (docs/web-client-tasks.md "Task sheet"). Kept for the page's life, at most DETAILS_KEPT, oldest out first.
const details = new Map();
const DETAILS_KEPT = 40;
const STATUS_EVERY_MS = 60_000;
const keepDetail = (key, value) => {
  details.delete(key);
  details.set(key, value);
  if (details.size > DETAILS_KEPT) details.delete(details.keys().next().value);
};
// A task's thread starts with where the task stands (docs/web-client-tasks.md "Task thread"):
// its state, what changed, the actions that are no ask's (Take over, Hand back, All passed) and
// the rest folded. Land, Close, Approve and Deny sit on the bubble that asks.
export function TaskState({ project, task }) {
  const store = useStore();
  const [detail, setDetail] = useState(() => details.get(`${project}/${task}`) ?? null);
  const [failure, setFailure] = useState("");
  const load = useCoalescedLoad(async (current) => {
    const next = await api(`api/tasks/${project}/t/${task}`);
    if (!current()) return;
    keepDetail(`${project}/${task}`, next);
    setDetail(next);
    setFailure("");
  }, (error) => setFailure(error.status === 404 ? "This task is not in this site's projects." : error.message), [project, task]);
  // ^ A silent task raises no `task` event: the manager's event on a stall reads it again.
  useEventLoad(["task", "manager"], load, (detail) => detail.project == null || (detail.project === project && (detail.task == null || detail.task === task)), [project, task]);
  // An approval or a decision changes the overview, not this task's files.
  const overview = store.tasks[project];
  useEffect(() => { if (detail) load(); }, [overview?.decisions?.[0]?.approval, overview?.for_you?.length]);
  // ^ A wait's sentence counts its minutes, and a wait raises no event: read it again each minute.
  const since = detail?.status?.since_unix_ms;
  useEffect(() => {
    if (since == null) return undefined;
    const timer = setInterval(load, STATUS_EVERY_MS);
    return () => clearInterval(timer);
  }, [since]);
  const action = useAction(project, task);
  const words = withChips(project);

  if (!detail) return failure ? html`<p class="error empty">${failure}</p>` : html`<${Loading} />`;

  const acting = can("task_act");
  const busy = Boolean(action.busy);
  const actions = detail.actions;
  const open = detail.to_check.filter((item) => item.state === "open");
  const button = (label, onClick, extra = {}) => html`
    <button class="button button-sm" type="button" disabled=${busy} onClick=${onClick} ...${extra}>${label}</button>`;
  const passAll = () => action.run("pass", { kind: "checks", ids: open.map((item) => item.id) });
  const buttons = acting ? [
    // ^ By hand: the owner's own session in the task's copy, with the worker's conversation.
    actions.includes("hand") && button(action.busy === "hand" ? "Taking over…" : "Take over", () => action.run("hand"), { title: "Stops the worker; you continue in its session" }),
    actions.includes("handback") && button(action.busy === "handback" ? "Handing back…" : "Hand back", () => action.run("handback")),
    open.length > 1 && button(action.busy === "pass" ? "Passing…" : "All passed", passAll),
  ].filter(Boolean) : [];
  // ^ The main checkout's changed files a land would overwrite, said before the press
  // (docs/tasks.md "Landing"); Land stays, it refuses until they are committed or stashed.
  const blocked = acting && actions.includes("land") && detail.land_blocked_by?.length > 0 && html`
    <p class="task-approval" role="note">Land stops: ${detail.default_branch} has uncommitted changes in ${detail.land_blocked_by.join(", ")}. Commit or stash them in the main checkout first.</p>`;
  const report = sections(detail.report);
  const entries = detail.timeline.entries;
  const landed = detail.state === "landed";
  const parts = landed ? [] : PARTS.filter((title) => report[title] != null && title !== "To check");
  const reportNoted = reportNote(report, detail, open.length > 0);
  return html`
    <section class="thread-state task-page" aria-label=${`Task ${task}`}>
        <p class="bar-state" data-tone=${statusTone(detail)}>#${task}${detail.status ? ` · ${detail.status.label}` : ""}</p>
        <${TaskStory} project=${project} detail=${detail} words=${words}>${buttons.length || blocked ? html`
          <div class="task-next" role="group" aria-label="Actions">
            <div class="actions">${buttons}</div>
            ${blocked}
          </div>` : null}</${TaskStory}>
        ${action.error && html`<p class="error" role="alert">${action.error}</p>`}

        ${landed && html`<${LandedReport} project=${project} detail=${detail} report=${report} words=${words} />`}
        ${detail.conflict && detail.overlaps.length ? html`
          <section class="task-section" aria-label="Shared files">
            <h2 class="task-heading">Shared files</h2>
            <ul class="task-overlaps">
              ${detail.overlaps.map((overlap) => html`
                <li key=${overlap.id}>
                  <${TaskChip} project=${project} id=${overlap.id} />
                  ${" "}${plural(overlap.count, "path")}${overlap.complete ? "" : " or more"}: <span class="path">${overlap.paths.join(", ")}</span>
                </li>`)}
            </ul>
          </section>` : null}
        ${parts.length > 0 && html`
          <details class="task-section task-fold">
            <summary class="task-heading fold-head"><${Icon} name="chevron" />Report${reportNoted && html`<span class="fold-note"> · ${reportNoted}</span>`}</summary>
            ${parts.map((title) => html`
              <section class="task-part" key=${title} aria-label=${title}>
                <h3 class="task-heading">${title}</h3>
                <div class="task-body"><${Markdown} text=${partBody(title, report[title])} words=${words} prose /></div>
              </section>`)}
          </details>`}
        ${detail.talk.length ? html`
          <details class="task-section task-fold">
            <summary class="task-heading fold-head"><${Icon} name="chevron" />Messages<span class="fold-note"> · ${detail.talk.length}</span></summary>
            <${Talk} project=${project} talk=${detail.talk} words=${words} />
          </details>` : null}
        <details class="task-section timeline">
          <summary class="task-heading fold-head"><${Icon} name="chevron" />History</summary>
          ${detail.usage?.turns > 0 && html`<p class="note task-usage">Usage: ${usageLine(detail.usage)}</p>`}
          ${detail.timeline.skipped ? html`<p class="note">${detail.timeline.skipped} earlier entries are not shown.</p>` : null}
          <ol class="timeline-list">
            ${entries.map((entry, index) => {
              const [what, more, tone] = described(entry);
              return html`
                <li key=${index}>
                  <span class="time">${clock(entry.unix_ms)}</span>
                  <span class="timeline-what" data-tone=${tone}>${what}</span>
                  ${more && html`<span class="timeline-more">${more}</span>`}
                </li>`;
            })}
          </ol>
        </details>
    </section>`;
}
