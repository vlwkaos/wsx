// When the typing bubble joins the lead's last bubble (web/bubbles.js `leadSpeaksLast`): only with the
// lead's own bubble as the chat's last row; and that a waiting task's row takes no resolution's place
// (`conversation`); and the Threads tray's counts (web/trays.js). Run by
// interact.rs with `node --test`.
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
const { conversation, deployWords, leadSpeaksLast, managerState } = await import("../web/bubbles.js");
const { shownTrays, trayCounts, TRAYS } = await import("../web/trays.js");

const lead = { kind: "message", author: "manager" };
const owner = { kind: "message", author: "owner" };

// ^ A row kept from an earlier read takes what is whole in the newest one.
test("a kept row takes its message's state, its thread's dots and a thread that left the list", () => {
  const kept = [
    { kind: "message", key: "message-3", author: "owner", id: 3, unix_ms: 1, message_state: "waiting" },
    { kind: "message", key: "reply-1", author: "manager", id: 1, unix_ms: 2, thread_state: "lead_working" },
    { kind: "message", key: "reply-2", author: "manager", id: 2, unix_ms: 3, thread_state: "lead_working" },
  ];
  const now = { states: { 3: "read" }, reading: ["reply-1"], threads: [{ key: "reply-1", thread_state: "lead_working" }] };
  const rows = conversation(kept, [], [], [], [], now);
  assert.deepEqual(rows.map((row) => [row.message_state, row.thread_state, row.reading]),
    [["read", undefined, false], [undefined, "lead_working", true], [undefined, "done", false]]);
});

test("the typing bubble joins the lead's bubble when it is the last row", () => {
  assert.equal(leadSpeaksLast([owner, lead]), true);
});

test("an owner message after the lead's bubble, sent or still sending, keeps the name", () => {
  assert.equal(leadSpeaksLast([owner, lead, owner]), false);
  assert.equal(leadSpeaksLast([lead, { ...owner, key: "sending", pending: true }]), false);
});

test("no rows, a muted line or another chat's bubble last keeps the name", () => {
  assert.equal(leadSpeaksLast([]), false);
  assert.equal(leadSpeaksLast([lead, { kind: "line" }]), false);
  assert.equal(leadSpeaksLast([lead, { kind: "message", author: "peer:other" }]), false);
});

// ^ The page took the answer's line for the waiting task's newest one: the answer went and the task
// showed twice (the web check's "the answer's status line is not back").
test("a placed row keeps the approvals its reply carries, with their words", () => {
  const reply = { kind: "message", key: "reply-2", id: 2, unix_ms: 10, author: "manager", text: "May I push?", approvals: ["a1"] };
  const rows = conversation([reply], [{ approval: "a1", label: "Approve push" }], [], [], [{ ...reply, thread_state: "your_turn" }]);
  assert.deepEqual(rows.map((row) => [row.key, row.thread_state, row.approvals.map((item) => item.label)]),
    [["reply-2", "your_turn", ["Approve push"]]]);
});

test("a waiting task's row stays one: its root takes the place of the task's newest line", () => {
  const root = { kind: "line", key: "task-1", task: 1, unix_ms: 2000, text: "#1: land it" };
  const rows = conversation([root], [], [], [], [{ key: "task-1", kind: "need", task: 1, unix_ms: 2000, text: "#1: land it", turn: { line: "#1: land it" } }]);
  assert.deepEqual(rows.map((row) => [row.kind, row.at, row.text]), [["need", 2000, "#1: land it"]]);
});

test("the header says the pause until its time, and typing and a stop first", () => {
  assert.equal(managerState({ paused_until: "13:30" }, false, false), "paused until 13:30");
  assert.equal(managerState({ paused_until: "13:30" }, true, false), "typing");
  assert.equal(managerState({ paused_until: "13:30" }, false, true), "stopped");
  assert.equal(managerState({ paused_until: null }, false, false), "");
});

test("a running deploy is words for the line over the composer, never a header state", () => {
  const run = { kind: "deploy", commit: "7f1d963c0000", since_unix_ms: 0 };
  assert.equal(deployWords(run, 7 * 60_000), "deploying 7f1d963c · 7m");
  assert.equal(deployWords({ ...run, kind: "release" }, 0), "releasing 7f1d963c");
  assert.equal(managerState({}, false, false), "");
});

test("Threads is the one tray of the owner's turns: no tray of its own for them, the Home row counts open threads", () => {
  assert.ok(!TRAYS.some((tray) => tray.key === "you"));
  // ^ The row counts every open thread; its accent only the owner's turns.
  const counts = trayCounts({ counts: { running: 0, open: 1, turns: 2, needs: 2, check: 0, threads: 3 } });
  assert.deepEqual(shownTrays(counts).map((tray) => tray.key), ["threads"]);
  const threads = TRAYS.find((tray) => tray.key === "threads");
  assert.deepEqual([threads.count(counts), threads.tone(counts)], [3, "attention"]);
  assert.equal(threads.tone(trayCounts({ counts: { turns: 0, threads: 2 } })), null);
});
