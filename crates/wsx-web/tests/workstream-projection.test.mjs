// The unified Front/workstream timeline projection (web/workstream-projection.js): pure
// rows from store state, checked under Node with no browser. Run by interact.rs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { authorName, projectTimeline } from "../web/workstream-projection.js";

const msg = (id, conversation, author, body, extra = {}) => ({
  id, conversation, author, body, created_ms: id * 1000, kind: "chat", state: "answered", ...extra,
});
const FRONT = { kind: "front" };

test("a speaker is named by its chat, never by a role word", () => {
  assert.equal(authorName({ kind: "lead" }, new Map(), "wsx"), "wsx");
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
  assert.equal(rows[1].name, "wsx");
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

test("a reply is named by the model that wrote it, and a switch starts a new run", () => {
  const { rows } = projectTimeline({
    messages: [
      msg(1, FRONT, { kind: "lead" }, "first", { by: "claude/opus" }),
      msg(2, FRONT, { kind: "lead" }, "second", { by: "opencode/opencode-go/muse-ember-1.1" }),
      msg(3, FRONT, { kind: "lead" }, "third", { by: "opencode/opencode-go/muse-ember-1.1", stand_in: true }),
    ],
    items: [], proposals: [], workstreams: [], labels: new Map(),
    projectName: "wsx", project: 1, view: FRONT,
  });
  assert.deepEqual(rows.map((r) => r.name), ["opus", "muse-ember-1.1", "muse-ember-1.1 · stand-in"]);
  assert.deepEqual(rows.map((r) => r.first), [true, true, true]);
});

test("an exchange shows at both ends, named and colored by the other chat", () => {
  const labels = new Map([[9, "Billing"]]);
  const sent = msg(5, { kind: "workstream", id: 9 }, { kind: "peer", label: "Front" }, "please check the totals", { kind: "peer", from: FRONT });
  const base = { items: [], proposals: [], workstreams: [{ id: 9, title: "Billing" }], labels, projectName: "wsx", project: 1, messages: [sent] };
  const atChat = projectTimeline({ ...base, view: { kind: "workstream", id: 9 } }).rows;
  assert.equal(atChat[0].kind, "exchange");
  assert.equal(atChat[0].out, false);
  assert.equal(atChat[0].name, "wsx");
  const atFront = projectTimeline({ ...base, view: FRONT }).rows;
  assert.equal(atFront[0].kind, "exchange");
  assert.equal(atFront[0].out, true);
  assert.equal(atFront[0].name, "Billing");
  assert.notEqual(atFront[0].color, atChat[0].color);
});

test("a legacy peer label keeps only the sending chat's name", () => {
  const { rows } = projectTimeline({
    messages: [msg(1, FRONT, { kind: "peer", label: "manager:pizzahouse" }, "hi", { kind: "peer" })],
    items: [], proposals: [], workstreams: [], labels: new Map(), projectName: "wsx", project: 1, view: FRONT,
  });
  assert.equal(rows[0].name, "pizzahouse");
});

test("a stopped turn is its own line, never folded into activity", () => {
  const { rows } = projectTimeline({
    messages: [
      msg(1, FRONT, { kind: "system" }, "progress", { kind: "notice" }),
      msg(2, FRONT, { kind: "system" }, "Model switched from opus to sonnet (it answers instead): stopped the answer in progress.", { kind: "alert" }),
    ],
    items: [], proposals: [], workstreams: [], labels: new Map(), projectName: "wsx", project: 1, view: FRONT,
  });
  assert.deepEqual(rows.map((r) => r.kind), ["activity", "alert"]);
});
