// The unified Front/workstream timeline projection (web/workstream-projection.js): pure
// rows from store state, checked under Node with no browser. Run by interact.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { authorName, projectTimeline } from "../web/workstream-projection.js";

const msg = (id, conversation, author, body, extra = {}) => ({
  id, conversation, author, body, created_ms: id * 1000, kind: "chat", state: "answered", ...extra,
});
const FRONT = { kind: "front" };

test("the coordinator speaker is Front, never a second lead word", () => {
  assert.equal(authorName({ kind: "lead" }, new Map(), "wsx"), "Front");
  assert.equal(authorName({ kind: "owner" }, new Map(), "wsx"), "You");
  assert.equal(authorName({ kind: "worker", workstream: 7 }, new Map([[7, "Billing"]]), "wsx"), "Billing");
});

test("front view keeps only Front messages and flags failed replies", () => {
  const { rows } = projectTimeline({
    messages: [
      msg(1, FRONT, { kind: "owner" }, "hello", { state: "queued" }),
      msg(2, FRONT, { kind: "lead" }, "I couldn't answer: boom"),
      msg(3, { kind: "workstream", id: 9 }, { kind: "worker", workstream: 9 }, "other chat"),
    ],
    items: [], proposals: [], workstreams: [], labels: new Map(),
    projectName: "wsx", project: 1, view: { kind: "front" },
  });
  assert.deepEqual(rows.map((r) => r.id), [1, 2]);
  assert.equal(rows[0].status, "Waiting");
  assert.equal(rows[1].name, "Front");
  assert.equal(rows[1].lead_error, true);
});

test("workstream view maps held items to Waiting for you and interleaves proposals", () => {
  const item = { id: 50, message_ids: [1], placement: { kind: "held", reason: "which layout?" } };
  const { rows } = projectTimeline({
    messages: [msg(1, { kind: "workstream", id: 9 }, { kind: "owner" }, "do it")],
    items: [item],
    proposals: [{ id: 77, workstream: 9, created_ms: 1500, title: "Layout", state: "closed" }],
    workstreams: [{ id: 9, title: "Layout work" }],
    labels: new Map([[9, "Layout work"]]),
    projectName: "wsx", project: 1, view: { kind: "workstream", id: 9 },
  });
  assert.equal(rows[0].status, "Waiting for you");
  assert.equal(rows[1].kind, "proposal");
  assert.equal(rows[1].id, 77);
});

test("companion view names Front replies by the epic and scopes proposals to owned work", () => {
  const { rows } = projectTimeline({
    messages: [msg(1, { kind: "companion", id: 3 }, { kind: "lead" }, "planned")],
    items: [],
    proposals: [
      { id: 1, workstream: 9, created_ms: 900, title: "owned", state: "ready" },
      { id: 2, workstream: 10, created_ms: 950, title: "foreign", state: "ready" },
    ],
    workstreams: [
      { id: 9, title: "Owned", owner_companion: 3 },
      { id: 10, title: "Foreign", owner_companion: 4 },
    ],
    labels: new Map(),
    projectName: "wsx", project: 1, view: { kind: "companion", id: 3, title: "Billing epic" },
  });
  assert.equal(rows.find((r) => r.kind === "message").name, "Billing epic");
  assert.deepEqual(rows.filter((r) => r.kind === "proposal").map((r) => r.id), [1]);
});

test("system notices fold into one activity row", () => {
  const { rows } = projectTimeline({
    messages: [
      msg(1, FRONT, { kind: "system" }, "progress one", { kind: "notice" }),
      msg(2, FRONT, { kind: "system" }, "progress two", { kind: "notice" }),
      msg(3, FRONT, { kind: "lead" }, "done"),
    ],
    items: [], proposals: [], workstreams: [], labels: new Map(),
    projectName: "wsx", project: 1, view: { kind: "front" },
  });
  assert.equal(rows[0].kind, "activity");
  assert.equal(rows[0].items.length, 2);
  assert.equal(rows[1].text, "done");
});
