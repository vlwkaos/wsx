// The project's To check list: what only a person can check of the landed tasks, passed or
// failed at the owner's own time (docs/tasks.md "To check", docs/web-client-tasks.md "To check").
import { api } from "./api.js";
import { html, Icon, useEffect, useRef, useState } from "./lib.js";
import { can, useStore } from "./store.js";
import { loadTasks } from "./task-api.js";
import { TaskChip } from "./task-words.js";
import { Capture } from "./viewer.js";
import { markFound } from "./reply.js";
import { SheetPage, useSheetRead } from "./ui.js";

// Pass, fail or skip item `id` as the owner; the project's overview is read again.
async function decideCheck(project, id, decision) {
  const answer = await api(`api/tasks/${project}/checks/${id}/${decision}`, { method: "POST", json: {} });
  loadTasks(project);
  return answer;
}

// The first line of an item's check as a chat quote of it, cut as the server cuts a message's
// (wsx-core `first_line`): what the item's bubble carries as `data-quote`, and what a reply to the
// item shows over the composer. A reply of only "x" skips an open item; other words close it as
// replied, with the words as its note (`item_reply`, wsx-core).
export function checkQuote(item) {
  const line = item.check.split("\n").map((each) => each.trim()).find(Boolean) ?? "";
  const chars = [...line];
  return chars.length <= 120 ? line : `${chars.slice(0, 119).join("").trimEnd()}…`;
}

