// A chat whose agent turns fail still draws every message of its conversation: the owner's, which
// the held lead has not taken (wsx-core `waiting_ids`, a `queued` row), and the error replies
// (a `bad` post). The rows are the ones the server gives for such a log (tasks.rs
// `a_chat_whose_turns_fail_gives_every_row`), a private chat's the same; the page's own row
// building (web/threads.js `pageRows`) draws them. Run by interact.rs with `node --test`.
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
const { pageRows } = await import("../web/threads.js");

const reason = "cannot start the chat agent: the local model does not answer at http://kaos:8080: no answer";
const owner = (id, unix_ms, text) => ({ kind: "message", key: `message-${id}`, id, unix_ms, author: "owner", name: "You", text, quoted: null, queued: true, message_state: "waiting" });
const stopped = (unix_ms) => ({ kind: "note", key: `stopped-${unix_ms}`, unix_ms, text: `Myrtle stopped: ${reason}`, danger: true });
const failed = (id, unix_ms, text) => ({ kind: "message", key: `reply-${id}`, id, unix_ms, author: "manager", name: "Myrtle", text, post: true, level: "bad" });
// ^ The server's rows: the held lead's messages last, queued; and what the page reads with them.
const page = (private_) => ({
  manager: { shown: "internal-brain", name: "Myrtle", id: "internal-brain", private: private_ },
  rows: [
    stopped(200), failed(3, 300, `${reason}. It tries again at 11:40. No task is open.`),
    stopped(500), failed(6, 600, `${reason}. No task is open.`),
    owner(1, 100, "안녕"), owner(4, 400, "again"),
  ],
  marks: [], threads: [], asked: [], asks: [], states: { 1: "waiting", 4: "waiting" }, reading: [], busy: false,
});

for (const private_ of [false, true]) {
  test(`${private_ ? "a private" : "a"} chat whose turns fail draws the owner's messages and the error replies in order`, () => {
    const { rows } = pageRows(page(private_), true, null);
    assert.deepEqual(rows.map((row) => row.key), ["message-1", "stopped-200", "reply-3", "message-4", "stopped-500", "reply-6"]);
    assert.deepEqual(rows.filter((row) => row.kind === "message").map((row) => [row.author, row.level ?? null, row.message_state ?? null]),
      [["owner", null, "waiting"], ["manager", "bad", null], ["owner", null, "waiting"], ["manager", "bad", null]]);
  });
}
