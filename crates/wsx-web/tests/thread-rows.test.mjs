// A topic's page holds its tasks' cards: a card is a row of the topic like any other, and a tap on
// a card opens the topic aimed at it. No browser; run by interact.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { rootKey, rowsOf } from "../web/thread-rows.js";

const rows = [
  { key: "reply-2", at: 10, tasks: [{ id: 4 }] },
  { key: "message-3", thread: "reply-2", at: 20 },
  { key: "task-4", thread: "reply-2", at: 15 },
  { key: "reply-5", thread: "reply-2", at: 30 },
  { key: "message-6", at: 40 },
];

test("a task's card is in its topic's page", () => {
  assert.equal(rootKey(rows, "task-4"), "reply-2");
  assert.equal(rootKey(rows, "message-3"), "reply-2");
  assert.deepEqual(rowsOf(rows, "reply-2").map((row) => row.key), ["reply-2", "task-4", "message-3", "reply-5"]);
  assert.deepEqual(rowsOf(rows, "task-4").map((row) => row.key), rowsOf(rows, "reply-2").map((row) => row.key));
});

test("a row of the main chat is its own root, and no task is a thread", () => {
  assert.equal(rootKey(rows, "message-6"), "message-6");
  assert.deepEqual(rowsOf(rows, "message-6").map((row) => row.key), ["message-6"]);
});

test("a reply on a bubble of the page quotes into the page that shows it", () => {
  // ^ The target of a reply (web/tasks.js `replyTo`) is the root of the bubble's row: the page's own root, so the
  // quote is not dropped when the page compares it with the root it shows.
  assert.equal(rootKey(rows, "reply-5"), rootKey(rows, "reply-2"));
});

test("a task with no card in the window opens its topic: its chip on the root names it", () => {
  // ^ A running task with no line, or a landed one: nothing but the root's chip says where it is,
  // and a message written there goes in the topic (the composer sends the root's key).
  const chipOnly = [{ key: "reply-2", at: 10, tasks: [{ id: 9 }] }, { key: "message-3", thread: "reply-2", at: 20 }];
  assert.equal(rootKey(chipOnly, "task-9"), "reply-2");
  assert.deepEqual(rowsOf(chipOnly, "task-9").map((row) => row.key), ["reply-2", "message-3"]);
  assert.equal(rootKey(chipOnly, "task-8"), "task-8");
});
