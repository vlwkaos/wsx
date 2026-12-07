// The words and marks of tasks, shared by the manager chat, the sheets and the lists: the stage
// and status of a task in words and tone, the `#n` chip, the skill words and `withChips` (docs/web-client-tasks.md).
// ^ Imports nothing from tasks.js, so the screens that show a task need not import the manager.
import { api } from "./api.js";
import { html, useEffect, useRef, useState } from "./lib.js";
import { can, sheetHash, state, update, useStore } from "./store.js";

// Motion only where the user allows it (the no-preference block of app.css); under reduce,
// nothing moves and nothing waits for an animation to end.
export const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
export const LEAVE_MS = 200;

// True for `ms` after `flag` stops holding, so a thing can play its exit.
function useAfter(flag, ms) {
  const [after, setAfter] = useState(false);
  const was = useRef(flag);
  useEffect(() => {
    if (was.current && !flag && !calm()) {
      setAfter(true);
      setTimeout(() => setAfter(false), ms);
    }
    was.current = flag;
  }, [flag]);
  return after;
}

// The three states the owner sees, and the tone that repeats each (docs/web-client-tasks.md);
// the server maps the store's states to them. Working has its own color.
const STAGES = {
  working: ["working", "working"], needs_you: ["needs you", "attention"], done: ["done", "muted"], closed: ["closed", "muted"],
};
export const taskStage = (task) => STAGES[task?.stage] ?? [task?.stage ?? "", "muted"];
export const taskLink = (project, task) => sheetHash(project, "task", task);

// ^ A task whose worker's turn runs: nothing else holds it (the server's `status.waits_on`,
// wsx-core `status::waits_on`, holder `host`). Its dot pulses; a ready task, a plan, a worker
// that waits on its check-run, a hand-off, a limit or its checks keep a calm dot.
export const live = (task) => task?.status?.waits_on?.kind === "host";

// A task's row in a list or a chain: the glyph (play while its worker or its checks run, else
// pause) and the line under its title, `status.label` and `flow.phrase` (wsx-core). The order
// and the groups are the server's `flow.place` (wsx-core `chains`): nothing here sorts or counts.
export const rowLine = (task) => ({
  glyph: ["host", "check"].includes(task.status?.waits_on?.kind) ? "play" : "pause",
  text: [task.status?.label, task.flow?.phrase, agentWords(task.agent)].filter(Boolean).join(" · "),
});
// ^ The Tasks list's bands: who has the ball. What waits for the owner is the For you list's, not a band.
export const BANDS = { moving: "Moving", waiting: "Waiting" };
// What waits for the owner in an overview (or a chat's entry of the For you list), in the server's
// order: its needs, then its open questions as items of kind `ask` (docs/web-client-tasks.md "Project screen").
export const needing = (body) => [...(body?.needs ?? []), ...(body?.asks ?? []).map((ask) => ({ kind: "ask", id: ask.id, label: ask.quote }))];
// The open tasks in `task`'s group, in the list's order: upstream, itself, downstream.
export const chainOf = (tasks, task) => {
  const root = task?.flow?.place?.root;
  return root == null ? [] : tasks.filter((other) => other.flow?.place?.root === root);
};

// `#12` in any text: the number and a state dot, the state in its accessible name and the
// title on hover. The title shows in the sheet and the reservoir, not in the text. Another
// project's task (`name`) shows its project too: "shopfront #34".
export function TaskChip({ project, id, name = "" }) {
  const store = useStore();
  const task = store.tasks[project]?.tasks.find((candidate) => candidate.id === id);
  const label = `${name}${name && " "}#${id}`;
  if (!task) return html`<a class="task-chip" href=${taskLink(project, id)}>${label}</a>`;
  return html`
    <a class="task-chip" href=${taskLink(project, id)} title=${task.title} aria-label=${`${label}, ${taskStage(task)[0]}`}>
      <${StateMark} task=${task} />${label}
    </a>`;
}

// A task's state dot (`live`). A task that stops running settles its dot once instead of
// snapping from the pulse.
function StateMark({ task }) {
  const pulse = live(task);
  const settle = useAfter(pulse, LEAVE_MS * 3);
  return html`<span class="mark" data-tone=${taskStage(task)[1]} data-running=${pulse ? "" : null} data-settle=${settle ? "" : null} aria-hidden="true"></span>`;
}

// A task in a list: its title first, then its number, small and muted, never cut. `state` is
// for a screen reader, where the row's dot shows it.
export const TaskTitle = ({ title, id, state }) => html`
  <span class="row-title"><span class="row-label">${title}</span><span class="task-number">#${id}</span>${state && html`<span class="visually-hidden">, ${state}</span>`}</span>`;

// The names of the owner's skills, read once per project when a screen first shows its words.
// ^ The list needs task_act, as the composer it fills: a device that only views asks for nothing.
const skillReads = new Set();
function readSkills(project) {
  if (!can("task_act") || skillReads.has(project)) return;
  skillReads.add(project);
  api(`api/tasks/${project}/mentions`).then(
    (value) => update({ skills: { ...state.skills, [project]: value.skills.map((skill) => skill.name) } }),
    // ^ Not read: the words stay plain; the next load of the page asks again.
    () => {},
  );
}

