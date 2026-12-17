// What a deploy's end note opens onto (docs/web-client.md "Deploy note"): the tasks it put live,
// each a link to its thread, and the commits it shipped; a failed run's output besides. The note's
// row has the tasks, the range and `at` (wsx-core `DeployEnd`); the commits and the output are read
// from `api/tasks/<project>/deploy`.
import { api } from "./api.js";
import { html, clock } from "./lib.js";
import { useSheetRead, SheetPage } from "./ui.js";
import { taskLink, TaskChip, TaskTitle, withChips, WORDS } from "./task-words.js";
import { sheetHash, useStore } from "./store.js";

export const deployWords = ({ release, ok }) => (release ? (ok ? "Released" : "Release failed") : ok ? "Deployed" : "Deploy failed");

// The note: one line as any note, its mark in the accent (done) or danger color. Each `#n` it put live opens that
// task in its topic; its time opens the Deploy sheet (the tasks, the commits, a failed run's output).
export const DeployNote = ({ project, row }) => html`
  <p class="note"><span style=${`color: var(--color-${row.deploy.ok ? "accent" : "danger"})`}>${row.text.slice(0, 1)}</span>${withChips(project)(row.text.slice(1))} · <a class="note-time" href=${sheetHash(project, "deploy", row.key)}>${clock(row.at)} ›</a></p>`;

export function DeployPage({ project, item: key, rows = [], onClose, grip }) {
  const row = rows.find((candidate) => candidate.key === key);
  const deploy = row?.deploy;
  const tasks = useStore().tasks[project]?.tasks ?? [];
  const [read, failure] = useSheetRead(() => (deploy ? api(`api/tasks/${project}/deploy`, { query: { commit: deploy.commit, since: deploy.since, at: deploy.at || undefined } }) : Promise.resolve(null)), [key]);
  const commits = read?.commits ?? [];
  const title = deploy ? deployWords(deploy) : "Deploy";
  return html`
    <${SheetPage} grip=${grip} onClose=${onClose} className="deploy-view" loaded=${Boolean(read) || !deploy} failure=${failure}
      bar=${html`<span class="bar-label">${title}</span><span class="task-number">${deploy?.commit.slice(0, 8)} · ${row && clock(row.at)}</span>`}>
      ${!deploy ? html`<p class="empty">That deploy is no longer in the chat</p>` : html`
        ${deploy.live.length > 0 && html`
          <section aria-label="Put live">
            <h3 class="deploy-part-title">Put live</h3>
            <ul class="rows">
              ${deploy.live.map((id) => {
                const task = tasks.find((candidate) => candidate.id === id);
                return html`<li class="row" key=${id}>
                  <a class="row-link" href=${taskLink(project, id)}>${task
                    ? html`<${TaskTitle} title=${task.title} id=${id} state=${WORDS[task.stage] ?? ""} />`
                    : html`<${TaskChip} project=${project} id=${id} />`}</a>
                </li>`;
              })}
            </ul>
          </section>`}
        ${read?.output && html`<section aria-label="Output"><h3 class="deploy-part-title">Output</h3><pre class="deploy-output" tabindex="0">${read.output}</pre></section>`}
        ${commits.length > 0 && html`
          <section aria-label="Commits">
            <h3 class="deploy-part-title">Commits</h3>
            <ul class="rows">
              ${commits.map((commit) => html`<li class="row deploy-commit" key=${commit.id}><span class="commit-id">${commit.id}</span><span class="row-label">${commit.subject}</span></li>`)}
            </ul>
            ${read?.more && html`<p class="note">and more before these</p>`}
          </section>`}
        ${!deploy.live.length && !commits.length && !read?.output && html`<p class="empty">Nothing is recorded for this deploy</p>`}`}
    </${SheetPage}>`;
}
