// What a press on a bubble leaves (web/asks.js `Approval`, web/bubbles.js `conversation`): the
// buttons under the reply that asks, the pressed one saying what it does, then one line of what
// came of it in the same place. Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

const htm = new URL("../web/vendor/htm.js", import.meta.url).href;
// ^ The page's modules as far as these two reach: `html` builds plain nodes, `useState` keeps nothing.
const stubs = {
  "./api.js": "export const api = () => {}, messageOf = (error) => error.message;",
  "./lib.js": `import htm from ${JSON.stringify(htm)};
    export const html = htm.bind((type, props, ...children) => ({ type, props: props ?? {}, children }));
    export const useState = (value) => [value, () => {}];
    export const clock = () => "21:50";
    export const ago = () => "", short = () => "", Icon = () => null;`,
  "./store.js": "export const can = () => true, shows = () => true, state = {}, chatPlace = () => ({}), sessionLink = () => null, sheetHash = () => '';",
  "./task-api.js": "export const act = (project, item, action) => { globalThis.pressed.push([item.approval, action]); return new Promise(() => {}); };",
  "./markdown.js": "export const Markdown = () => null;",
  "./chat.js": "export const Attachments = () => null;",
  "./reply.js": "export const Quote = () => null;",
  "./task-words.js": "export const TaskChip = () => null, withChips = () => null, calm = () => true;",
  "./viewer.js": "export const Capture = () => null;",
};
register(`data:text/javascript,${encodeURIComponent(`
  const stubs = ${JSON.stringify(stubs)};
  export function resolve(name, context, next) {
    return stubs[name] && context.parentURL?.includes("/web/")
      ? { url: "data:text/javascript," + encodeURIComponent(stubs[name]), shortCircuit: true }
      : next(name, context);
  }`)}`);
globalThis.pressed = [];
const { Approval, AskActions } = await import("../web/asks.js");
const { conversation, Bubble, LookParts } = await import("../web/bubbles.js");

// Every node under `node`, itself included.
const nodes = (node) => Array.isArray(node) ? node.flatMap(nodes)
  : node && typeof node === "object" ? [node, ...nodes(node.children)] : [];
const text = (node) => Array.isArray(node) ? node.map(text).join("")
  : node && typeof node === "object" ? text(node.children) : node === false || node == null ? "" : String(node);
const buttons = (node) => nodes(node).filter((each) => each.type === "button");
const draw = (asked) => Approval({ project: 1, asked });

test("an approval of the main chat has its buttons on its bubble, and keeps its line there", () => {
  const entries = [{ kind: "message", key: "reply-2", id: 2, unix_ms: 100, author: "manager", text: "Run it?", approvals: ["a5"] }];
  const asked = { approval: "a5", label: "Approve run: install", unix_ms: 90 };
  const [waiting] = conversation(entries, [asked]);
  assert.deepEqual(waiting.approvals, [asked]);
  assert.deepEqual(buttons(draw(waiting.approvals[0])).map((each) => text(each).trim()), ["Deny", "Approve"]);

  const done = { ...asked, done: "Approved run: install" };
  const [decided] = conversation(entries, [done]);
  assert.equal(decided.key, waiting.key);
  assert.notEqual(decided.decided, waiting.decided, "the row is drawn again");
  const line = draw(decided.approvals[0]);
  assert.equal(buttons(line).length, 0);
  assert.equal(text(line), "Approved run: install · 21:50");
});

test("a press says what it does until the outcome is read", () => {
  const asked = { approval: "a6", label: "Approve push", unix_ms: 90 };
  buttons(draw(asked))[1].props.onClick();
  assert.deepEqual(globalThis.pressed, [["a6", "approve"]]);
  const after = buttons(draw(asked));
  assert.equal(text(after[1]).trim(), "Approving…");
  assert.ok(after.every((each) => each.props.disabled), "no second press");
});

