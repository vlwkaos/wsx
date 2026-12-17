// Show-me context: what happens next to one task (from the record and the result), in plain
// words written by wsx, never by a model
// (docs/web-client-tasks.md "Task in its topic").
import { ago, html, Icon, lastSentence, useEffect, useState } from "./lib.js";
import { Markdown } from "./markdown.js";
import { useStore } from "./store.js";
import { agentWords, chainOf, live, rowLine, statusTone, taskLink, TaskChip, TaskTitle } from "./task-words.js";

// A summary is the current word on a task only while no new work runs after it: the worker's
// answer or result, not an older revision's.
export const summaryIsCurrent = (detail) => ["ready", "failed", "landed", "closed"].includes(detail.state)
  || ["owner", "plan", "check_run"].includes(detail.waiting?.on);

// ^ How often the age on an open sheet is said again; only the words change, nothing is read.
const AGE_EVERY_MS = 30_000;

const cut = (text, max) => text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text;
const fileName = (path) => path.replace(/\/+$/, "").split("/").pop();
const host = (url) => { try { return new URL(url).host; } catch { return cut(url, 40); } };
// A command without its leading `cd <dir> &&`, on one line.
const command = (text) => cut(text.replace(/^\s*cd\s+\S+\s*(?:&&|;)\s*/, "").split("\n")[0].trim(), 48);
// The tools both adapters log (claude: Read, Edit, Bash…; pi: read, bash, edit, write, grep, find,
// ls), by lower-case name: [words, how the argument reads], never a full path or a long command.
const TOOLS = {
  read: ["reading", fileName], edit: ["editing", fileName], multiedit: ["editing", fileName], notebookedit: ["editing", fileName],
  write: ["writing", fileName], bash: ["running", command], bashoutput: ["reading command output"], killshell: ["stopping a command"],
  grep: ["searching code"], glob: ["listing files"], find: ["listing files"], ls: ["listing files"],
  webfetch: ["fetching", host], websearch: ["searching the web"], task: ["asking a helper agent"], agent: ["asking a helper agent"],
  todowrite: ["updating its todo list"], skill: ["loading a skill"], toolsearch: ["looking up tools"],
};

// What a worker's newest log line says it does, in few words: a tool line ("Edit /a/b/task.js")
// as "editing task.js"; a tool of neither adapter's list by its name ("using Foo"); any other
// line, which wsx wrote, as it is, cut short.
export function doing(line) {
  const [name, ...rest] = line.trim().split(/\s+/);
  const argument = rest.join(" ");
  const tool = Object.hasOwn(TOOLS, name.toLowerCase()) ? TOOLS[name.toLowerCase()] : null;
  if (tool) return [tool[0], tool[1] && argument ? tool[1](argument) : ""].filter(Boolean).join(" ");
  // ^ A tool name is one token: capitalized or with a `_`/`:`/`.` (mcp__server__tool); wsx's own lines are sentences.
  if (/^(?:[A-Z][\w.:-]*|[a-z][a-z0-9]*[_:.][\w.:-]*)$/.test(name)) return `using ${name.split("__").pop()}`;
  return cut(line.trim(), 60);
}

// The progress line: the worker's newest tool, its own words, or the checks that run; none while
// the task waits (the status sentence under it says what for) or is ready.
function nowLine(detail, words) {
  const { now, running: checks, stuck } = detail.progress;
  if (detail.waiting) return null;
  if (detail.state === "checking" && checks?.length) return html`running ${cut(checks.join(", "), 60)}`;
  if (detail.state !== "working" && !stuck) return null;
  if (!now) return null;
  return now.said ? words(lastSentence(now.line)) : doing(now.line);
}

// The word on where the task stands: the status label, and for a landed task of a project that
// deploys, whether it is live (the ledger's deploy).
export function standing(detail) {
  const { deploy } = detail;
  if (detail.state !== "landed" || !deploy?.configured) return detail.status.label;
  return deploy.deployed ? "Live" : "Landed, not deployed yet";
}

// The state in one line: a dot, the word on where the task stands, an age and the model, muted,
// with the workflow steps and what the worker does now while it works (docs/web-client-tasks.md
// "Task in its topic").
function State({ detail, words }) {
  const [, setTick] = useState(0);
  const { stuck, last_unix_ms: last = 0, steps = [], step = 0 } = detail.progress ?? {};
  const ended = !detail.progress || ["ready", "failed"].includes(detail.state);
  // ^ The timer runs only while the age of the worker's last step shows.
  const aged = !ended && last > 0;
  useEffect(() => {
    if (!aged) return undefined;
    const timer = setInterval(() => setTick((tick) => tick + 1), AGE_EVERY_MS);
    return () => clearInterval(timer);
  }, [aged]);
  const tone = statusTone(detail);
  const model = agentWords(detail.agent);
  const since = aged ? last : detail.status.since_unix_ms;
  // ^ Checks run after the last step's result, so every step is done by then.
  const current = detail.state === "checking" ? steps.length : step;
  const working = detail.progress && ["working", "checking"].includes(detail.state);
  const now = working ? nowLine(detail, words) : null;
  return html`
    <p class="story-state">
      <span class="mark" data-tone=${tone} data-running=${live(detail) && !stuck ? "" : null} aria-hidden="true"></span>
      <span class="progress-health" data-tone=${tone}>${standing(detail)}</span>
      ${since > 0 && html` · <span class="progress-age">${ago(Date.now() - since)}</span>`}
      ${model && html` · <span class="story-meta" title="Model">${model}</span>`}
    </p>
    ${detail.status.ask && html`<div class="story-ask"><${Markdown} text=${detail.status.ask} words=${words} /></div>`}
    ${working && steps.length > 0 && html`
      <ol class="progress-steps" aria-label="Workflow steps">
        ${steps.map((name, index) => html`
          <li key=${name} data-done=${index < current ? "" : null} aria-current=${index === current ? "step" : null}>
            ${index < current && html`<${Icon} name="pass" />`}${name}
          </li>`)}
      </ol>`}
    ${now && html`<p class="progress-now">${now}</p>`}`;
}


