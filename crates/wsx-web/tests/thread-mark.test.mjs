// The Threads list's marks (web/thread-mark.js): every state the server sends has its own mark,
// so a state added in wsx-core fails here until it is given one. No browser; run by interact.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { TASK_MARKS, THREAD_MARKS, threadMark } from "../web/thread-mark.js";

const types = readFileSync(new URL("../web-types/replies.d.ts", import.meta.url), "utf8");
const union = (name) => types.match(new RegExp(`export type ${name} = ([^;]*);`))[1].match(/"[a-z_]+"/g).map((word) => word.slice(1, -1));

test("each thread state and each task word has a mark, and no two share icon and tone", () => {
  assert.deepEqual(Object.keys(THREAD_MARKS).sort(), union("ThreadState").sort());
  assert.deepEqual(Object.keys(TASK_MARKS).sort(), union("Word").sort());
  // ^ Only a thread's word and its task's word share a mark (done/live, working/in progress).
  const words = new Map();
  for (const { icon, tone, word } of [...Object.values(THREAD_MARKS), ...Object.values(TASK_MARKS)]) {
    assert.ok(icon && word);
    words.set(`${icon}/${tone}`, new Set([...(words.get(`${icon}/${tone}`) ?? []), word]));
  }
  const shared = [...words.values()].filter((set) => set.size > 1).map((set) => [...set].sort().join("+")).sort();
  assert.deepEqual(shared, ["Done+Live", "In progress+Working"]);
});

test("a task thread shows its task's word, a thread its state's, and a thread with none is done", () => {
  assert.equal(threadMark({ word: "stopped", thread_state: "done" }).word, "Stopped");
  assert.equal(threadMark({ thread_state: "lead_working" }).word, "Working");
  assert.equal(threadMark({ thread_state: "held" }).tone, null);
  assert.equal(threadMark({}).word, "Done");
  // ^ The red mark is the stopped task's alone, the amber one the owner's turn's alone.
  const tones = [...Object.values(THREAD_MARKS), ...Object.values(TASK_MARKS)];
  assert.deepEqual([...new Set(tones.filter((mark) => mark.tone === "danger").map((mark) => mark.word))], ["Stopped"]);
  assert.deepEqual([...new Set(tones.filter((mark) => mark.tone === "attention").map((mark) => mark.word))], ["Your turn"]);
});
