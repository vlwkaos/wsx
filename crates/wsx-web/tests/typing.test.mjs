// When the typing bubble joins the lead's last bubble (web/bubbles.js `leadSpeaksLast`): only with the
// lead's own bubble as the chat's last row; and that a waiting task's row takes no resolution's place
// (`conversation`). Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    const vendored = /^\\.\\/(preact|preact-hooks|htm|markdown-it|mermaid|highlight)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);
// ^ bubbles.js pulls in the page's markdown and store modules, which read browser globals when
// they load: a chain of no-ops stands in for the ones that are only called, never read, here.
const noop = new Proxy(function () {}, { get: () => noop, apply: () => noop });
globalThis.markdownit = noop;
const { conversation, leadSpeaksLast } = await import("../web/bubbles.js");

const lead = { kind: "message", author: "manager" };
const owner = { kind: "message", author: "owner" };

test("the typing bubble joins the lead's bubble when it is the last row", () => {
  assert.equal(leadSpeaksLast([owner, lead]), true);
});

test("an owner message after the lead's bubble, sent or still sending, keeps the name", () => {
  assert.equal(leadSpeaksLast([owner, lead, owner]), false);
  assert.equal(leadSpeaksLast([lead, { ...owner, key: "sending", pending: true }]), false);
});

test("no rows, a muted line or another chat's bubble last keeps the name", () => {
  assert.equal(leadSpeaksLast([]), false);
  assert.equal(leadSpeaksLast([lead, { kind: "quiet", author: "manager" }]), false);
  assert.equal(leadSpeaksLast([lead, { kind: "message", author: "peer:other" }]), false);
});

// ^ The page took the answer's line for the waiting task's newest one: the answer went and the task
// showed twice (the web check's "the answer's status line is not back").
test("a waiting task's row stays one, and the answer it got stays its own line", () => {
  const root = { kind: "line", key: "task-1", task: 1, unix_ms: 2000, text: "#1: land it" };
  const rows = conversation([root], [{ unix_ms: 1000, task: 1, text: "#1 got an answer" }], [], [], [], [{ task: 1, thread: "task-1", line: "#1: land it", since_unix_ms: 2000, asks: [] }]);
  assert.deepEqual(rows.filter((row) => row.kind !== "ask").map((row) => [row.kind, row.at, row.text]),
    [["line", 1000, "#1 got an answer"], ["need", 2000, "#1: land it"]]);
});
