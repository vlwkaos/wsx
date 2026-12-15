// What a start paints before the server answers (web/store.js `restoreSnapshot`, `goLive`, `forgetSnapshot`):
// the last lists this build saved, none from another build or an unpaired device, and nothing written by a
// page the server has not answered. Run by interact.rs with `node --test`.
import { register } from "node:module";
import { mock, test } from "node:test";
import assert from "node:assert/strict";

register(`data:text/javascript,${encodeURIComponent(`
  const stubs = {
    "./api.js": "export const api = async () => null;",
    "./lib.js": "export const readMap = () => ({}), writeMap = () => {}, useEffect = () => {}, useState = () => [0, () => {}];",
  };
  export function resolve(name, context, next) {
    return stubs[name] && context.parentURL.endsWith("/web/store.js")
      ? { url: "data:text/javascript," + encodeURIComponent(stubs[name]), shortCircuit: true }
      : next(name, context);
  }`)}`);
const kept = new Map();
globalThis.localStorage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) };
globalThis.document = { baseURI: "https://host.example/app/" };
const { forgetSnapshot, goLive, pageBuild, restoreSnapshot, state, update } = await import("../web/store.js");
const KEY = "wsx.snapshot:/app/";
const saved = (over = {}) => JSON.stringify({ build: pageBuild, site: { name: "s" }, device: { id: "d" }, projects: [{ id: "p" }], sessions: [], tasks: { p: { project: "p" } }, ...over });

test("the last lists of this build paint at once", () => {
  kept.set(KEY, saved());
  assert.equal(restoreSnapshot(), true);
  assert.equal(state.loaded, true);
  assert.deepEqual(state.projects, [{ id: "p" }]);
  assert.deepEqual(Object.keys(state.tasks), ["p"]);
});

test("lists of another build, or of a device the site never knew, paint nothing", () => {
  for (const text of [saved({ build: "older" }), saved({ site: null }), "not json"]) {
    Object.assign(state, { loaded: false, projects: [] });
    kept.set(KEY, text);
    assert.equal(restoreSnapshot(), false);
    assert.equal(state.loaded, false);
  }
  kept.delete(KEY);
  assert.equal(restoreSnapshot(), false);
});

test("only a page the server answered writes the lists, once in a while, and unpairing removes them", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  kept.delete(KEY);
  update({ projects: [{ id: "early" }] });
  mock.timers.tick(5000);
  assert.equal(kept.has(KEY), false, "a page nobody answered writes nothing");
  goLive();
  update({ projects: [{ id: "a" }] });
  update({ projects: [{ id: "b" }] });
  mock.timers.tick(2500);
  assert.deepEqual(JSON.parse(kept.get(KEY)).projects, [{ id: "b" }]);
  assert.equal(JSON.parse(kept.get(KEY)).build, pageBuild);
  update({ tasks: {} });
  forgetSnapshot();
  mock.timers.tick(5000);
  assert.equal(kept.has(KEY), false, "a write waiting when the device is unpaired never lands");
  mock.timers.reset();
});
