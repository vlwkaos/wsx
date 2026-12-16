// What a task's story (web/story.js `TaskStory`) says at the head of its thread: the state line
// carries the model, there is no More fold, and where the task goes shows only when it says
// something the owner can act on. Components are expanded by hand on stub hooks (no browser).
// Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

const HOOKS = `data:text/javascript,${encodeURIComponent(`
  export const useRef = (value) => ({ current: value });
  export const useState = (value) => [typeof value === "function" ? value() : value, () => {}];
  export const useCallback = (fn) => fn;
  export const useMemo = (fn) => fn();
  export const useEffect = () => {};
  export const useLayoutEffect = () => {};`)}`;
register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./preact-hooks.js") return { url: ${JSON.stringify(HOOKS)}, shortCircuit: true };
    const vendored = /^\\.\\/(preact|htm|markdown-it|mermaid|highlight)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);
const noop = new Proxy(function () {}, { get: () => noop, apply: () => noop });
globalThis.markdownit = noop;
Object.assign(globalThis, { localStorage: { getItem: () => null, setItem: () => {} }, addEventListener() {}, matchMedia: () => ({ matches: false }) });
Object.defineProperty(globalThis, "navigator", { configurable: true, value: {} });
const { TaskStory } = await import("../web/story.js");

// The words and classes a vnode tree draws, function components expanded.
function drawn(node, seen = { text: [], classes: [] }) {
  if (node == null || node === false || node === true) return seen;
  if (typeof node !== "object") { seen.text.push(String(node)); return seen; }
  if (Array.isArray(node)) { node.forEach((child) => drawn(child, seen)); return seen; }
  const { type, props = {} } = node;
  if (props.class) seen.classes.push(...String(props.class).split(" "));
  if (typeof type === "function") {
    try { drawn(type(props), seen); } catch { drawn(props.children, seen); }
  } else drawn(props.children, seen);
  return seen;
}
const read = (detail) => {
  const { text, classes } = drawn(TaskStory({ project: 1, detail, words: (line) => line }));
  return { text: text.join(" ").replace(/\s+/g, " "), classes };
};

const base = {
  id: 7, title: "Rows", state: "working", agent: { adapter: "claude", model: "sonnet", effort: "high" }, default_branch: "main",
  status: { label: "Working", since_unix_ms: 0, rest: "", waits_on: null }, progress: { steps: [], step: 0, now: null }, result: null,
  flow: { into: "main", parent: null, after: null, held: null, place: { root: 7, depth: 0 } }, checks: [],
};

test("the story has no More fold and the model is on the state line", () => {
  for (const state of ["working", "ready", "failed", "closed"]) {
    const { text, classes } = read({ ...base, state, status: { ...base.status, rest: "Next: land it." } });
    assert.ok(!classes.includes("story-fold") && !/\bMore\b/.test(text), `${state}: no fold`);
    assert.match(text, /sonnet high/, `${state}: the model`);
  }
  const { classes } = read(base);
  assert.ok(classes.includes("story-meta"), "the model is a muted part of the state line");
});

test("a landed task with a deploy says Live in its state line, once, with the commit line under it", () => {
  const detail = { ...base, state: "landed", status: { ...base.status, label: "Landed" }, flow: { ...base.flow, into: null }, deploy: { configured: true, deployed: true } };
  const text = drawn(TaskStory({ project: 1, detail, facts: "7f1d963c · 6 files" })).text.join(" ");
  assert.equal(text.match(/\bLive\b/g).length, 1);
  assert.match(text, /7f1d963c · 6 files/);
  assert.doesNotMatch(text, /Landed\b/);
});

test("where a task goes shows only what the owner can act on", () => {
  const same = read(base).text;
  assert.doesNotMatch(same, /Lands into|Waits on/, "into its own branch with nothing to wait for says nothing");
  assert.match(read({ ...base, flow: { ...base.flow, into: "#3", parent: 3 } }).text, /Lands into/);
  assert.match(read({ ...base, flow: { ...base.flow, after: { task: 3, because: "its checks fail" } } }).text, /Waits on.*to land, its checks fail/);
  assert.doesNotMatch(read({ ...base, state: "landed", flow: { ...base.flow, into: null } }).text, /Lands into|Waits on/);
});

test("what the owner can do next shows where the state line does not say it", () => {
  const rest = "2 of 4 checks failed after the worker's retries. Tell its chat, so the worker fixes it.";
  const withRest = (extra) => read({ ...base, status: { ...base.status, rest }, ...extra }).text;
  assert.match(withRest({ state: "failed" }), /Tell its chat/);
  const delivered = { state: "landed", status: { ...base.status, label: "Delivered", rest: "its result is outside the repository: /a/b" }, flow: { ...base.flow, into: null } };
  assert.match(read({ ...base, ...delivered }).text, /outside the repository: \/a\/b/);
  assert.doesNotMatch(withRest({ state: "landed", status: { ...base.status, label: "Landed", rest: "on main" } }), /on main/);
  assert.doesNotMatch(withRest({ state: "closed" }), /Tell its chat/);
});
