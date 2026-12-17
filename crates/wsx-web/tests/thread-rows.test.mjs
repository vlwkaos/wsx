// A topic's page holds its tasks: a task's root row and what is written in the task's own thread are
// rows of the topic, and a tap on a task opens the topic aimed at the task's root row.
// No browser; run by interact.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { rootKey, rowsOf } from "../web/thread-rows.js";

const rows = [
  { key: "reply-2", at: 10, tasks: [{ id: 4 }] },
  { key: "message-3", thread: "reply-2", at: 20 },
  { key: "task-4", at: 15 },
  { key: "reply-5", thread: "task-4", at: 30 },
  { key: "message-6", at: 40 },
  { key: "task-9", at: 50 },
  { key: "reply-7", thread: "task-9", at: 60 },
];

test("a task of a topic is in the topic's page, with what is written in its thread", () => {
  assert.equal(rootKey(rows, "task-4"), "reply-2");
  assert.equal(rootKey(rows, "message-3"), "reply-2");
  assert.deepEqual(rowsOf(rows, "reply-2").map((row) => row.key), ["reply-2", "task-4", "message-3", "reply-5"]);
  assert.deepEqual(rowsOf(rows, "task-4").map((row) => row.key), ["reply-2", "task-4", "message-3", "reply-5"]);
});

test("a task of no topic is a thread of its own", () => {
  assert.equal(rootKey(rows, "task-9"), "task-9");
  assert.deepEqual(rowsOf(rows, "task-9").map((row) => row.key), ["task-9", "reply-7"]);
});
