// The For you page: what waits for the owner in every chat, grouped by chat (docs/web-client-tasks.md
// "Home"). The rows are the For you pill's (tasks.js `TaskAskRow`, `NeedRow`) from `api/tasks/for-you`.
// A task and a question open their thread (`#/c/<chat>/thread/<key>`, docs/design/task-threads.md).
import { html, Loading, plural } from "./lib.js";
import { Back } from "./ui.js";
import { threadHash, useStore } from "./store.js";
import { useForYou } from "./task-api.js";
import { itemKey, NeedRow, TaskAskRow } from "./tasks.js";
import { needing } from "./task-words.js";
import { forYouWords } from "./trays.js";

const none = () => {};

export function ForYou() {
  const store = useStore();
  const chats = useForYou();
  const { total } = forYouWords(chats ?? []);
  let body;
  if (!chats) body = html`<${Loading} />`;
  else if (!total) body = html`<p class="empty">Nothing waits for you.</p>`;
  else {
    body = html`
      <div class="reservoir foryou">
        <ul class="reservoir-list" aria-label="For you">
          ${chats.map((entry) => {
            const project = store.projects.find((each) => each.id === entry.project);
            const others = needing(entry).filter((item) => item.kind === "approval" || item.kind === "ask");
            const thread = (key) => { location.hash = threadHash(entry.chat, key); };
            return html`
              <li class="reservoir-band" data-band="chat" key=${`band-${entry.project}-${entry.chat}`}>${project?.name} › ${entry.shown ?? entry.chat}</li>
              ${(entry.task_asks ?? []).map((need) => html`<${TaskAskRow} key=${`${entry.project}-${itemKey(need)}`} need=${need} onOpen=${thread} />`)}
              ${others.map((item, index) => html`<${NeedRow} key=${`${entry.project}-${itemKey(item)}`} project=${entry.project} item=${item} index=${index} onActing=${none} onFailed=${none}
                onReply=${() => thread(`reply-${item.id}`)} onShow=${() => thread(`reply-${item.id}`)} />`)}`;
          })}
        </ul>
      </div>`;
  }
  return html`
    <div class="page manager">
      <header class="bar">
        <${Back} fallback="#/" />
        <div class="bar-title">
          <span class="bar-label">For you</span>
          ${total > 0 && html`<span class="bar-state">${plural(total, "item")}</span>`}
        </div>
      </header>
      <div class="scroll">${body}</div>
    </div>`;
}
