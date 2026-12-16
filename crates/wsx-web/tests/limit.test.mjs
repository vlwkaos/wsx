// The lead's usage limit in the web client (web/bubbles.js): a stand-in's reply is
// its own run (the name line says who wrote it, never the lead's), a held message is its own run too, and a row keeps
// what wsx-core derived (`held`, `superseded_by`). Run by interact.rs with `node --test`.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    const vendored = /^\\.\\/(preact|preact-hooks|htm|markdown-it|mermaid|highlight)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);
const noop = new Proxy(function () {}, { get: () => noop, apply: () => noop });
globalThis.markdownit = noop;
const { conversation, runs } = await import("../web/bubbles.js");

test("a stand-in's reply after the lead's bubble keeps its own name line, and so does the lead's after it", () => {
  const at = (n) => n * 1000;
  const rows = runs([
    { kind: "message", author: "manager", at: at(1) },
    { kind: "message", author: "manager", provisional: "Lfm", at: at(2) },
    { kind: "message", author: "manager", provisional: "Lfm", at: at(3) },
    { kind: "message", author: "manager", at: at(4) },
  ], (row) => row.kind === "message");
  assert.deepEqual(rows.map((row) => [row.first, row.last]), [[true, true], [true, false], [false, true], [true, true]]);
});

test("a held message stands apart from the answered one before it, and the row keeps what the server derived", () => {
  const log = [
    { kind: "message", key: "message-1", author: "owner", id: 1, unix_ms: 60_000, message_state: "answered" },
    { kind: "message", key: "message-2", author: "owner", id: 2, unix_ms: 61_000 },
    { kind: "message", key: "reply-3", author: "manager", id: 3, unix_ms: 62_000, provisional: "Lfm", name: "Stand-in · lfm3-1.7b", superseded_by: 9 },
  ];
  const rows = conversation(log, [], [], [], { states: { 2: "held" } });
  const [first, second, third] = rows;
  assert.equal(second.message_state, "held");
  assert.equal(first.last && second.last, true);
  assert.deepEqual([third.name, third.superseded_by], ["Stand-in · lfm3-1.7b", 9]);
});

// The limit's words wrap where they are long: no rule of a limit element clips a line to one row, so a phone's width
// never cuts its start (the held mark under a message) or its end (the held thread's line, the line over the composer).
test("no limit element clips its words to one line", () => {
  const css = readFileSync(new URL("../web/app.css", import.meta.url), "utf8").replace(/\/\*[^]*?\*\//g, "");
  const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selector, body]) => ({ selector: selector.trim(), body }));
  const of = (pattern) => rules.filter(({ selector }) => pattern.test(selector));
  for (const rule of [...of(/\.waits\b/), ...of(/\.limit-line\b/)]) {
    assert.doesNotMatch(rule.body, /white-space:\s*nowrap|text-overflow:\s*ellipsis/, rule.selector);
  }
  const held = of(/\.replying\[data-held\].*\.replying-words/);
  assert.ok(held.length > 0, "the held thread's words have a rule of their own");
  assert.match(held.at(-1).body, /white-space:\s*normal/);
});
