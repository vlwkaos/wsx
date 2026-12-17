// A lead's color and the talk card's lines (web/bubbles.js `leadColor`, `writerColor`, `TalkSaid`, `Bubble`): every lead,
// this chat's own included, has one `color-peer-N` from its project; an opened talk line is `Name: text` with no bubble in it.
// Run by interact.rs with `node --test`.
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
const { Bubble, Dot, TalkSaid, leadColor, talkSpan, writerColor } = await import("../web/bubbles.js");
const { MAX_CHIPS, ThreadChips } = await import("../web/threads.js");
const { state } = await import("../web/store.js");

// ^ The vnodes under `node`: its element tags and classes, and each component's `attrs`.
const walk = (node, seen = []) => {
  if (node == null || typeof node !== "object") return seen;
  if (Array.isArray(node)) return node.reduce((all, child) => walk(child, all), seen);
  seen.push(node);
  return walk(node.props?.children, seen);
};
const classes = (node) => walk(node).map((vnode) => vnode.props?.class).filter(Boolean);

state.site = { capabilities: [], panels: [] };
state.tasks = { 7: { main_chat: "mine" }, 8: { main_chat: "other", chats: [{ name: "other-room" }] }, 9: { main_chat: "third" } };

test("each lead keeps one of five peer colors from its project, and projects in a row differ", () => {
  assert.deepEqual([7, 8, 9, 10, 11].map(leadColor), [3, 4, 5, 1, 2]);
  // ^ The ids of `wsx`, `iam-studio`, `pizzahouse` and `kaos` on the owner's site, the projects that talk: four colors gave the last two one.
  assert.equal(new Set([13, 1342, 916, 5134].map(leadColor)).size, 4);
  assert.equal(writerColor(7, null), leadColor(7), "this chat's own lead");
  assert.equal(writerColor(7, "chat:other"), leadColor(8), "another project's lead, by its project");
  assert.equal(writerColor(7, "chat:other-room"), leadColor(8), "a room of that project has its project's color");
  assert.notEqual(writerColor(7, null), writerColor(7, "chat:other"), "two leads in one card");
  assert.ok([1, 2, 3, 4, 5].includes(leadColor("chat:unknown")), "a chat no project lists yet");
});

test("an opened talk line is `Name: text` in its lead's color, with no bubble in it", () => {
  const said = (name, peer) => TalkSaid({ project: 7, said: { name, peer, text: "line one\nline two" } });
  for (const [vnode, peer] of [[said("Rowan"), null], [said("Beaver", "chat:other"), "chat:other"]]) {
    assert.ok(classes(vnode).includes("talk-said"));
    assert.ok(!walk(vnode).some((node) => node.type === "article" || String(node.props?.class).includes("bubble")), "no bubble");
    const writer = walk(vnode).find((node) => node.props?.class === "talk-writer");
    assert.equal(writer.props["data-peer"], writerColor(7, peer));
    assert.deepEqual(writer.props.children.flat(), [peer ? "Beaver" : "Rowan", ":"]);
  }
});

test("the folded line is the same form, the first line only, and a single dot is one mark", () => {
  const folded = TalkSaid({ project: 7, said: { name: "Beaver", peer: "chat:other", text: "\nfirst\nsecond" }, first: true });
  assert.equal(folded.props.class, "talk-preview");
  assert.ok(folded.props.children.flat().includes("first"));
  assert.ok(!folded.props.children.flat().includes("second"));
  assert.equal(walk(Dot()).filter((node) => node.props?.class === "typing-dot").length, 1);
});

test("this chat's lead's reply carries its peer color; the owner's message none", () => {
  const row = (author) => ({ kind: "message", key: "m", author, name: "x", text: "hi", at: 1, first: true, last: true });
  const attrs = (author) => Bubble({ project: 7, row: row(author), words: null }).props.attrs;
  assert.equal(attrs("manager")["data-peer"], leadColor(7));
  assert.equal(attrs("peer:chat:other")["data-peer"], leadColor(8));
  assert.equal(attrs("owner")["data-peer"], null);
});

test("an opened exchange says each message's way under it, and its head spans the first and the last time", () => {
  const at = Date.parse("2026-01-02T10:00:00");
  const said = (peer, unix_ms) => TalkSaid({ project: 7, with: "wsx", said: { name: peer ? "Rowan" : "Falcon", peer, unix_ms, text: "hi" } });
  const ways = (vnode) => walk(vnode).filter((node) => node.props?.class === "talk-way").map((node) => [].concat(node.props.children).join(""));
  assert.match(ways(said(null, at))[0], /^to wsx · /);
  assert.match(ways(said("chat:wsx", at))[0], /^from wsx · /);
  assert.match(talkSpan([{ unix_ms: at }, { unix_ms: at + 3_600_000 }]), /–/);
  assert.doesNotMatch(talkSpan([{ unix_ms: at }, { unix_ms: at + 1000 }]), /–/);
});

test("a thread row shows at most three task chips on one line and `+N` for the rest", () => {
  const tasks = [6, 5, 7, 4, 3].map((id) => ({ id, title: `Task ${id}`, word: "in_progress" }));
  const chips = (list) => walk(ThreadChips({ project: 7, tasks: list, onMore() {} }));
  assert.equal(ThreadChips({ project: 7, tasks: [] }), null);
  const more = chips(tasks).filter((node) => node.props?.class?.includes("thread-more"));
  assert.equal(more.length, 1);
  assert.equal(MAX_CHIPS, 3);
  assert.equal(chips(tasks).filter((node) => node.props?.id != null).map((node) => node.props.id).join(), "6,5,7", "the server's order is kept");
  assert.deepEqual(more[0].props.children.flat(), ["+", 2]);
  assert.equal(chips(tasks.slice(0, 3)).filter((node) => node.props?.class?.includes("thread-more")).length, 0);
});