// Where a person looks: a link when it is a URL or a page path, else the words.
function Place({ where }) {
  if (!where) return null;
  const link = /^(https?:\/\/|\/|#)/.test(where);
  return html`<dt>Look at</dt><dd>${link
    ? html`<a href=${where} target="_blank" rel="noopener">${where}</a>`
    : where}</dd>`;
}

// One item: the task chip with what the task did as its title, then the check, where to look,
// its capture and when it passes as labeled lines. Reply, Fail and Pass are icons in one place
// on every item: the bottom right on a phone, a column right of the words on a wide screen.
// Pass and Fail close the item at once and open nothing. Reply opens the item's task thread with
// its composer focused (`onReply`, tasks.js `replyTo`), which keeps this item as what the words
// answer (the say request's `quote`): the sent words close it as replied and are the manager's note; a reply
// of only "x" skips it.
// `revision` is the task's current one: an item of an older revision names its own.
// `tag`: an `li` in the list, a `div` in its chat bubble (bubbles.js `CheckBubble`).
export function CheckRow({ project, item: listed, revision, onChanged, onReply, tag = "li" }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // ^ The decision answers with the item's new state; a chat bubble has no list to read again.
  const [decided, setDecided] = useState(null);
  const item = decided?.id === listed.id && listed.state === "open" ? decided : listed;
  const decide = async (decision) => {
    setBusy(true);
    setError("");
    try {
      const answer = await decideCheck(project, item.id, decision);
      setDecided({ ...item, ...answer.changed?.find((changed) => changed.id === item.id), state: { pass: "passed", fail: "failed" }[decision] });
      onChanged?.();
    } catch (failure) {
      setError(failure.message);
    }
    setBusy(false);
  };
  const acting = can("task_act") && item.state === "open";
  // ^ The dialog closes first, as the Answer of task.js does, so the composer can take the focus.
  const reply = (event) => {
    event.currentTarget.closest("dialog")?.close();
    onReply(checkQuote(item), item.id);
  };
  const older = revision != null && item.revision !== revision ? ` (r${item.revision})` : "";
  // ^ A video capture shows its poster (or a blank frame) with a play mark; the viewer plays it.
  // The poster is the first video's.
  const firstVideo = item.captures?.findIndex((name) => name.endsWith(".mp4"));
  const did = item.did ?? item.title;
  return html`
    <${tag} class="check-item" data-check=${item.id} data-state=${item.state} data-gallery>
      <div class="check-line">
        <div class="check-words">
          <p class="check-task"><${TaskChip} project=${project} id=${item.task} /> ${did}</p>
          <dl class="facts check-facts">
            <dt>Check</dt><dd class="check-what">${item.check}${older}</dd>
            <${Place} where=${item.where} />
            <dt>Passes if</dt><dd class="check-pass">${item.pass_if}</dd>
          </dl>
          ${item.capture_removed && html`<p class="check-state">Capture removed</p>`}
          ${item.captures && !item.capture_removed && html`
            <div class="check-strip">
              ${item.captures.map((name, slot) => {
                const href = `api/tasks/${project}/checks/${item.id}/capture/${slot}`;
                const video = name.endsWith(".mp4");
                const poster = slot === firstVideo && item.poster ? `api/tasks/${project}/checks/${item.id}/poster` : undefined;
                return html`<${Capture} key=${slot} href=${href} download=${`${href}?download=1`} video=${video} poster=${poster} size=${item.capture_sizes?.[slot]}
                  label=${`${video ? "Video" : "Capture"} ${item.captures.length > 1 ? `${slot + 1} of ${item.captures.length} ` : ""}of: ${item.check}`} />`;
              })}
            </div>`}
          ${item.state === "failed" && html`<p class="check-state">Failed${item.note ? `: ${item.note}` : ""}${item.fix_task != null ? html` · <${TaskChip} project=${project} id=${item.fix_task} /> fixes it` : null}</p>`}
          ${item.state === "passed" && html`<p class="check-state">Passed${item.note ? `: ${item.note}` : ""}</p>`}
          ${item.state === "replied" && html`<p class="check-state">Replied: ${item.note}</p>`}
          ${item.state === "skipped" && html`<p class="check-state">Skipped</p>`}
        </div>
        ${acting && html`
          <span class="check-acts">
            ${onReply && html`<button class="icon-button button-sm check-act" type="button" disabled=${busy} title="Reply"
              aria-label=${`Reply: ${item.check}`} onClick=${reply}><${Icon} name="reply" /></button>`}
            <button class="icon-button button-sm check-act" type="button" data-tone="danger" disabled=${busy} title="Fail"
              aria-label=${`Fail: ${item.check}`} onClick=${() => decide("fail")}><${Icon} name="fail" /></button>
            <button class="icon-button button-sm check-act" type="button" data-tone="accent" disabled=${busy} title="Pass"
              aria-label=${`Pass: ${item.check}`} onClick=${() => decide("pass")}><${Icon} name="pass" /></button>
          </span>`}
      </div>
      ${error && html`<p class="error need-error" role="alert">${error}</p>`}
    </${tag}>`;
}

// Every open item of the project in its sheet, oldest first, with All passed in the top bar.
// `item`: the item a reservoir row opened, scrolled to and marked once the list is in.
export function ChecksPage({ project, item = null, room = null, onClose, onReply, grip }) {
  const store = useStore();
  // ^ The overview counts the open items; a change anywhere reads the list again.
  const count = store.tasks[project]?.to_check;
  // ^ Over a chat's window, its own items.
  const [list, failure, read] = useSheetRead(`api/tasks/${project}/checks${room ? `?chat=${encodeURIComponent(room)}` : ""}`, { again: [count] });
  const items = list?.open ?? null;
  const [busy, setBusy] = useState(false);
  const [passFailure, setPassFailure] = useState("");
  const scroll = useRef();
  // ^ After the frame that finds the sheet shown: `grip.ready` shows it in a later commit, and a
  // closed dialog cannot scroll.
  useEffect(() => {
    const node = item && items && scroll.current?.querySelector(`.check-item[data-check="${item}"]`);
    if (!node) return undefined;
    let frame, frames = 0;
    const show = () => {
      if (!node.closest("dialog")?.open && ++frames < 60) {
        frame = requestAnimationFrame(show);
        return;
      }
      node.scrollIntoView({ block: "center" });
      markFound(node);
    };
    frame = requestAnimationFrame(show);
    return () => cancelAnimationFrame(frame);
  }, [item, items !== null]);
  const passAll = async () => {
    setBusy(true);
    setPassFailure("");
    try {
      // ^ All passed passes what the sheet lists: the project's call only when the sheet lists them all.
      if (room) for (const each of items) await api(`api/tasks/${project}/checks/${each.id}/pass`, { method: "POST", json: {} });
      else await api(`api/tasks/${project}/checks/all/pass`, { method: "POST", json: {} });
      loadTasks(project);
      await read();
    } catch (error) {
      setPassFailure(error.message);
    }
    setBusy(false);
  };
  return html`
    <${SheetPage} grip=${grip} onClose=${onClose} scroll=${scroll} loaded=${items !== null} failure=${failure}
      tools=${items?.length > 0 && can("task_act") && html`
        <div class="bar-tools">
          <button class="button check-all" type="button" disabled=${busy} onClick=${passAll}>${busy ? "Passing…" : "All passed"}</button>
        </div>`}
      bar=${html`<span class="bar-label">To check</span>
        ${items && html`<span class="bar-state">${items.length ? `${items.length} open` : "nothing open"}</span>`}`}>
      ${passFailure && html`<p class="error" role="alert">${passFailure}</p>`}
      ${!items?.length ? html`<p class="empty">Nothing to check.</p>`
        : html`
          <ul class="check-list" aria-label="Items to check">
            ${items.map((item) => html`<${CheckRow} key=${item.id} project=${project} item=${item} onChanged=${read} onReply=${onReply} />`)}
          </ul>`}
    </${SheetPage}>`;
}
