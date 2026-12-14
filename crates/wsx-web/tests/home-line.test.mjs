// Home's second line: the goal comes before the last reply (web/home-line.js). No browser; run
// by interact.rs with `node --test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { statusLine as line } from "../web/home-line.js";

const words = { needTone: (item) => item.kind, notApplied: (count) => `${count} files not applied` };
const statusLine = (row) => line(row, words);

test("a row says the unread message, the need, the changes not applied, the goal, the last reply, then the counts", () => {
  const chat = { goal: "Keep the invoices exact", last_reply: "Done", last_thread: "t", counts: { open: 1 } };
  assert.equal(statusLine({ chat }).text, "Keep the invoices exact");
  assert.equal(statusLine({ chat: { ...chat, unapplied: 2 } }).text, "2 files not applied");
  assert.equal(statusLine({ chat: { ...chat, first: { line: "Task 3 waits", kind: "check" } } }).text, "Task 3 waits");
  assert.equal(statusLine({ chat, news: { text: "New words\nmore" } }).text, "New words");
  const quiet = { ...chat, goal: "" };
  assert.deepEqual(statusLine({ chat: quiet }), { text: "Done", thread: "t" });
  assert.equal(statusLine({ chat: { counts: { open: 1 } } }).text, "Nothing needs you");
  assert.equal(statusLine({ chat: { counts: { open: 0 } } }).text, "No tasks yet");
});
