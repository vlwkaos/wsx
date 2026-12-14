// A screen's first read is never dropped without a retry (web/lib.js `useCoalescedLoad`): the chat
// that opened blank read once, timed out on a slow server and drew nothing until a send read it
// again. The read's lifecycle is logged: started, returned, failed, dropped. Stub hooks, no
// browser, timers by hand. Run by interact.rs with `node --test`.
import { register } from "node:module";
import { mock, test } from "node:test";
import assert from "node:assert/strict";

// ^ Hooks by their order in a render, as a component's; its effects run once, and `change()` is
// a change of deps or the unmount: the cleanups run.
const HOOKS = `data:text/javascript,${encodeURIComponent(`
  let slots = [], at = 0, cleanups = [];
  export const begin = () => { at = 0; };
  export const change = () => { for (const cleanup of cleanups.splice(0)) cleanup(); slots = []; };
  export const useRef = (first) => (slots[at++] ??= { current: first });
  export const useCallback = (fn) => (slots[at++] ??= fn);
  export const useEffect = (effect) => { if (slots[at] === undefined) cleanups.push(effect()); slots[at++] = true; };
  export const useState = null, useLayoutEffect = null, useMemo = null;`)}`;
register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./preact-hooks.js") return { url: ${JSON.stringify(HOOKS)}, shortCircuit: true };
    const vendored = /^\\.\\/(preact|htm)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);

const { begin, change } = await import(HOOKS);
const { useCoalescedLoad } = await import("../web/lib.js");
const { ApiError, RETRY_MS } = await import("../web/api.js");

const settle = () => new Promise((resolve) => setImmediate(resolve));
const timeout = () => new ApiError(0, "timeout", "The server did not answer in time. Try again.");

// A screen with one read; `answers` are what its reads do, in turn: an Error fails, a value returns.
function screen(answers) {
  const log = [], drawn = [];
  const pending = [];
  const step = async (current) => {
    const number = log.filter((line) => line.startsWith("started")).length + 1;
    log.push(`started ${number}`);
    const answer = await (answers[number - 1] ?? (() => "rows"))(pending);
    if (!current()) return void log.push(`dropped ${number}`);
    if (answer instanceof Error) throw answer;
    drawn.push(answer);
    log.push(`returned ${number}`);
  };
  const render = () => { begin(); return useCoalescedLoad(step, () => log.push("failed"), []); };
  return { log, drawn, pending, render };
}

test("a first read that fails is read again until it answers, with no event asking", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const page = screen([async () => timeout(), async () => timeout()]);
    page.render()();
    await settle();
    assert.deepEqual(page.log, ["started 1", "failed"]);
    mock.timers.tick(RETRY_MS[0]);
    await settle();
    assert.deepEqual(page.log.slice(2), ["started 2", "failed"]);
    // ^ Each retry waits longer.
    mock.timers.tick(RETRY_MS[0]);
    await settle();
    assert.equal(page.log.length, 4);
    mock.timers.tick(RETRY_MS[1] - RETRY_MS[0]);
    await settle();
    assert.deepEqual(page.log.slice(4), ["started 3", "returned 3"]);
    assert.deepEqual(page.drawn, ["rows"]);
    // ^ A read that answered ends the retries: a later failure waits for the next change.
    mock.timers.tick(60_000);
    await settle();
    assert.equal(page.log.length, 6);
  } finally {
    mock.timers.reset();
    change();
  }
});

test("a first read the server refused is not read again: only a missing answer is", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const page = screen([async () => new ApiError(404, "not_found", "No such chat.")]);
    page.render()();
    await settle();
    mock.timers.tick(60_000);
    await settle();
    assert.deepEqual(page.log, ["started 1", "failed"]);
  } finally {
    mock.timers.reset();
    change();
  }
});

test("a failure after an answer is not read again by itself", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const page = screen([async () => "rows", async () => timeout()]);
    const load = page.render();
    await load();
    await load();
    assert.deepEqual(page.log, ["started 1", "returned 1", "started 2", "failed"]);
    mock.timers.tick(60_000);
    await settle();
    assert.equal(page.log.length, 4);
  } finally {
    mock.timers.reset();
    change();
  }
});

test("the screen showing another id drops the old read's answer and its retry", async () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    let answer;
    const page = screen([() => new Promise((resolve) => { answer = resolve; })]);
    const first = page.render()();
    await settle();
    change();
    answer(timeout());
    await first;
    assert.deepEqual(page.log, ["started 1", "dropped 1"]);
    mock.timers.tick(60_000);
    await settle();
    assert.equal(page.log.length, 2);
    assert.deepEqual(page.drawn, []);
  } finally {
    mock.timers.reset();
    change();
  }
});
