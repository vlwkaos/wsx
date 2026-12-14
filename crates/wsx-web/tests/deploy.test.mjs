// What a deploy's end note opens onto (web/deploy.js): a tap on the note names its row, and the
// opened page lists the tasks the row carries, each linked, and the commits and output it read.
// Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

const htm = new URL("../web/vendor/htm.js", import.meta.url).href;
// ^ The page's modules as far as deploy.js reaches: `html` builds plain nodes, the read is the test's.
const stubs = {
  "./api.js": "export const api = (path, options) => { globalThis.asked.push([path, options.query]); return Promise.resolve(); };",
  "./lib.js": `import htm from ${JSON.stringify(htm)};
    export const html = htm.bind((type, props, ...children) => ({ type, props: props ?? {}, children }));
    export const clock = () => "14:02";`,
  "./ui.js": "export const useSheetRead = (fetch) => { fetch(); return [globalThis.read, '']; }; export const SheetPage = () => null;",
  "./store.js": "export const useStore = () => ({ tasks: { 1: { tasks: [{ id: 668, title: 'Chat chip opens its thread', stage: 'live' }] } } });",
  "./task-words.js": "export const taskLink = (project, id) => `#/p/${project}/thread/task-${id}`; export const TaskChip = () => null, TaskTitle = () => null; export const WORDS = { live: 'Live' };",
};
register(`data:text/javascript,${encodeURIComponent(`
  const stubs = ${JSON.stringify(stubs)};
  export function resolve(name, context, next) {
    return stubs[name] && context.parentURL?.includes("/web/")
      ? { url: "data:text/javascript," + encodeURIComponent(stubs[name]), shortCircuit: true }
      : next(name, context);
  }`)}`);
globalThis.asked = [];
const { DeployNote, DeployPage } = await import("../web/deploy.js");

const nodes = (node) => Array.isArray(node) ? node.flatMap(nodes)
  : node && typeof node === "object" ? [node, ...nodes(node.children)] : [];
const text = (node) => Array.isArray(node) ? node.map(text).join("")
  : node && typeof node === "object" ? text(node.children) : node === false || node == null ? "" : String(node);

const deploy = { release: false, ok: true, commit: "7f1d963c0000", since: "3a91c0de1111", live: [668, 700], at: 5000 };
const row = { key: "deployed-9", kind: "note", at: 1, text: "✓ #668 #700 live", deploy };

test("the note is a button that opens its own row", () => {
  const opened = [];
  const [button] = nodes(DeployNote({ row, onOpen: (key) => opened.push(key) })).filter((each) => each.type === "button");
  button.props.onClick();
  assert.deepEqual(opened, ["deployed-9"]);
});

test("the page reads the range the row carries and lists its tasks and commits", () => {
  globalThis.read = { commits: [{ id: "7f1d963c", subject: "web: the chat chip opens its thread" }, { id: "c2e04b17", subject: "chats: the note carries its tasks" }], more: false, output: null };
  const page = nodes(DeployPage({ project: 1, item: "deployed-9", rows: [row], onClose() {}, grip: null }));
  assert.deepEqual(globalThis.asked, [["api/tasks/1/deploy", { commit: "7f1d963c0000", since: "3a91c0de1111", at: 5000 }]]);
  const links = page.filter((each) => each.props?.class === "row-link");
  assert.deepEqual(links.map((each) => each.props.href), ["#/p/1/thread/task-668", "#/p/1/thread/task-700"]);
  const [titled] = nodes(links[0]).filter((each) => each.props?.title);
  assert.deepEqual([titled.props.title, titled.props.id], ["Chat chip opens its thread", 668]);
  const commits = page.filter((each) => String(each.props?.class).includes("deploy-commit")).map(text);
  assert.deepEqual(commits, ["7f1d963cweb: the chat chip opens its thread", "c2e04b17chats: the note carries its tasks"]);
});

test("a deploy with no tasks shows its commits, and a failed one its output", () => {
  globalThis.read = { commits: [{ id: "7f1d963c", subject: "fix" }], more: false, output: "ld: library not found" };
  const failed = { ...row, deploy: { ...deploy, ok: false, live: [] } };
  const page = nodes(DeployPage({ project: 1, item: "deployed-9", rows: [failed], onClose() {}, grip: null }));
  assert.equal(page.filter((each) => each.props?.class === "row-link").length, 0);
  assert.equal(page.filter((each) => each.props?.class === "deploy-output").map(text)[0], "ld: library not found");
  assert.equal(page.filter((each) => String(each.props?.class).includes("deploy-commit")).length, 1);
});