test("a push names an open place by the chat or its thread", async () => {
  const { placesOf } = await import("../web/places.js");
  const main = { screen: "chat", chat: "demo", id: 1, room: undefined };
  assert.deepEqual(placesOf(main), ["#/c/demo", "#/p/1"]);
  assert.deepEqual(placesOf({ ...main, sheet: "thread", item: "task-7" }), ["#/c/demo/thread/task-7", "#/p/1/thread/task-7"]);
  assert.deepEqual(placesOf({ screen: "chat", chat: "other", id: 1, room: "other" }), ["#/c/other"]);
  assert.deepEqual(placesOf({ screen: "home" }), []);
});

// Every button of wsx-core's table (`Press`): drawn under the ask with the words the ask brings, and a
// press does its action and nothing else. A navigation would throw here: there is no page to move.
test("every kind's button presses its own action and moves nowhere", () => {
  for (const [press, word] of [["deny", "Deny"], ["approve", "Approve"], ["dismiss", "Dismiss"], ["land", "Put into main"], ["close", "Close: it changed nothing"], ["merged", "I merged it: end the task"]]) {
    const need = { buttons: [{ press, label: word, doing: "…" }], options: [], thread: "message-1", task: 1, since_unix_ms: 1 };
    globalThis.pressed = [];
    const [button] = buttons(AskActions({ project: 1, need }));
    assert.equal(text(button).trim(), word);
    button.props.onClick();
    assert.deepEqual(globalThis.pressed.map(([, action]) => action), [press === "merged" ? "land" : press]);
  }
});

test("a sent choice gives its buttons back: the ask may stand until the lead acts", async () => {
  const need = { buttons: [], options: ["Wide", "Narrow"], thread: "task-1", task: 1, line: "pick", since_unix_ms: 2 };
  const draw = () => buttons(AskActions({ project: 1, need }));
  draw()[0].props.onClick();
  assert.ok(draw().every((each) => each.props.disabled));
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(draw().map((each) => [text(each).trim(), each.props.disabled]), [["Wide", false], ["Narrow", false]]);
});

test("a task's card, in its topic, takes the place of its line, also when it asks nothing: one row, not two", () => {
  const entries = [{ kind: "line", key: "message-5-0", task: 5, unix_ms: 100, text: "#5 landed" }];
  const mark = { kind: "line", key: "task-5", task: 5, thread: "message-1", word: "live", thread_state: "done", unix_ms: 100, text: "#5 landed" };
  const rows = conversation(entries, [], [], [mark]);
  assert.deepEqual(rows.map((row) => row.key), ["task-5"]);
});

test("a task's card replaces its line held from an earlier read, newer than the line", () => {
  // ^ The server's window holds no such line, so the card names no such key: it is the task's one row.
  const entries = [{ kind: "line", key: "message-5-0", task: 5, unix_ms: 100, text: "#5 waits" }, { kind: "message", key: "message-9", id: 9, unix_ms: 150, author: "owner", text: "hi" }];
  const need = { kind: "need", key: "task-5", task: 5, thread: "message-1", thread_state: "your_turn", unix_ms: 900, turn: { kind: "land", task: 5, buttons: [{ press: "land", label: "Put into main", doing: "…" }] }, text: "#5 waits" };
  const rows = conversation(entries, [], [], [need]);
  assert.deepEqual(rows.map((row) => [row.key, row.kind, row.at]), [["task-5", "need", 100], ["message-9", "message", 150]]);
});

test("a task's card made from a posted reply takes its place: a post with a word and no turn is one row", () => {
  // ^ `thread::task_cards` picks a post as the card and keeps its kind, a message.
  const entries = [{ kind: "message", key: "reply-8686", id: 8686, post: true, task: 697, author: "manager", unix_ms: 100, text: "#697 waits on you for 4 h 0 min: the worker wrote its plan" }];
  const mark = { ...entries[0], key: "task-697", thread: "message-1", word: "in_progress", thread_state: "lead_working" };
  const rows = conversation(entries, [], [], [mark]);
  assert.deepEqual(rows.map((row) => row.key), ["task-697"]);
});

