// A Home row's Dismiss and folder (web/task-api.js `dismissChat`, `fileChat`): the answer of the POST
// changes the stored row at once, before the overview is read again; a refused POST leaves the row.
// The overview read is held pending. No browser; run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

register(`data:text/javascript,${encodeURIComponent(`
  const stubs = {
    "./api.js": "export const api = (path, options) => globalThis.serve(path, options);",
    "./store.js": "export const state = globalThis.state, update = (patch) => Object.assign(globalThis.state, patch);",
    "./lib.js": "export const useEffect = () => {};",
    "./ui.js": "export const toast = () => {};",
  };
  export function resolve(name, context, next) {
    return stubs[name] && context.parentURL.endsWith("/web/task-api.js")
      ? { url: "data:text/javascript," + encodeURIComponent(stubs[name]), shortCircuit: true }
      : next(name, context);
  }`)}`);
globalThis.state = {};
const { dismissChat, fileChat } = await import("../web/task-api.js");

const rows = () => ({ project: 1, decisions: [], chats: [{ name: "a", listed: true, folder: null }, { name: "b", listed: true, folder: null }] });
const posts = [];
// ^ The overview GET never answers; a POST answers as the server does, or is refused.
function serve(refused) {
  globalThis.serve = (path, options) => {
    if (options?.method !== "POST") return new Promise(() => {});
    posts.push(path);
    if (refused) return Promise.reject(new Error("refused"));
    return Promise.resolve(path.endsWith("/dismiss") ? { ok: true, chat: "a", listed: false } : { ok: true, chat: "a", folder: options.json.folder });
  };
}

test("an answered Dismiss unlists the row before the overview is read", async () => {
  globalThis.state.tasks = { 1: rows() };
  serve(false);
  await dismissChat(1, "a");
  assert.deepEqual(globalThis.state.tasks[1].chats.map((chat) => [chat.name, chat.listed]), [["a", false], ["b", true]]);
  assert.equal(posts.at(-1), "api/tasks/1/chats/a/dismiss");
});

test("an answered folder sets it on that row alone, before the overview is read", async () => {
  globalThis.state.tasks = { 1: rows() };
  serve(false);
  await fileChat(1, "a", "Work");
  assert.deepEqual(globalThis.state.tasks[1].chats.map((chat) => chat.folder), ["Work", null]);
});

test("a refused POST throws and leaves the row listed and unfiled", async () => {
  globalThis.state.tasks = { 1: rows() };
  serve(true);
  await assert.rejects(dismissChat(1, "a"), /refused/);
  await assert.rejects(fileChat(1, "a", "Work"), /refused/);
  assert.deepEqual(globalThis.state.tasks[1].chats.map((chat) => [chat.listed, chat.folder]), [[true, null], [true, null]]);
});
