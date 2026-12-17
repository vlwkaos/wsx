// The Threads list's marks (web/thread-mark.js): every state the server sends has its own mark,
// so a state added in wsx-core fails here until it is given one. No browser; run by interact.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { THREAD_MARKS, threadMark } from "../web/thread-mark.js";

const types = readFileSync(new URL("../web-types/replies.d.ts", import.meta.url), "utf8");
const union = (name) => types.match(new RegExp(`export type ${name} = ([^;]*);`))[1].match(/"[a-z_]+"/g).map((word) => word.slice(1, -1));

test("each thread state has a mark, and no two share icon and tone", () => {
  assert.deepEqual(Object.keys(THREAD_MARKS).sort(), union("ThreadState").sort());
  const looks = Object.values(THREAD_MARKS).map(({ icon, tone, word }) => {
    assert.ok(icon && word);
    return `${icon}/${tone}`;
  });
  assert.equal(new Set(looks).size, looks.length);
});

test("a thread shows its state's mark, and a thread with none is done", () => {
  assert.equal(threadMark({ thread_state: "lead_working" }).word, "Working");
  assert.equal(threadMark({ thread_state: "held" }).tone, null);
  assert.equal(threadMark({}).word, "Done");
  assert.equal(threadMark({ thread_state: "your_turn" }).tone, "attention");
});
