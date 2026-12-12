// Inbox: every session by what it needs: your answer, nothing yet, a look, or nothing at all.
// The home screen without task_view; with it, the Sessions tab (#/sessions) beside home.
import { api, messageOf } from "./api.js";
import { elapsed, html, Icon, Loading, useNow, useState } from "./lib.js";
import { can, isNew, listedSessions, sessionLink, shows, stateOf, useStore } from "./store.js";
import { toast } from "./ui.js";
import { slideRow } from "./interact.js";

// One session. Left: a state mark. Middle: the work first, project › worktree, then the
// session and its provider, and for a working session what it does. Right: the state
// word and, while working, the time. Each level has one look (docs/web-client.md "Screens").
// `place` drops what a heading above already names: "project" (the inbox's project
// groups) or "worktree" (a project's worktree list).
export function SessionRow({ session, now, current, place }) {
  const status = stateOf(session);
  const fresh = status.group === "finished" && isNew(session);
  const branch = session.branch || "detached";
  let identity;
  if (place === "worktree") identity = html`<span class="row-session-name">${session.label}</span>`;
  else if (place === "project") identity = html`<span class="row-worktree">${branch}</span>`;
  else identity = html`<span class="row-project">${session.project.name}</span><span class="row-sep" aria-hidden="true">›</span><span class="row-worktree">${branch}</span>`;
  const context = [place !== "worktree" && session.label, session.agent?.provider ?? "shell"].filter(Boolean).join(" · ");
  const [removing, setRemoving] = useState(false);
  // ^ Slide the row left to show Remove (docs/web-client.md "Screens"). The slide
  // is the confirmation: one stray tap removes nothing. The row goes when wsxd says so.
  const remove = async () => {
    setRemoving(true);
    try {
      await api(`api/sessions/${session.id}`, { method: "DELETE" });
    } catch (failure) {
      toast(messageOf(failure), { failure: true });
      setRemoving(false);
    }
  };
  // ^ The owner's hand session of a task closes with its handback (docs/tasks.md "By hand").
  const removable = can("session_start") && !/^task-\d+-hand$/.test(session.label);
  return html`
    <li class=${removable ? "row row-slide" : "row"} ref=${removable ? slideRow : null}>
      <a class="row-link" href=${sessionLink(session)} aria-current=${current ? "page" : null}>
        <span class="mark" data-tone=${status.tone} data-running=${status.key === "working" ? "" : null} aria-hidden="true"></span>
        <span class="row-main">
          <span class="row-work">${identity}</span>
          ${context && html`<span class="row-context">${context}</span>`}
          ${status.key === "working" && session.activity && html`<span class="row-activity">${session.activity}</span>`}
        </span>
        <span class="row-state" data-tone=${status.tone}>
          <span>${status.word}${fresh ? html`${" "}<span class="new">new</span>` : null}</span>
          ${status.key === "working" && session.state_since_unix_ms != null && html`<span class="time">${elapsed(now - session.state_since_unix_ms)}</span>`}
        </span>
      </a>
      ${removable && html`<button class="row-remove" type="button" disabled=${removing} onClick=${remove}
        aria-label=${`Remove session ${session.label}`} title="Remove"><${Icon} name="fail" /></button>`}
    </li>`;
}

// Starts a session in `worktree`, or in the project's main checkout without one.
// A + icon. Where the page can type into a terminal it starts a plain shell in the terminal:
// the owner starts any agent there, and the chat follows the agent that reports. Without
// terminal input it starts the site's agent (docs/web-client.md "Sessions").
export function NewSession({ project, worktree }) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  if (!can("session_start")) return null;
  // ^ The name says what the + does: a session, not a project or a worktree.
  const name = `New session in ${worktree ? worktree.branch || "detached" : project.name}`;
  const create = async (shell) => {
    setBusy(true);
    setError("");
    try {
      const created = await api("api/sessions", { method: "POST", json: { project: project.id, worktree: worktree?.id, label: shell ? "shell" : "chat", shell } });
      location.hash = `#/s/${created.session_id}/${!shell && shows("chat") ? "chat" : "terminal"}`;
    } catch (failure) {
      setError(messageOf(failure));
    }
    setBusy(false);
  };
  const shell = can("terminal_input");
  const action = html`<button class="icon-button new-session" type="button" disabled=${busy} onClick=${() => create(shell)} aria-label=${name} title=${name}><${Icon} name="plus" /></button>`;
  return html`
    ${action}
    ${error && html`<span class="error" role="alert">${error}</span>`}`;
}

const SECTIONS = [["needs", "Needs you"], ["running", "Running"], ["finished", "Finished"]];

export function Inbox({ rail }) {
  const store = useStore();
  // Every session but task workers and the manager, which their task and their project's
  // chat show. A shell has no state group: it is listed with its project.
  const sessions = listedSessions(store.sessions);
  const now = useNow(sessions.some((session) => stateOf(session).key === "working"));
  const currentId = Number(location.hash.split("/")[2]) || null;
  // ^ Sessions of one project name it once, not on every row (the rule of a project heading).
  const one = new Set(sessions.map((session) => session.project.id)).size === 1;
  const row = (session, place = one ? "project" : undefined) => html`<${SessionRow} key=${session.id} session=${session} now=${now} current=${rail && session.id === currentId} place=${place} />`;
  const grouped = (group) => sessions.filter((session) => stateOf(session).group === group);
  // ^ The newest finish first, by when the session reached its state. Seeing a session
  // never changes that time, so opening one and coming back moves no row.
  const finished = grouped("finished").sort((left, right) =>
    right.state_since_unix_ms - left.state_since_unix_ms || left.id - right.id);
  const rest = sessions.filter((session) => [null, "rest"].includes(stateOf(session).group));
  // ^ Every project shows where a session can start, so one with no session left keeps its +.
  const projects = store.projects.filter((project) =>
    can("session_start") || rest.some((session) => session.project.id === project.id));
  let body;
  if (!store.daemon) {
    body = html`<p class="empty">wsx is not running on the host. Sessions return when it starts.</p>`;
  } else if (!store.loaded) {
    body = html`<${Loading} />`;
  } else if (!sessions.length && !projects.length) {
    body = html`
      <p class="empty">No session is open.</p>`;
  } else {
    const lists = SECTIONS.map(([group, title]) => [group, title, group === "finished" ? finished : grouped(group)]).filter(([, , list]) => list.length);
    body = html`
      ${lists.map(([group, title, list]) => html`
        <section key=${group} aria-label=${title}>
          <h2 class="label">${title}</h2>
          <ul class="rows">${list.map((session) => row(session))}</ul>
        </section>`)}
      ${projects.length ? html`
        <section aria-label="Sessions">
          ${lists.length > 0 && html`<h2 class="label">Sessions</h2>`}
          ${projects.map((project) => html`
            <div class="group" key=${project.id}>
              <div class="group-head"><span class="group-name">${project.name}</span><${NewSession} project=${project} /></div>
              <ul class="rows">${rest.filter((session) => session.project.id === project.id).map((session) => row(session, "project"))}</ul>
            </div>`)}
        </section>` : null}`;
  }
  // ^ With task_view, Home lists chats; the projects are one step from the sessions (docs/web-client.md "Projects").
  const top = !rail && (can("task_view") ? html`
    <div class="home-top">
      <h1 class="title">Sessions</h1>
      <a class="link-action" href="#/projects">Projects</a>
    </div>` : html`<h1 class="title">Inbox</h1>`);
  return html`
    <div class="page">
      ${top}
      <div class="scroll">${body}</div>
    </div>`;
}
