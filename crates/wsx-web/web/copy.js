// A private chat's changes in its own copy of the project: the card under the chat's rows, and
// what the owner does with them (docs/tasks.md "Private chats").
import { api, messageOf } from "./api.js";
import { Frame } from "./bubbles.js";
import { html, plural, useState } from "./lib.js";
import { Code } from "./markdown.js";
import { can } from "./store.js";
import { confirmDialog } from "./ui.js";

export const notApplied = (count) => `${plural(count, "file")} not applied`;

// `apply` takes the `seal` of the changes shown; `drop` deletes the copy.
export const copyAct = (project, chat, action, seal) =>
  api(`api/tasks/${project}/chats/${encodeURIComponent(chat)}/copy/${action}`, { method: "POST", json: { seal } });

const LETTER = { added: "A", changed: "M", deleted: "D" };

export function CopyCard({ project, chat, lead, changes, onDone }) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const files = changes.files ?? [];
  const total = (key) => files.reduce((sum, file) => sum + file[key], 0);
  const act = async (action) => {
    if (action === "drop" && !await confirmDialog({ title: `Drop ${lead}'s changes?`, text: "Its copy of the project is deleted. Your checkout does not change.", confirm: "Drop", danger: true })) return;
    setBusy(true);
    setFailure("");
    try {
      await copyAct(project, chat, action, changes.seal);
    } catch (refused) {
      setFailure(messageOf(refused));
    }
    setBusy(false);
    onDone();
  };
  return html`
    <${Frame} side="in" speaker="manager" first last attrs=${{ class: "bubble check-bubble", "data-in": "", "aria-label": `${lead}, changes` }}
      author=${html`<p class="bubble-author" aria-hidden="true">${lead}</p>`} head=${html`<p class="bubble-tag">Changes</p>`}>
      <div class="check-item" data-state="open">
        <div class="check-line">
          <div class="check-words">
            ${changes.error
              ? html`<p class="error need-error" role="alert">The copy cannot be read: ${changes.error}</p>`
              : html`<p class="check-task">${plural(files.length, "file")} changed in ${lead}'s copy · +${total("added")} −${total("removed")}</p>`}
            <ul class="copy-files" aria-label="Files">
              ${files.map((file) => html`
                <li key=${file.path}>
                  <details>
                    <summary><span class="copy-kind" title=${file.kind}>${LETTER[file.kind]}</span><span class="copy-path">${file.path}</span><span class="copy-stat">+${file.added} −${file.removed}</span></summary>
                    <div class="copy-patch"><${Code} source=${file.patch} language="diff" /></div>
                  </details>
                </li>`)}
            </ul>
            ${failure
              ? html`<p class="error need-error" role="alert">${failure}</p>`
              : !changes.error && html`<p class="check-state">Your checkout has not changed. Apply puts these in it, uncommitted.</p>`}
          </div>
          ${can("task_act") && html`<span class="check-acts copy-acts">
            <button class="button button-sm" type="button" data-tone="danger" disabled=${busy} onClick=${() => act("drop")}>Drop</button>
            ${!changes.error && html`<button class="button button-sm button-primary" type="button" disabled=${busy} onClick=${() => act("apply")}>Apply</button>`}
          </span>`}
        </div>
      </div>
    <//>`;
}
