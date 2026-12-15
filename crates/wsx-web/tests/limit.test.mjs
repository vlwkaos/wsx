// The lead's usage limit in the web client (web/bubbles.js): the header says the limit in short, a stand-in's reply is
// its own run (the name line says who wrote it, never the lead's), a held message is its own run too, and a row keeps
// what wsx-core derived (`held`, `superseded_by`). Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    const vendored = /^\\.\\/(preact|preact-hooks|htm|markdown-it|mermaid|highlight)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);
const noop = new Proxy(function () {}, { get: () => noop, apply: () => noop });
globalThis.markdownit = noop;
const { conversation, managerState, runs } = await import("../web/bubbles.js");

test("the header says the limit in short, and typing or a stop still comes first", () => {
  assert.equal(managerState({ paused_until: "14:00" }, false, false), "limited until 14:00");
  assert.equal(managerState({ paused_until: "14:00" }, true, false), "typing");
  assert.equal(managerState({ paused_until: "14:00" }, false, true), "stopped");
  assert.equal(managerState({ paused_until: null }, false, false), "");
});

test("a stand-in's reply after the lead's bubble keeps its own name line, and so does the lead's after it", () => {
  const at = (n) => n * 1000;
  const rows = runs([
    { kind: "message", author: "manager", at: at(1) },
    { kind: "message", author: "manager", provisional: "Lfm", at: at(2) },
    { kind: "message", author: "manager", provisional: "Lfm", at: at(3) },
    { kind: "message", author: "manager", at: at(4) },
  ], (row) => row.kind === "message");
  assert.deepEqual(rows.map((row) => [row.first, row.last]), [[true, true], [true, false], [false, true], [true, true]]);
});

test("a held message stands apart from the answered one before it, and the row keeps what the server derived", () => {
  const log = [
    { kind: "message", key: "message-1", author: "owner", id: 1, unix_ms: 60_000, message_state: "answered" },
    { kind: "message", key: "message-2", author: "owner", id: 2, unix_ms: 61_000 },
    { kind: "message", key: "reply-3", author: "manager", id: 3, unix_ms: 62_000, provisional: "Lfm", name: "Stand-in · lfm3-1.7b", superseded_by: 9 },
  ];
  const rows = conversation(log, [], [], [], { states: { 2: "held" } });
  const [first, second, third] = rows;
  assert.equal(second.message_state, "held");
  assert.equal(first.last && second.last, true);
  assert.deepEqual([third.name, third.superseded_by], ["Stand-in · lfm3-1.7b", 9]);
});