// `text` cut at its skill words: plain strings, and `{ word, name }` for `/<name>` (or the same
// with `owner:`, as a workflow step writes it) of one of the owner's skills `names`, at the start
// or after a space, never a part of a path (docs/web-client-tasks.md "Project screen").
// ^ The terminal's rule: crates/wsx/src/ui/chat_markdown.rs `mentions`.
export function skillCuts(text, names = []) {
  const parts = [];
  let from = 0;
  for (const found of text.matchAll(/(?:\/(?:owner:)?|owner:)([\w-]+(?:[.:][\w-]+)*)(?![\w\/-]|[.:][\w-])/g)) {
    const [word, name] = found;
    if (/\S/.test(text[found.index - 1] ?? "") || !names.includes(name)) continue;
    parts.push(text.slice(from, found.index), { word, name });
    from = found.index + word.length;
  }
  parts.push(text.slice(from));
  return parts.filter((part) => part !== "");
}

// One text-to-nodes function per project and sender, so the markdown of a message is parsed
// once: `#n` becomes a chip, "<project> #n" a chip of that granted project's task, "project
// overview" a link to it, and a skill word reads `/<name>` in the accent colour. `source` is the
// project whose manager wrote the text: its bare `#n` is that project's task, and plain text when the site does not grant it
// (docs/web-client-tasks.md "Project screen").
const chipWords = new Map();
const escaped = (name) => name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
export function withChips(project, source = null) {
  const named = state.projects.filter((other) => other.name).sort((left, right) => right.name.length - left.name.length);
  const skills = state.skills[project];
  if (!skills) readSkills(project);
  const key = `${project}/${source}/${named.map((other) => `${other.id}:${other.name}`)}/${skills}`;
  if (!chipWords.has(key)) {
    // ^ Whose a bare `#n` is: this project's, the sender's, or none (a sender the site does not grant).
    const bareOwner = source == null ? project : named.find((other) => other.name === source)?.id;
    const find = new RegExp(`${named.length ? `(${named.map((other) => escaped(other.name)).join("|")})[ \\t]+#(\\d+)\\b` : "(?!)()()"}|#(\\d+)\\b|\\bproject overview\\b`, "gi");
    const chip = (owner, id) => html`<${TaskChip} project=${owner} id=${Number(id)} name=${owner === project ? "" : named.find((other) => other.id === owner).name} />`;
    const skilled = (text, linked) => skillCuts(text, linked ? [] : skills).map((part) => typeof part === "string" ? part : html`<span class="skill-word">/${part.name}</span>`);
    // ^ `linked`: the text is a link's words (markdown.js `inline`), where a skill stays as written.
    chipWords.set(key, (text, linked) => {
      const nodes = [];
      let from = 0;
      find.lastIndex = 0;
      for (let found; (found = find.exec(text));) {
        const [word, name, mentioned, bare] = found;
        // ^ A name inside a longer word ("unshopfront #3") names nothing: the `#n` after it is bare.
        if (name && /[\w-]/.test(text[found.index - 1] ?? "")) {
          find.lastIndex = found.index + name.length;
          continue;
        }
        nodes.push(text.slice(from, found.index));
        from = found.index + word.length;
        if (mentioned) {
          const owner = named.find((other) => other.name.toLowerCase() === name.toLowerCase()).id;
          if (owner === project) nodes.push(word.slice(0, word.indexOf("#")));
          nodes.push(chip(owner, mentioned));
        } else if (bare) {
          nodes.push(bareOwner == null ? word : chip(bareOwner, bare));
        } else {
          nodes.push(html`<a class="page-link" href=${sheetHash(project, "page")}>${word}</a>`);
        }
      }
      nodes.push(text.slice(from));
      return nodes.flatMap((node) => typeof node === "string" ? skilled(node, linked) : [node]);
    });
  }
  return chipWords.get(key);
}

export const KIND_TONE = { waiting: "attention", failed: "danger", blocked: "attention", approval: "attention", land: "accent", ask: "accent" };
// One open item in words, as the owner would read it: "#4 Waiting for your answer · after #2",
// "Approve land #3"; a task's `flow` phrase follows its label (wsx-core `view::flow`). The words are the server's `status` (wsx-core task::status, docs/tasks.md "Status"). A task that
// waits to land reads as its chat row does (`line`, wsx-core `status::ready_ask`).
export const needWords = (item) => item.line ?? (item.kind === "approval" || item.kind === "ask" ? item.label
  : [`#${item.task} ${item.status.label}`, item.flow?.phrase].filter(Boolean).join(" · "));
export const needTone = (item) => KIND_TONE[item.kind];

// The tone of a task's status by its `status.kind` (docs/tasks.md "Status"), else its stage's;
// its words are the server's `status` (docs/web-client-tasks.md "Task sheet").
const STATUS_TONE = { approval: "attention", owner: "attention", stopped: "attention", interrupted: "attention", failed: "danger", stuck: "danger" };
export const statusTone = (task) => STATUS_TONE[task.status?.kind] ?? taskStage(task)[1];

// The agent in few words: "sonnet high", "pi/qwen high": the
// effort wsx passes follows the model (docs/web-client-tasks.md "Agent"; view.rs `agent_label`).
export const agentWords = (agent) => !agent?.model ? ""
  : `${agent.adapter === "claude" ? "" : `${agent.adapter}/`}${agent.model}${agent.effort ? ` ${agent.effort}` : ""}`;
