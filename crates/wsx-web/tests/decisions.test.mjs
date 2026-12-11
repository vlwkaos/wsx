// What web/task-api.js says as a notice: an approval that failed or did not run (`noteDecisions`,
// never a run under way), and a Land that did not land (`act`). Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

// ^ task-api.js reaches the page through these four modules; here `toast` only keeps what it says.
register(`data:text/javascript,${encodeURIComponent(`
  const stubs = {
    "./api.js": "export const api = async (path) => globalThis.answers?.[path];",
    "./store.js": "export const state = {}, update = () => {}, useStore = () => state;",
    "./lib.js": "export const useEffect = () => {};",
    "./ui.js": "export const toast = (text) => globalThis.notices.push(text);",
  };
  export function resolve(name, context, next) {
    return stubs[name] && context.parentURL.endsWith("/web/task-api.js")
      ? { url: "data:text/javascript," + encodeURIComponent(stubs[name]), shortCircuit: true }
      : next(name, context);
  }`)}`);
globalThis.notices = [];
const { act, noteDecisions } = await import("../web/task-api.js");

// The notices a page gives for a decision made after it loaded.
let project = 0;
function noticesFor(decision) {
  project += 1;
  noteDecisions({ project, decisions: [] });
  globalThis.notices = [];
  noteDecisions({ project, decisions: [{ approval: "a2", approved: true, owner_said: null, ...decision }] });
  return globalThis.notices;
}

test("a run under way, or a done action, gives no notice", () => {
  const running = { action: "run", state: "running", outcome: "running in session run-a2: /bin/bash -c 'make'" };
  assert.deepEqual(noticesFor(running), []);
  assert.deepEqual(noticesFor({ action: "land", task: 3, state: "done", outcome: "done: landed" }), []);
});

test("a failed or not run action says so, and a run's notice names it and its session", () => {
  assert.deepEqual(noticesFor({ action: "land", task: 3, state: "failed", outcome: "failed: dirty" }),
    ["Land #3 did not run: failed: dirty"]);
  assert.deepEqual(noticesFor({ action: "run", session: "run-a2", state: "not_run", outcome: "not run: the request names no command" }),
    ["Run a2 (session run-a2) did not run: not run: the request names no command"]);
});

test("a Land the host took but has not done says why; a landed one says nothing", async () => {
  const said = async (answer) => {
    globalThis.notices = [];
    globalThis.answers = { "api/tasks/1/t/3/land": answer };
    await act(1, { kind: "land", task: 3 }, "land");
    return globalThis.notices;
  };
  assert.deepEqual(await said({ state: "checking", message: "checks run again" }), ["#3: checks run again"]);
  assert.deepEqual(await said({ state: "landed", message: "landed" }), []);
});