// The open tasks of this task's group, in the list's order: the tasks it waits for above it,
// itself, the tasks that wait for it below; each a link with its number, title and the line
// under it as the list has it (wsx-core `chains`, read from the project's list: nothing here
// sorts or counts). Nothing when the task stands alone.
function Chain({ project, detail }) {
  const tasks = useStore().tasks[project]?.tasks ?? [];
  const rows = chainOf(tasks, detail);
  if (rows.length < 2) return null;
  return html`
    <section class="task-chain" aria-label="Chain">
      <h3 class="task-chain-title">Chain</h3>
      <ol>
        ${rows.map((task) => html`
          <li key=${task.id} data-nest=${task.flow.place.depth || null}>
            <a class="chain-row" href=${taskLink(project, task.id)} aria-current=${task.id === detail.id ? "page" : null}>
              <span class="row-main"><${TaskTitle} title=${task.title} id=${task.id} />
                <span class="row-context"><span class="row-glyph"><${Icon} name=${rowLine(task).glyph} /></span>${rowLine(task).text}</span></span>
            </a>
          </li>`)}
      </ol>
    </section>`;
}

// What the owner can act on in where the task goes (wsx-core `view::flow`, one fact a line): the
// tasks it waits on, and a landing into a parent task. A task that lands on its own branch (the
// default one: `into` is the record's `default_branch`) with nothing to wait for says nothing. The
// chain shows who waits for it.
function Flow({ project, detail }) {
  const { flow } = detail;
  if (!flow) return null;
  const chip = (id) => html`<${TaskChip} project=${project} id=${id} />`;
  const waits = [
    flow.after && html`<span key="after">${chip(flow.after.task)} to land, ${flow.after.because}</span>`,
    flow.held && html`<span key="held">held: ${flow.held}</span>`,
  ].filter(Boolean);
  // ^ `into` is set while the task is open.
  const lands = flow.into != null && flow.parent != null;
  const list = (rows) => rows.map((row, index) => html`${index > 0 && ", "}${row}`);
  return html`
    ${(waits.length > 0 || lands) && html`
      <dl class="facts task-flow" aria-label="Where it goes">
        ${waits.length > 0 && html`<dt>Waits on</dt><dd>${list(waits)}</dd>`}
        ${lands && html`<dt>Lands into</dt><dd>${chip(flow.parent)}</dd>`}
      </dl>`}
    <${Chain} project=${project} detail=${detail} />`;
}

// What a running task shows without a tap: what it waits on and why (the status sentence), what it
// will deliver (the `changed` lines of its last result, the plan step's) and its check runs so far
// (docs/design/task-asks/README.md "A running task").
function Running({ detail, words }) {
  const will = detail.result?.changed ?? [];
  const waits = detail.status.waits_on ? detail.status.rest : "";
  const checks = detail.checks ?? [];
  const failed = checks.filter((check) => check.exit !== 0).length;
  if (!waits && !will.length && !checks.length) return null;
  return html`
    ${waits && html`<div class="task-block"><h2 class="task-heading">Waiting on</h2><p>${waits}</p></div>`}
    ${will.length > 0 && html`<div class="task-block"><h2 class="task-heading">Will deliver</h2>
      <ul class="report-list">${will.map((line) => html`<li key=${line}><${Markdown} text=${line} words=${words} /></li>`)}</ul></div>`}
    ${checks.length > 0 && html`<div class="task-block"><h2 class="task-heading">Checks so far</h2>
      <p>${failed ? `${checks.length - failed} of ${checks.length} checks passed` : `${checks.length} checks passed`}</p></div>`}`;
}

// Where a task stands, atop its thread, under the title: the state in one line (with the model,
// muted), `facts` (a landed task's commit), the question when the task asks the owner, the worker's
// summary with its decisions, the actions (`children`), what a running task waits on, and where it
// goes only when that says something (docs/web-client-tasks.md "Task in its topic"). A landed task's
// summary is its What changed, below.
export function TaskStory({ project, detail, words, facts, children }) {
  const summary = summaryIsCurrent(detail) ? (detail.result?.summary ?? "").trim() : "";
  const decisions = detail.result?.decisions ?? [];
  const text = summary && detail.state !== "landed" && html`
    <div class="story-summary">
      <${Markdown} text=${summary} words=${words} />
      ${decisions.length ? html`<p>Decided: ${decisions.map((entry) => `${entry.choice} (${entry.reason})`).join("; ")}.</p>` : null}
    </div>`;
  const open = ["working", "checking", "waiting"].includes(detail.state);
  // ^ What comes next or what to do (a failure's "tell its chat", a delivery's artifacts): every state
  // but those whose `rest` only repeats the state line (a landing "on main", a closing); a wait says it
  // under "Waiting on" (`Running`).
  const repeats = detail.state === "closed" || (detail.state === "landed" && detail.status.label !== "Delivered");
  const next = !repeats && !detail.status.waits_on && detail.status.rest;
  return html`
    <section class="story" aria-label="Where this task stands">
      ${detail.title && html`<h1 class="story-title">${detail.title}</h1>`}
      <${State} detail=${detail} words=${words} />
      ${facts && html`<p class="story-meta">${facts}</p>`}
      ${next && html`<p class="story-next">${next}</p>`}
      ${text}
      ${children}
      ${open && html`<${Running} detail=${detail} words=${words} />`}
      <${Flow} project=${project} detail=${detail} />
    </section>`;
}
