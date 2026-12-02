// The interaction layer's recognizers (web/interact.js, docs/web-client-interaction.md) as plain
// functions: what a tap is, the double tap's window, and what no gesture starts on. Run by
// interact.rs with `node --test`. The page serves its vendored modules beside its own files, so
// the served names are mapped to web/vendor here.
import { register } from "node:module";
import { test } from "node:test";
import assert from "node:assert/strict";

register(`data:text/javascript,${encodeURIComponent(`
  export function resolve(name, context, next) {
    const vendored = /^\\.\\/(preact|preact-hooks|htm)\\.js$/.test(name) && !context.parentURL.includes("/vendor/");
    return next(vendored ? name.replace("./", "./vendor/") : name, context);
  }`)}`);
const { LIMITS, commits, isDoubleTap, isTap, speedAt, startsOn, track } = await import("../web/interact.js");

test("a tap moves no farther than the slop", () => {
  const down = { x: 100, y: 100 };
  assert.ok(isTap(down, { x: 100 + LIMITS.slopPx, y: 100 }));
  assert.ok(isTap(down, { x: 106, y: 108 }));
  assert.ok(!isTap(down, { x: 100, y: 100 + LIMITS.slopPx + 1 }));
});

test("a double tap is a second tap on the same row inside the window", () => {
  const row = {};
  const first = { row, at: 1000, x: 50, y: 50 };
  const second = (change) => ({ row, at: 1000 + LIMITS.doubleMs, x: 50, y: 50, ...change });
  assert.ok(isDoubleTap(first, second()));
  assert.ok(isDoubleTap(first, second({ x: 50 + LIMITS.doublePx })));
  assert.ok(!isDoubleTap(null, second()), "a first tap alone");
  assert.ok(!isDoubleTap(first, second({ at: 1001 + LIMITS.doubleMs })), "too late");
  assert.ok(!isDoubleTap(first, second({ x: 51 + LIMITS.doublePx })), "too far");
  assert.ok(!isDoubleTap(first, second({ row: {} })), "another row");
});

test("a mouse double click is the system's: the click's detail, not the window", () => {
  const row = {};
  const first = { row, at: 0, x: 0, y: 0 };
  assert.ok(isDoubleTap(first, { row, at: 2000, x: 0, y: 0, mouse: true, detail: 2 }));
  assert.ok(!isDoubleTap(first, { row, at: 100, x: 0, y: 0, mouse: true, detail: 1 }));
  assert.ok(!isDoubleTap(first, { row, at: 100, x: 0, y: 0, mouse: true, detail: 3 }), "a triple click selects a paragraph");
});

test("no gesture starts on a link, a control, a chip, an attachment, a table or code", () => {
  // ^ A node's `closest` as the browser's, over the selectors of `OWN` this test names.
  const node = (matches, parent = null) => ({ closest: (selector) => {
    for (let at = { matches, parent }; at; at = at.parent) if (selector.split(", ").some((part) => at.matches.includes(part))) return at;
    return null;
  } });
  for (const own of ["a", "button", "input", "textarea", "summary", "pre", "code", ".table-wrap", ".diagram", ".quote", ".attachments", "[data-view]"]) {
    assert.ok(startsOn(node([], { matches: [own], parent: null })), own);
  }
  assert.ok(!startsOn(node(["p"])), "a message's words");
  assert.ok(!startsOn(null));
});

test("a slide counts when it went the way, was a flick, or stayed past it", () => {
  assert.ok(commits(40, 40));
  assert.ok(!commits(20, 40));
  assert.ok(commits(30, 40, { speed: 0.4 }), "a flick of three quarters");
  assert.ok(!commits(20, 40, { speed: 0.4 }), "a twitch");
  assert.ok(commits(20, 40, { past: true }));
  const trail = track(track([], 0, 0), 50, 20);
  assert.equal(speedAt(trail, 50), 0.4);
  assert.equal(speedAt(trail, 200), 0, "a finger that stopped");
});
