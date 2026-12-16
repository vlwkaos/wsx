// Reading the task overviews and running a fixed action on a task or an open item, shared by the
// manager chat, the sheets and main.js (docs/web-client-tasks.md "Project screen").
import { api } from "./api.js";
import { state, update } from "./store.js";
import { toast } from "./ui.js";

// Every granted project's overview, or one project's. `missing` reads one project only when
// the read of every project (at the stream's open) ended without it.
/** @type {Promise<import("../web-types/replies").Overview[]> | null} */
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

// A row action's answer changes the stored overview at once: `patch` is set on the chat's row, so
// Home draws it in the same frame. The overview is read again in the background; a failed POST throws
// before any change, and the row stays.
/** @param {string} project @param {string} name @param {Record<string, unknown>} patch */
function markChat(project, name, patch) {
  const overview = state.tasks[project];
  if (!overview) return;
  update({ tasks: { ...state.tasks, [project]: { ...overview, chats: overview.chats.map((chat) => (chat.name === name ? { ...chat, ...patch } : chat)) } } });
}

/** The owner's Dismiss on a Home row: the row leaves Home (`listed: false`); a new message brings it back. */
export async function dismissChat(project, name) {
  const answer = await api(`api/tasks/${project}/chats/${encodeURIComponent(name)}/dismiss`, { method: "POST" });
  markChat(project, name, { listed: answer.listed });
  loadTasks(project);
}

/** The owner's folder for a Home row (null: no folder). */
export async function fileChat(project, name, folder) {
  const answer = await api(`api/tasks/${project}/chats/${encodeURIComponent(name)}/folder`, { method: "POST", json: { folder } });
  markChat(project, name, { folder: answer.folder });
  loadTasks(project);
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
  if (item.kind === "approval") await api(`api/tasks/${project}/approvals/${item.approval}/${action}`, { method: "POST", json: {} });
  else if (item.kind === "question") await api(`api/tasks/${project}/asks/${item.ask}/dismiss`, { method: "POST", json: {} });
  else {
    const answer = await api(`api/tasks/${project}/t/${item.task}/${action}`, { method: "POST", json: {} });
    if (action === "land" && answer.state !== "landed") {
      toast(`#${item.task}: ${answer.message}`);
      await loadTasks(project);
      return false;
    }
  }
  await loadTasks(project);
}