test("a main-chat question stays the message it is: its buttons are its thread's", () => {
  const entries = [{ kind: "message", key: "reply-2", id: 2, unix_ms: 100, author: "manager", text: "Which?" }];
  const mark = { ...entries[0], thread_state: "your_turn", turn: { kind: "question", task: null, options: ["Wide"], buttons: [{ press: "dismiss", label: "Dismiss", doing: "…" }] } };
  const [row] = conversation(entries, [], [], [mark]);
  assert.deepEqual([row.kind, row.turn.buttons.map((each) => each.press)], ["message", ["dismiss"]]);
});

test("a choice is a button with its whole label, and the page lets it wrap inside the bubble", async () => {
  // ^ The layout is the page's CSS: its label is never cut, and the rule that keeps a long one inside
  // the bubble's width (it wraps, shrinks and stops at the row) is in the one stylesheet.
  const options = ["Keep everything on one long scrolling page, with each section collapsing on small screens and a sticky table of contents", "Split it into tabs"];
  const need = { buttons: [], options, thread: "task-1", task: 1, line: "pick", since_unix_ms: 3 };
  assert.deepEqual(buttons(AskActions({ project: 1, need })).map((each) => text(each).trim()), options);
  const { readFile } = await import("node:fs/promises");
  const css = await readFile(new URL("../web/app.css", import.meta.url), "utf8");
  const rule = /^\.ask-options \.button \{([^}]*)\}/m.exec(css)?.[1] ?? "";
  for (const declaration of ["flex: 0 1 auto", "max-width: 100%", "white-space: normal"]) assert.ok(rule.includes(declaration), declaration);
});

test("a look with parts draws each picture right after its paragraph, in one gallery, and one without keeps words then pictures", () => {
  const row = { key: "look-1", kind: "message", author: "agent", name: "#7", task: 7, at: 1, first: true, last: true, text: "one\n\ntwo",
    pictures: ["captures/l1-0.png", "captures/l1-1.png"],
    parts: [{ kind: "text", text: "one" }, { kind: "picture", name: "captures/l1-0.png" }, { kind: "text", text: "two" }, { kind: "picture", name: "captures/l1-1.png" }] };
  // ^ Components are not run by `html`: the one picture (`Shot`) and the old strip (`Pictures`) are opened here.
  const open = (tree) => nodes(tree).flatMap((each) => ["Shot", "Pictures"].includes(each.type?.name) ? [each, ...open(each.type(each.props))] : [each]);
  const order = (tree) => open(tree).filter((each) => typeof each.type === "function" && ["Markdown", "Capture"].includes(each.type.name))
    .map((each) => each.type.name === "Markdown" ? each.props.text : each.props.href.split("/").pop());
  const bubble = Bubble({ project: 1, row });
  const [parts] = nodes(bubble).filter((each) => each.type === LookParts);
  assert.ok(parts, "the look is drawn from its parts");
  const drawn = LookParts(parts.props);
  assert.ok(drawn.props["data-gallery"]);
  assert.deepEqual(order(drawn), ["one", "l1-0.png", "two", "l1-1.png"]);
  const older = Bubble({ project: 1, row: { ...row, parts: undefined } });
  assert.ok(!nodes(older).some((each) => each.type === LookParts));
  assert.deepEqual(order(older), ["one\n\ntwo", "l1-0.png", "l1-1.png"]);
  // ^ Pictures one after another share one strip, which wraps them side by side.
  const side = LookParts({ ...parts.props, row: { ...row, parts: [row.parts[0], row.parts[1], row.parts[3]] } });
  const strips = nodes(side).filter((each) => each.props?.class === "check-strip");
  assert.equal(strips.length, 1);
  assert.deepEqual(order(side), ["one", "l1-0.png", "l1-1.png"]);
});
