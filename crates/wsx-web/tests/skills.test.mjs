// A skill word of a message (web/task-words.js `withChips`, `skillCuts`; web/markdown.js): which words are coloured
// and how they read. Run by interact.rs with `node --test`.
import { createRequire, register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    const vendored = /^\\.\\/(preact|preact-hooks|htm|markdown-it|highlight)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);
// ^ store.js reads browser globals when it loads: a chain of no-ops stands in.
const noop = new Proxy(function () {}, { get: () => noop, apply: () => noop });
globalThis.document ??= noop;
const { state } = await import("../web/store.js");
const { skillCuts, withChips } = await import("../web/task-words.js");
// Node loads the vendored parser as CommonJS; the browser's import of it sets the global.
globalThis.markdownit = createRequire(import.meta.url)("../web/vendor/markdown-it.js");
const { markdownNodes } = await import("../web/markdown.js");

const NAMES = ["vet", "commit"];
const read = (nodes) => nodes.map((node) => typeof node === "string" ? node : `[${[node.props.children].flat().join("")}]`).join("");

test("a skill word is coloured and reads /<name>, with or without the owner: prefix", () => {
  state.skills = { 1: NAMES };
  const words = withChips(1);
  assert.equal(read(words("/vet this, then /owner:commit. Run owner:vet\n/commit")), "[/vet] this, then [/commit]. Run [/vet]\n[/commit]");
  assert.equal(words("/vet")[0].props.class, "skill-word");
});

test("an unknown word, a path and a mark inside a word stay as written", () => {
  for (const text of ["/tmp and /owner:gone", "docs/vet/notes.md /vet/x /vet.md /vet.md/x", "a/vet re/owner:vet owner:12"]) {
    assert.deepEqual(skillCuts(text, NAMES), [text]);
  }
});

test("a link's words keep a skill word as written", () => {
  assert.deepEqual(withChips(1)("/owner:vet", true), ["/owner:vet"]);
});

test("the message line colours a word as typed", () => {
  assert.deepEqual(skillCuts("/owner:vet now", NAMES), [{ word: "/owner:vet", name: "vet" }, " now"]);
});

test("a message colours no word in code or in a link's words", () => {
  state.skills = { 1: NAMES };
  const coloured = (node) => [node].flat(Infinity).flatMap((one) => typeof one?.props !== "object" || !one.props ? []
    : one.props.class === "skill-word" ? [[one.props.children].flat().join("")] : coloured(one.props.children));
  const text = "/vet `/commit` [run /commit](https://example.com)\n\n```\n/commit\n```";
  assert.deepEqual(coloured(markdownNodes(text, [], withChips(1))), ["/vet"]);
});
