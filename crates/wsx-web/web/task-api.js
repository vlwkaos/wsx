// Reading the task overviews and running a fixed action on a task or an open item, shared by the
// manager chat, the sheets and main.js (docs/web-client-tasks.md "Project screen").
import { api } from "./api.js";
import { state, update } from "./store.js";
import { toast } from "./ui.js";

// Every granted project's overview, or one project's. `missing` reads one project only when
// the read of every project (at the stream's open) ended without it.
let readingAll = null;
export async function loadTasks(project, { missing = false } = {}) {
  try {
    if (project == null) {
      readingAll = api("api/tasks");
      const all = await readingAll;
      all.forEach(noteDecisions);
      update({ tasks: Object.fromEntries(all.map((overview) => [overview.project, overview])) });
    } else {
      if (missing) {
        if (!readingAll) return;
        await readingAll.catch(() => {});
        if (state.tasks[project]) return;
      }
      const overview = await api(`api/tasks/${project}`);
      noteDecisions(overview);
      update({ tasks: { ...state.tasks, [project]: overview } });
    }
  } catch { /* the next tasks event brings it */ }
}

// An approved action that failed or did not run is a failure the owner acts on: it stays until
// dismissed. A run under way is neither; its end is a line in the chat. Decisions seen before this page loaded say nothing, and neither does one the
// owner gave in the chat: the manager runs that action itself and replies with its result.
const seenDecisions = new Map();
const FAILURES = new Set(["failed", "not_run"]);
export function noteDecisions(overview) {
  const known = seenDecisions.get(overview.project);
  // ^ A decision seen stays seen: an older read that comes late, or one that lacks it for a moment, does not make it new again.
  seenDecisions.set(overview.project, new Set([...(known ?? []), ...(overview.decisions ?? []).map((decision) => decision.approval)]));
  if (!known) return;
  for (const decision of overview.decisions ?? []) {
    if (known.has(decision.approval) || !decision.approved || decision.owner_said != null
      || !FAILURES.has(decision.state)) continue;
    const what = decision.session
      ? `run ${decision.approval} (session ${decision.session})`
      : [decision.action, decision.task != null && `#${decision.task}`].filter(Boolean).join(" ");
    toast(`${what.charAt(0).toUpperCase()}${what.slice(1)} did not run: ${decision.outcome}`, { failure: true });
  }
}

// One fixed action. What came of it stays where it was pressed, from the next read. A Land the
// host took but has not done (its checks run again, a conflict is being resolved) leaves nothing
// there: the host's own words are said.
export async function act(project, item, action) {
  const path = item.kind === "approval" ? `approvals/${item.approval}/${action}`
    : item.kind === "question" ? `asks/${item.ask}/${action}`
    : `t/${item.task}/${action}`;
  const post = (at) => api(`api/tasks/${project}/${at}`, { method: "POST", json: {} });
  // ^ All passed passes the task's own open items, one by one.
  if (item.kind === "checks") for (const id of item.ids) await post(`checks/${id}/pass`);
  else {
    const answer = await post(path);
    if (action === "land" && answer?.state !== "landed") {
      toast(`#${item.task}: ${answer?.message}`);
      await loadTasks(project);
      return false;
    }
  }
  await loadTasks(project);
}
