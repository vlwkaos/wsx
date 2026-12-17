// The list over the composer that a link asks for (web/trays.js `useTray`), before and after its
// chat is read: stub hooks, no browser. Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

// ^ One hook's state, and its effects run after the render that asked for them.
const HOOKS = `data:text/javascript,${encodeURIComponent(`
  let state, effects = [];
  export const useState = (first) => { state ??= { value: first }; return [state.value, (next) => { state.value = next; }]; };
  export const useEffect = (effect) => { effects.push(effect); };
  export const commit = () => { for (const effect of effects.splice(0)) effect(); };
  export const useRef = null, useCallback = null, useLayoutEffect = null, useMemo = null;`)}`;
register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./preact-hooks.js") return { url: ${JSON.stringify(HOOKS)}, shortCircuit: true };
    const vendored = /^\\.\\/(preact|htm)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);

const { commit } = await import(HOOKS);
const { present, threadCounts, TRAYS, trayCounts, useTray } = await import("../web/trays.js");

test("a list a link asks for stays through the chat's first read, and closes once it holds nothing", () => {
  let counts = { ...trayCounts(), listed: 0 }, loaded = false;
  const render = () => { const hook = useTray(counts, loaded); commit(); return hook; };
  render()[2]("threads");
  assert.equal(render()[0], null);
  [counts, loaded] = [{ ...counts, listed: 2 }, true];
  assert.equal(render()[0], "threads");
  counts = { ...counts, listed: 0 };
  render();
  counts = { ...counts, listed: 2 };
  assert.equal(render()[0], null);
});

test("inside a thread the Threads pill counts that thread's tasks and is toned by the most urgent", () => {
  const threads = TRAYS.find((tray) => tray.key === "threads");
  const task = (id, word) => ({ id, title: `Task ${id}`, word });
  const calm = threadCounts([task(1, "in_progress"), task(2, "live")]);
  assert.equal(threads.count(calm), 2);
  assert.equal(threads.tone(calm), null);
  assert.equal(threads.words(calm), "2 tasks");
  const asking = threadCounts([task(1, "in_progress"), task(2, "your_turn")]);
  assert.equal(threads.tone(asking), "attention");
  assert.equal(threads.words(asking), "2 tasks, 1 for you");
  assert.equal(present(threadCounts([]), threads), false, "no pill without a task");
});
