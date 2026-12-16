// Home's second line: the goal comes before the last reply (web/home-line.js). No browser; run
// by interact.rs with `node --test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { rowThread, statusLine as line } from "../web/home-line.js";

const words = { needTone: (item) => item.kind, notApplied: (count) => `${count} files not applied` };
const statusLine = (row) => line(row, words);

test("a row says the unread message, the need, the changes not applied, the goal, the newest message, then the counts", () => {
  const chat = { goal: "Keep the invoices exact", message: { text: "Done", thread: "task-12" }, counts: { open: 1 } };
  assert.equal(statusLine({ chat }).text, "Keep the invoices exact");
  assert.equal(statusLine({ chat: { ...chat, unapplied: 2 } }).text, "2 files not applied");
  assert.equal(statusLine({ chat: { ...chat, first: { line: "Task 3 waits", kind: "check" } } }).text, "Task 3 waits");
  assert.equal(statusLine({ chat, news: { text: "New words\nmore" } }).text, "New words");
  const quiet = { ...chat, goal: "" };
  assert.deepEqual(statusLine({ chat: quiet }), { text: "Done" });
  assert.equal(statusLine({ chat: { counts: { open: 1 } } }).text, "Nothing needs you");
  assert.equal(statusLine({ chat: { counts: { open: 0 } } }).text, "No tasks yet");
});

// A chat whose newest message is in a thread opens that thread on every line the row can show
// (the owner's report: the goal and need lines opened the main chat and hid the message).
test("a row opens the thread of the newest message whatever its line says", () => {
  const chat = { goal: "Keep the invoices exact", message: { text: "Done", thread: "task-12" }, counts: { open: 1 } };
  const rows = [
    { chat },
    { chat: { ...chat, unapplied: 2 } },
    { chat: { ...chat, first: { line: "Task 3 waits", kind: "check" } } },
    { chat: { ...chat, goal: "" } },
    { chat: { ...chat, goal: "", message: { text: "", thread: "task-12" } } },
    { chat, news: { text: "New words", thread: null } },
  ];
  for (const row of rows) assert.equal(rowThread(row), "task-12", statusLine(row).text);
  // ^ Unread news in another thread wins; a newest message in the main chat opens the main chat.
  assert.equal(rowThread({ chat, news: { text: "x", thread: "reply-9" } }), "reply-9");
  assert.equal(rowThread({ chat: { ...chat, message: { text: "Done", thread: null } } }), null);
  assert.equal(rowThread({ chat: { goal: "g" } }), null);
});

// The line and the tap are one entry: a row whose newest message is an event, a peer's say or the
// owner's own words quotes that message and opens its thread, never a reply of the lead's.
test("a row's line and its thread come from the same message", () => {
  const messages = [
    { text: "#4 landed", thread: "task-4" },
    { text: "wsx-ui: can you look at this?", thread: null },
    { text: "You: in thread: #5 · and #5?", thread: "task-5" },
  ];
  for (const message of messages) {
    const row = { chat: { message, counts: { open: 1 } } };
    assert.equal(statusLine(row).text, message.text);
    assert.equal(rowThread(row), message.thread);
  }
});
